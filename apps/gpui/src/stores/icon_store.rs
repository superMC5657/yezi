//! 原生无 base64 图标与远端图片磁盘缓存管线（ADR-0015 & ADR-0025）。
//!
//! - [`IconStore`]：维护 `id_lower -> IconEntry` 优先级记忆、四路 [`IconLane`] 世代门控，
//!   并以本地 `PathBuf` 直连 GPUI 图像解码器；远端图标通过防重队列调用 `yezi-core`
//!   `icons().get_or_fetch_icon` 落盘后再通知视图重绘。
//! - [`AssetImageCache`]：面向 `CachedAvatar` 与 Markdown/讨论插图的内存 LRU 缓存，
//!   调用 `yezi-core` `detail().fetch_or_cache_asset` 落盘并返回本地 `PathBuf`。

pub(super) mod order;

use self::order::Recency;
use super::{view_dependencies::ViewDependencies, Resource};
use crate::app_runtime::{spawn_core, YeziGlobal};
use gpui::{App, Context, Global};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::{IconCycleResult, IconFetchCtx, IconHit, IconReadyPayload};

pub use yezi_core::icons::IconLane;

/// 图标内存容器与预热队列的单表条数上限（LRU 淘汰，已落盘条目淘汰后由后端重新读取）。
pub const ICON_STORE_MAX_ENTRIES: usize = 600;
const MAX_PRELOAD_IN_FLIGHT: usize = 12;
/// 列表组装图标预热单批上限。
pub const ASSEMBLED_ROW_ICON_QUEUE_CAP: usize = 30;
/// 远端资产路径 LRU 上限，仍被视图使用的路径保留到最后一个读者离开。
pub const ASSET_CACHE_MAX_ENTRIES: usize = 120;
/// 动态徽章在前端 `AssetImageCache` 中的短时有效期（与后端 5 分钟代理缓存一致）。
pub const DYNAMIC_ASSET_CACHE_TTL: Duration =
    Duration::from_secs(yezi_core::github::asset_fetch::DYNAMIC_ASSET_TTL_SECS as u64);
/// 远端图标获取失败退避时长（秒）。
pub const ICON_PRELOAD_BACKOFF_SECS: u64 = 30;

/// 仅 `http://` 与 `https://` 视为可交由后端落盘的远端链接。
pub fn is_remote_http_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// 校验路径是否可安全交给 `gpui::img()`（禁止空路径、`http(s)://`、`data:`、`asset://`）。
pub fn is_local_image_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:")
        || lower.starts_with("asset://"))
}

/// 校验图标级别（1..=5，其中 5 为用户显式切空的首字母徽章）。
pub const fn is_pure_level(level: u8) -> bool {
    level >= 1 && level <= 5
}

/// 比较图标优先级（L5 显式徽章 rank 0 最高，其次 L1 < L2 < L3 < L4）。
/// 返回 `Ordering::Less` 表示 `a` 优先级高于 `b`。
pub fn compare_icon_priority(a: u8, b: u8) -> Ordering {
    const fn rank(level: u8) -> u8 {
        match level {
            5 => 0,
            1..=4 => level,
            _ => u8::MAX,
        }
    }
    rank(a).cmp(&rank(b))
}

/// 仅去除外围空白；路径和查询参数可能区分大小写。
fn normalize_url_key(url: &str) -> String {
    url.trim().to_owned()
}

/// 单条应用图标缓存记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconEntry {
    pub path: Option<PathBuf>,
    /// 当前记忆级别（0 表示未定级，1..=5 为纯 L 优先级）。
    pub level: u8,
    /// 用户显式切至 L5 首字母徽章。
    pub is_explicit_badge: bool,
}

const CANDIDATE_RANKS: [usize; 5] = [1, 2, 3, 4, 0];
const WITHOUT_LANE: usize = 4;

fn lane_slot(lane: IconLane) -> usize {
    match lane {
        IconLane::Search => 0,
        IconLane::Trend => 1,
        IconLane::Starred => 2,
        IconLane::Launchpad => 3,
    }
}

/// 每级一个本地备选；每级、每补探通道各保留一个远端候选，随主记录淘汰。
/// 不向 core 请求候选清单，也不探测额外 URL。0 是没有来源级别的旧摘要。
#[derive(Default)]
struct IconChoices {
    standby: [Option<PathBuf>; 5],
    manual: bool,
    pending: [[Option<PendingIcon>; 5]; 5],
    core_retry_gen: [Option<u64>; 4],
}

struct PendingIcon {
    url: String,
    context: Option<IconFetchCtx>,
    gate: Option<IconGateOverride>,
    queued: bool,
}

impl PendingIcon {
    fn slot(&self) -> usize {
        self.context
            .as_ref()
            .map_or(WITHOUT_LANE, |ctx| lane_slot(IconLane::of(ctx).0))
    }
}

impl IconChoices {
    fn remember_remote(&mut self, level: u8, request: PendingIcon) {
        let slot = request.slot();
        if let Some(by_lane) = self.pending.get_mut(usize::from(level)) {
            by_lane[slot] = Some(request);
        }
    }

    fn remember(&mut self, level: u8, path: &Path) {
        if let Some(slot) = self.standby.get_mut(usize::from(level)) {
            *slot = Some(path.to_owned());
        }
    }

    fn next_after_failure(&mut self, bad_path: &Path) -> Option<IconEntry> {
        self.manual = false;
        for slot in &mut self.standby {
            if slot.as_deref() == Some(bad_path) {
                *slot = None;
            }
        }
        CANDIDATE_RANKS.into_iter().find_map(|level| {
            let path = self.standby[level].take()?;
            Some(IconEntry {
                path: Some(path),
                level: level as u8,
                is_explicit_badge: false,
            })
        })
    }
}

/// 调用方可选覆盖的通道世代门控期望值（缺省回退 `IconStore` 内活跃门控）。
#[derive(Debug, Clone, Default)]
pub struct IconGateOverride {
    pub expected_search_id: Option<String>,
    pub expected_board: Option<String>,
    pub expected_gen: Option<u64>,
}

/// `IconStore::admit_icon_hit` 入参。
#[derive(Debug, Clone)]
pub struct AdmitIconHitArgs {
    pub id: String,
    pub path: Option<PathBuf>,
    pub remote_url: Option<String>,
    pub level: Option<u8>,
    pub via: Option<String>,
    pub context: Option<IconFetchCtx>,
    pub gate: Option<IconGateOverride>,
    /// 强制覆盖优先级门禁（用于手动/定格图标轮换，允许离开 L5 或跨级轮换）。
    pub force: bool,
}

impl AdmitIconHitArgs {
    /// 构建基于本地路径的图标命中入参。
    pub fn local(id: impl Into<String>, path: PathBuf) -> Self {
        Self {
            id: id.into(),
            path: Some(path),
            remote_url: None,
            level: None,
            via: None,
            context: None,
            gate: None,
            force: false,
        }
    }

    /// 构建基于远端 URL 的图标命中入参（由 `IconStore` 防重入队下载落盘）。
    pub fn remote(id: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            path: None,
            remote_url: Some(url.into()),
            level: None,
            via: None,
            context: None,
            gate: None,
            force: false,
        }
    }

    /// 构建显式 L5 首字母徽章命中入参。
    pub fn explicit_badge(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            path: None,
            remote_url: None,
            level: Some(5),
            via: None,
            context: None,
            gate: None,
            force: false,
        }
    }

    pub fn level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    pub fn via(mut self, via: impl Into<String>) -> Self {
        self.via = Some(via.into());
        self
    }

    pub fn context(mut self, context: IconFetchCtx) -> Self {
        self.context = Some(context);
        self
    }

    pub fn gate(mut self, gate: IconGateOverride) -> Self {
        self.gate = Some(gate);
        self
    }

    pub fn force(mut self, force: bool) -> Self {
        self.force = force;
        self
    }
}

/// 图标写入被门控拒绝的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmitRejectReason {
    EmptyId,
    EmptyNoop,
    StaleSearchId,
    StaleSearchGen,
    StaleBoard,
    StaleTrendGen,
    StaleStarredGen,
    StaleLaunchpadGen,
    LevelStale,
    NonLocalOrNonRemoteDropped,
}

/// `IconStore::admit_icon_hit` 返回结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmitIconHitResult {
    pub accepted: bool,
    pub target_id: String,
    pub path: Option<PathBuf>,
    pub level: u8,
    pub queued: bool,
    pub reject_reason: Option<AdmitRejectReason>,
}

impl AdmitIconHitResult {
    fn rejected(target_id: String, reason: AdmitRejectReason, level: u8) -> Self {
        Self {
            accepted: false,
            target_id,
            path: None,
            level,
            queued: false,
            reject_reason: Some(reason),
        }
    }
}

/// 带活跃键（搜索 id / 趋势榜单）的世代门控槽。
#[derive(Debug, Clone, Default)]
struct KeyedGateSlot {
    active_key: Option<String>,
    gate: GenGateSlot,
}

#[derive(Debug, Clone, Default)]
struct GenGateSlot {
    active_gen: Option<u64>,
    min_gen_watermark: u64,
    highest_seen_gen: u64,
}

impl GenGateSlot {
    fn advance_watermark(&mut self) {
        self.min_gen_watermark = self.min_gen_watermark.max(self.highest_seen_gen);
    }

    fn set_active(&mut self, gen: Option<u64>) {
        self.active_gen = gen;
    }

    fn check(&mut self, incoming_gen: u64, expected_override: Option<u64>) -> bool {
        let expected = expected_override.or(self.active_gen);
        if let Some(exp) = expected {
            if incoming_gen != exp {
                return false;
            }
        }
        if self.min_gen_watermark > 0 && incoming_gen <= self.min_gen_watermark {
            return false;
        }
        self.highest_seen_gen = self.highest_seen_gen.max(incoming_gen);
        true
    }
}

fn insert_bounded_lru<V>(
    map: &mut HashMap<String, V>,
    order: &mut Recency<String>,
    key: String,
    value: V,
    max_entries: usize,
) -> Option<String> {
    order.touch(&key);
    map.insert(key, value);
    if map.len() <= max_entries {
        return None;
    }
    let oldest = order.pop_oldest()?;
    map.remove(&oldest);
    Some(oldest)
}

pub(super) struct IconWrites(pub HashMap<String, String>);

impl gpui::EventEmitter<IconWrites> for IconStore {}

/// 原生 GPUI 图标状态机与本地落盘调度器（挂在 GPUI `Entity<IconStore>` 中）。
pub struct IconStore {
    session: u64,
    views: ViewDependencies,
    changed: HashSet<Resource>,
    entries: HashMap<String, IconEntry>,
    entry_order: RefCell<Recency<String>>,
    choices: HashMap<String, IconChoices>,
    url_to_path: HashMap<String, PathBuf>,
    url_order: RefCell<Recency<String>>,
    source_url_by_id: HashMap<String, String>,
    pending_urls: HashMap<String, HashSet<String>>,
    preload_queue: HashMap<String, HashSet<String>>,
    backoff_until: HashMap<String, Instant>,
    retried_decode_failures: HashSet<String>,
    preload_scheduled: bool,
    preload_in_flight: usize,
    search_gate: KeyedGateSlot,
    trend_gate: KeyedGateSlot,
    starred_gate: GenGateSlot,
    awaiting_starred_session: bool,
    launchpad_gate: GenGateSlot,
}

impl Default for IconStore {
    fn default() -> Self {
        Self::new()
    }
}

impl IconStore {
    pub fn new() -> Self {
        Self {
            session: 0,
            views: Default::default(),
            changed: HashSet::new(),
            entries: HashMap::new(),
            entry_order: RefCell::default(),
            choices: HashMap::new(),
            url_to_path: HashMap::new(),
            url_order: RefCell::default(),
            source_url_by_id: HashMap::new(),
            pending_urls: HashMap::new(),
            preload_queue: HashMap::new(),
            backoff_until: HashMap::new(),
            retried_decode_failures: HashSet::new(),
            preload_scheduled: false,
            preload_in_flight: 0,
            search_gate: KeyedGateSlot::default(),
            trend_gate: KeyedGateSlot::default(),
            starred_gate: GenGateSlot::default(),
            awaiting_starred_session: false,
            launchpad_gate: GenGateSlot::default(),
        }
    }

    /// 注册到 GPUI `Global` 便于任意组件共享读取（通常配合 `Entity<IconStore>` 使用）。
    pub fn install_global(cx: &mut App, store: gpui::Entity<Self>) {
        cx.set_global(GlobalIconStore(store));
    }

    pub fn try_global(cx: &App) -> Option<gpui::Entity<Self>> {
        cx.try_global::<GlobalIconStore>().map(|g| g.0.clone())
    }

    /// 读取规范化后的图标缓存条目。
    pub fn entry(&self, id: &str) -> Option<&IconEntry> {
        let key = canonical_lookup_id(id);
        if key.is_empty() {
            return None;
        }
        let entry = self.entries.get(&key)?;
        self.entry_order.borrow_mut().touch(&key);
        Some(entry)
    }

    /// 读取已落盘且非 L5 显式徽章的本地路径。
    pub fn resolved_path(&self, id: &str) -> Option<&PathBuf> {
        let entry = self.entry(id)?;
        if entry.is_explicit_badge {
            return None;
        }
        entry.path.as_ref().filter(|p| is_local_image_path(p))
    }

    /// 判断是否已定格为 L5 显式首字母徽章。
    pub fn is_explicit_badge(&self, id: &str) -> bool {
        self.entry(id).is_some_and(|e| e.is_explicit_badge)
    }

    /// 读取 URL 维度已落盘的本地路径。
    pub fn cached_path_for_url(&self, url: &str) -> Option<&PathBuf> {
        let norm = normalize_url_key(url);
        if norm.is_empty() {
            return None;
        }
        let path = self
            .url_to_path
            .get(&norm)
            .filter(|p| is_local_image_path(p))?;
        self.url_order.borrow_mut().touch(&norm);
        Some(path)
    }

    /// 渲染阶段只读判断：该远端图标是否需要调度后台落盘请求（避免重复 `defer`）。
    pub fn should_request_remote_icon(&self, app_id: Option<&str>, remote_url: &str) -> bool {
        let trimmed = remote_url.trim();
        if !is_remote_http_url(trimmed) {
            return false;
        }
        if let Some(id) = app_id.map(canonical_lookup_id).filter(|s| !s.is_empty()) {
            if self.is_explicit_badge(&id) {
                return false;
            }
        }
        let norm_url = normalize_url_key(trimmed);
        if let Some(cached) = self.url_to_path.get(&norm_url) {
            if is_local_image_path(cached) {
                return false;
            }
        }
        if self.pending_urls.contains_key(&norm_url) || self.preload_queue.contains_key(trimmed) {
            return false;
        }
        if let Some(until) = self.backoff_until.get(&norm_url) {
            if *until > Instant::now() {
                return false;
            }
        }
        true
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn pending_count(&self) -> usize {
        self.pending_urls.len() + self.preload_queue.len()
    }

    /// 设置搜索通道活跃世代门控。
    pub fn set_search_gate(&mut self, search_id: Option<String>, gen: Option<u64>) {
        self.search_gate.active_key = search_id.filter(|s| !s.trim().is_empty());
        self.search_gate.gate.active_gen = gen;
    }

    /// 推进搜索通道水位并切换 `search_id`，丢弃先前搜索的在途补图。
    pub fn advance_search_gate(&mut self, search_id: Option<String>) {
        self.search_gate.gate.advance_watermark();
        self.search_gate.active_key = search_id.filter(|s| !s.trim().is_empty());
        self.search_gate.gate.active_gen = None;
    }

    /// 设置趋势通道活跃榜单与世代门控；切换榜单时自动推进水位。
    pub fn set_trend_gate(&mut self, board: Option<String>, gen: Option<u64>) {
        let next_board = board.and_then(|b| {
            let trimmed = b.trim().to_ascii_lowercase();
            (!trimmed.is_empty()).then_some(trimmed)
        });
        if let (Some(prev), Some(next)) = (&self.trend_gate.active_key, &next_board) {
            if prev != next {
                self.trend_gate.gate.advance_watermark();
            }
        } else if next_board.is_none() && self.trend_gate.active_key.is_some() {
            self.trend_gate.gate.advance_watermark();
        }
        self.trend_gate.active_key = next_board;
        self.trend_gate.gate.active_gen = gen;
    }

    /// 趋势强刷时推进世代水位。
    pub fn advance_trend_gate(&mut self) {
        self.trend_gate.gate.advance_watermark();
    }

    /// 设置 Starred 通道活跃世代。
    pub fn set_starred_gate(&mut self, gen: Option<u64>) {
        if gen.is_some_and(|g| g > self.starred_gate.min_gen_watermark) {
            self.awaiting_starred_session = false;
        }
        self.starred_gate.set_active(gen);
    }

    /// Starred 新查询时推进世代水位。
    pub fn advance_starred_gate(&mut self) {
        self.starred_gate.advance_watermark();
    }

    /// 设置 Launchpad 通道活跃世代。
    pub fn set_launchpad_gate(&mut self, gen: Option<u64>) {
        self.launchpad_gate.set_active(gen);
    }

    /// Launchpad 刷新时推进世代水位。
    pub fn advance_launchpad_gate(&mut self) {
        self.launchpad_gate.advance_watermark();
    }

    fn check_and_record_gate(
        &mut self,
        ctx: Option<&IconFetchCtx>,
        gate_override: Option<&IconGateOverride>,
    ) -> Result<(), AdmitRejectReason> {
        let Some(ctx) = ctx else {
            return Ok(());
        };
        match ctx {
            IconFetchCtx::Search { search_id, gen } => {
                let expected_sid = gate_override
                    .and_then(|g| g.expected_search_id.as_deref())
                    .or(self.search_gate.active_key.as_deref())
                    .map(str::trim)
                    .unwrap_or("");
                let incoming_sid = search_id.trim();
                if !expected_sid.is_empty()
                    && !incoming_sid.is_empty()
                    && !expected_sid.eq_ignore_ascii_case(incoming_sid)
                {
                    return Err(AdmitRejectReason::StaleSearchId);
                }
                let expected_gen = gate_override
                    .and_then(|g| g.expected_gen)
                    .or(self.search_gate.gate.active_gen);
                if let Some(exp) = expected_gen {
                    if *gen != exp {
                        return Err(AdmitRejectReason::StaleSearchGen);
                    }
                }
                if self.search_gate.gate.min_gen_watermark > 0
                    && *gen <= self.search_gate.gate.min_gen_watermark
                {
                    return Err(AdmitRejectReason::StaleSearchGen);
                }
                self.search_gate.gate.highest_seen_gen =
                    self.search_gate.gate.highest_seen_gen.max(*gen);
                Ok(())
            }
            IconFetchCtx::Trend { board, gen } => {
                let expected_board = gate_override
                    .and_then(|g| g.expected_board.as_deref())
                    .or(self.trend_gate.active_key.as_deref())
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_default();
                let incoming_board = board.trim().to_ascii_lowercase();
                if !expected_board.is_empty()
                    && !incoming_board.is_empty()
                    && expected_board != incoming_board
                {
                    return Err(AdmitRejectReason::StaleBoard);
                }
                let expected_gen = gate_override
                    .and_then(|g| g.expected_gen)
                    .or(self.trend_gate.gate.active_gen);
                if let Some(exp) = expected_gen {
                    if *gen != exp {
                        return Err(AdmitRejectReason::StaleTrendGen);
                    }
                }
                if self.trend_gate.gate.min_gen_watermark > 0
                    && *gen <= self.trend_gate.gate.min_gen_watermark
                {
                    return Err(AdmitRejectReason::StaleTrendGen);
                }
                self.trend_gate.gate.highest_seen_gen =
                    self.trend_gate.gate.highest_seen_gen.max(*gen);
                Ok(())
            }
            IconFetchCtx::Starred { gen } => {
                let expected_gen = gate_override.and_then(|g| g.expected_gen);
                if self.awaiting_starred_session || !self.starred_gate.check(*gen, expected_gen) {
                    return Err(AdmitRejectReason::StaleStarredGen);
                }
                Ok(())
            }
            IconFetchCtx::Launchpad { gen } => {
                let expected_gen = gate_override.and_then(|g| g.expected_gen);
                if !self.launchpad_gate.check(*gen, expected_gen) {
                    return Err(AdmitRejectReason::StaleLaunchpadGen);
                }
                Ok(())
            }
        }
    }

    pub(crate) fn track(&self, id: Option<&str>, url: Option<&str>, window: &mut gpui::Window) {
        if let Some(id) = id {
            self.views
                .track(Resource::Icon(canonical_lookup_id(id)), window);
        }
        if let Some(url) = url {
            self.views
                .track(Resource::IconUrl(normalize_url_key(url)), window);
        }
    }

    fn changed(&mut self, key: Resource, cx: &mut Context<Self>) {
        if self.changed.is_empty() {
            let store = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = store.update(cx, |store, cx| {
                    let changes = std::mem::take(&mut store.changed);
                    let mut writes = HashMap::new();
                    for change in &changes {
                        let Resource::Icon(id) = change else { continue };
                        let Some(entry) = store.entries.get(id) else {
                            continue;
                        };
                        if let Some(path) = &entry.path {
                            writes.insert(id.clone(), path.to_string_lossy().into_owned());
                        } else if entry.is_explicit_badge {
                            writes.insert(id.clone(), String::new());
                        }
                    }
                    if !writes.is_empty() {
                        cx.emit(IconWrites(writes));
                    }
                    crate::frame_trace::count("notify.icons");
                    store.views.notify(&changes, cx);
                });
            });
        }
        self.changed.insert(key);
    }

    fn remember_entry(&mut self, id_lower: String, entry: IconEntry, cx: &mut Context<Self>) {
        let old = self.entries.get(&id_lower);
        if old == Some(&entry) {
            self.entry_order.get_mut().touch(&id_lower);
            return;
        }
        if entry.is_explicit_badge {
            self.choices.remove(&id_lower);
        } else if let Some(previous) =
            old.filter(|e| e.level != entry.level && e.path != entry.path)
        {
            if let Some(path) = &previous.path {
                self.choices
                    .entry(id_lower.clone())
                    .or_default()
                    .remember(previous.level, path);
            }
        }
        if old.and_then(|e| e.path.as_ref()) != entry.path.as_ref()
            || old.is_some_and(|e| e.is_explicit_badge) != entry.is_explicit_badge
        {
            self.changed(Resource::Icon(id_lower.clone()), cx);
        }
        if let Some(evicted) = insert_bounded_lru(
            &mut self.entries,
            self.entry_order.get_mut(),
            id_lower,
            entry,
            ICON_STORE_MAX_ENTRIES,
        ) {
            self.choices.remove(&evicted);
            self.source_url_by_id.remove(&evicted);
            self.retried_decode_failures.remove(&evicted);
        }
    }

    fn remember_url_path(&mut self, url_norm: String, path: PathBuf, cx: &mut Context<Self>) {
        if self.url_to_path.get(&url_norm) == Some(&path) {
            self.url_order.get_mut().touch(&url_norm);
            return;
        }
        self.changed(Resource::IconUrl(url_norm.clone()), cx);
        let _ = insert_bounded_lru(
            &mut self.url_to_path,
            self.url_order.get_mut(),
            url_norm,
            path,
            ICON_STORE_MAX_ENTRIES,
        );
    }

    pub(super) fn clear_session(&mut self, cx: &mut Context<Self>) {
        self.session = self.session.wrapping_add(1);
        // 核心 IconReady 不携带会话号，首张图到达前也要封住旧世代。
        self.awaiting_starred_session = true;
        self.starred_gate.min_gen_watermark = self
            .starred_gate
            .min_gen_watermark
            .max(self.starred_gate.active_gen.unwrap_or_default())
            .max(YeziGlobal::try_global(cx).map_or(0, |global| {
                global.core.icons().lane_generation(IconLane::Starred)
            }));
        self.advance_starred_gate();
        self.set_starred_gate(None);
        self.pending_urls.clear();
        self.preload_queue.clear();
        self.source_url_by_id.clear();
        self.backoff_until.clear();
        self.retried_decode_failures.clear();
        self.choices.clear();
        self.entries.retain(|_, e| e.is_explicit_badge);
        self.url_to_path.clear();
        for id in std::mem::take(self.entry_order.get_mut()).into_oldest() {
            if self.entries.contains_key(&id) {
                self.entry_order.get_mut().touch(&id);
            } else {
                self.changed(Resource::Icon(id), cx);
            }
        }
        for url in std::mem::take(self.url_order.get_mut()).into_oldest() {
            self.changed(Resource::IconUrl(url), cx);
        }
    }

    /// 统一图标准入入口：执行四路世代门控、L1–L5 优先级单调检查与 `force` 手动轮换覆盖，
    /// 并对仅含远端 URL 的条目通过防重队列调用 `yezi-core` 落盘。
    pub fn admit_icon_hit(
        &mut self,
        args: AdmitIconHitArgs,
        cx: &mut Context<Self>,
    ) -> AdmitIconHitResult {
        let target_id = canonical_lookup_id(&args.id);
        if target_id.is_empty() {
            return AdmitIconHitResult::rejected(target_id, AdmitRejectReason::EmptyId, 0);
        }

        let pure_level = args.level.filter(|&l| is_pure_level(l));
        // L5 显式空徽章：仅当无实图且 level == 5 时定格首字母徽章。
        let local_path = args.path.filter(|p| is_local_image_path(p));
        let remote_url = args
            .remote_url
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());

        if local_path.is_none() && remote_url.is_none() {
            if pure_level == Some(5) && args.force {
                if let Err(reason) =
                    self.check_and_record_gate(args.context.as_ref(), args.gate.as_ref())
                {
                    return AdmitIconHitResult::rejected(target_id, reason, 0);
                }
                self.retried_decode_failures.remove(&target_id);
                self.source_url_by_id.remove(&target_id);
                self.remember_entry(
                    target_id.clone(),
                    IconEntry {
                        path: None,
                        level: 5,
                        is_explicit_badge: true,
                    },
                    cx,
                );
                return AdmitIconHitResult {
                    accepted: true,
                    target_id,
                    path: None,
                    level: 5,
                    queued: false,
                    reject_reason: None,
                };
            }
            return AdmitIconHitResult::rejected(target_id, AdmitRejectReason::EmptyNoop, 0);
        }

        if let Err(reason) = self.check_and_record_gate(args.context.as_ref(), args.gate.as_ref()) {
            return AdmitIconHitResult::rejected(target_id, reason, 0);
        }

        let existing = self.entries.get(&target_id).cloned();
        if let Some(cur) = existing.as_ref().filter(|_| !args.force) {
            let manual = self.choices.get(&target_id).is_some_and(|c| c.manual);
            let weaker = cur.path.is_some()
                && compare_icon_priority(pure_level.unwrap_or(0), cur.level) == Ordering::Greater;
            if cur.is_explicit_badge || manual || weaker {
                // 迟到的低优先级图不抢占当前图，但当前图还未必能解码。
                if !manual && !cur.is_explicit_badge {
                    if let Some(path) = local_path
                        .as_ref()
                        .filter(|p| Some(*p) != cur.path.as_ref())
                    {
                        self.choices
                            .entry(target_id.clone())
                            .or_default()
                            .remember(pure_level.unwrap_or(0), path);
                    } else if local_path.is_none() {
                        if let Some(url) = remote_url.filter(|url| is_remote_http_url(url)) {
                            self.choices
                                .entry(target_id.clone())
                                .or_default()
                                .remember_remote(
                                    pure_level.unwrap_or(0),
                                    PendingIcon {
                                        url,
                                        context: args.context,
                                        gate: args.gate,
                                        queued: false,
                                    },
                                );
                        }
                    }
                }
                return AdmitIconHitResult::rejected(
                    target_id,
                    AdmitRejectReason::LevelStale,
                    cur.level,
                );
            }
        }

        let next_level = if args.force {
            // 同 URL 也可能有较早的预热请求。保留其他应用共享的请求，移除本轮换目标。
            for aliases in self
                .preload_queue
                .values_mut()
                .chain(self.pending_urls.values_mut())
            {
                aliases.remove(&target_id);
            }
            self.choices.remove(&target_id);
            pure_level.unwrap_or(0)
        } else {
            pure_level.unwrap_or(0)
        };

        if let Some(path) = local_path {
            self.forget_pending_rank(&target_id, next_level);
            if args.force || remote_url.is_none() {
                self.retried_decode_failures.remove(&target_id);
            }
            if args.force {
                super::local_image::invalidate(&path, cx);
            }
            if let Some(url) = remote_url.as_deref().filter(|u| is_remote_http_url(u)) {
                let norm = normalize_url_key(url);
                self.source_url_by_id
                    .insert(target_id.clone(), url.to_string());
                self.remember_url_path(norm, path.clone(), cx);
            } else if args.force || existing.as_ref().and_then(|e| e.path.as_ref()) != Some(&path) {
                self.source_url_by_id.remove(&target_id);
            }
            self.remember_entry(
                target_id.clone(),
                IconEntry {
                    path: Some(path.clone()),
                    level: next_level,
                    is_explicit_badge: false,
                },
                cx,
            );
            return AdmitIconHitResult {
                accepted: true,
                target_id,
                path: Some(path),
                level: next_level,
                queued: false,
                reject_reason: None,
            };
        }

        // 无本地路径时，若传入的是本地路径字符串则直接转 PathBuf；若为 http(s) URL 则入队落盘。
        let Some(url) = remote_url else {
            return AdmitIconHitResult::rejected(
                target_id,
                AdmitRejectReason::NonLocalOrNonRemoteDropped,
                0,
            );
        };
        if !is_remote_http_url(&url) {
            let candidate = PathBuf::from(&url);
            if !is_local_image_path(&candidate) {
                return AdmitIconHitResult::rejected(
                    target_id,
                    AdmitRejectReason::NonLocalOrNonRemoteDropped,
                    0,
                );
            }
            self.forget_pending_rank(&target_id, next_level);
            self.retried_decode_failures.remove(&target_id);
            self.source_url_by_id.remove(&target_id);
            self.remember_entry(
                target_id.clone(),
                IconEntry {
                    path: Some(candidate.clone()),
                    level: next_level,
                    is_explicit_badge: false,
                },
                cx,
            );
            return AdmitIconHitResult {
                accepted: true,
                target_id,
                path: Some(candidate),
                level: next_level,
                queued: false,
                reject_reason: None,
            };
        }

        let norm_url = normalize_url_key(&url);
        if args.force {
            self.retried_decode_failures.remove(&target_id);
            self.source_url_by_id.remove(&target_id);
        }

        // 先查 URL 维度的已落盘本地缓存。
        if let Some(cached) = self.url_to_path.get(&norm_url).cloned() {
            if is_local_image_path(&cached) {
                self.forget_pending_rank(&target_id, next_level);
                self.source_url_by_id.insert(target_id.clone(), url.clone());
                self.remember_entry(
                    target_id.clone(),
                    IconEntry {
                        path: Some(cached.clone()),
                        level: next_level,
                        is_explicit_badge: false,
                    },
                    cx,
                );
                return AdmitIconHitResult {
                    accepted: true,
                    target_id,
                    path: Some(cached),
                    level: next_level,
                    queued: false,
                    reject_reason: None,
                };
            }
            self.url_to_path.remove(&norm_url);
        }

        // URL 仅表示待下载，不能把当前仍在显示的 L3 提前标成 L1。
        let preserved = existing.filter(|_| !args.force);
        let preserved_path = preserved.as_ref().and_then(|e| e.path.clone());
        self.remember_entry(
            target_id.clone(),
            IconEntry {
                path: preserved_path.clone(),
                level: preserved.map_or(0, |e| e.level),
                is_explicit_badge: false,
            },
            cx,
        );
        let queued = self.enqueue_remote_fetch(&target_id, &url, cx);
        if queued {
            self.choices
                .entry(target_id.clone())
                .or_default()
                .remember_remote(
                    next_level,
                    PendingIcon {
                        url: norm_url,
                        context: args.context,
                        gate: args.gate,
                        queued,
                    },
                );
        }
        AdmitIconHitResult {
            accepted: true,
            target_id,
            path: preserved_path,
            level: next_level,
            queued,
            reject_reason: None,
        }
    }

    /// 流式补探已发现图标但写盘失败时，按应用和 lane 世代补一次落盘。
    pub fn admit_core_icon_ready(
        &mut self,
        payload: &IconReadyPayload,
        cx: &mut Context<Self>,
    ) -> AdmitIconHitResult {
        let id = canonical_lookup_id(&payload.id);
        let local = is_local_image_path(&payload.path);
        let url = is_remote_http_url(&payload.url).then(|| payload.url.trim().to_owned());
        if id.is_empty() {
            return AdmitIconHitResult::rejected(id, AdmitRejectReason::EmptyId, 0);
        }
        let retry = if !local && url.is_some() {
            if let Err(reason) = self.check_and_record_gate(Some(&payload.context), None) {
                return AdmitIconHitResult::rejected(id, reason, 0);
            }
            let (lane, gen) = IconLane::of(&payload.context);
            let slot = lane_slot(lane);
            if self.choices.get(&id).and_then(|c| c.core_retry_gen[slot]) == Some(gen) {
                return AdmitIconHitResult::rejected(id, AdmitRejectReason::EmptyNoop, 0);
            }
            Some((slot, gen))
        } else {
            None
        };
        let mut args = AdmitIconHitArgs::local(&id, payload.path.clone())
            .via(&payload.via)
            .context(payload.context.clone());
        args.level = u8::try_from(payload.level).ok();
        args.remote_url = url;
        let result = self.admit_icon_hit(args, cx);
        if let Some((slot, gen)) = retry {
            if let Some(choices) = self.choices.get_mut(&id) {
                let level = usize::try_from(payload.level).unwrap_or(0);
                let waiting = choices
                    .pending
                    .get(level)
                    .and_then(|by_lane| by_lane[slot].as_ref())
                    .is_some_and(|waiting| waiting.url == payload.url.trim());
                if result.queued || waiting {
                    choices.core_retry_gen[slot] = Some(gen);
                }
            }
        }
        result
    }

    /// 用户的明确轮换可以越级；同一会话未完成的自动探测不能改回旧选择。
    pub fn admit_icon_cycle_result(
        &mut self,
        app_id: &str,
        cycle: &IconCycleResult,
        cx: &mut Context<Self>,
    ) -> AdmitIconHitResult {
        if cycle.is_cataloged {
            return self.admit_restored_icon(app_id, cycle, cx);
        }
        let result = self.admit_cycle(app_id, cycle, true, cx);
        if result.path.is_some() {
            self.choices
                .entry(result.target_id.clone())
                .or_default()
                .manual = true;
        }
        result
    }

    /// 只有明确的轮换结果可以创建锁定徽章。未收录的旧 L5 恢复与探测为空
    /// 共用 DTO，不能据此覆盖已显示的实图或锁定后续补探。
    pub(crate) fn admit_restored_icon(
        &mut self,
        app_id: &str,
        cycle: &IconCycleResult,
        cx: &mut Context<Self>,
    ) -> AdmitIconHitResult {
        let id = canonical_lookup_id(app_id);
        if cycle.is_cataloged {
            // Core 的目录确认解除未收录时的选择，不依赖旧列表项是否已刷新。
            if self.is_explicit_badge(&id) {
                self.remember_entry(
                    id.clone(),
                    IconEntry {
                        path: None,
                        level: 0,
                        is_explicit_badge: false,
                    },
                    cx,
                );
            }
            if let Some(choices) = self.choices.get_mut(&id) {
                choices.manual = false;
            }
        } else if self.is_explicit_badge(&id) || self.choices.get(&id).is_some_and(|c| c.manual) {
            return AdmitIconHitResult::rejected(
                id,
                AdmitRejectReason::LevelStale,
                self.entry(app_id).map_or(0, |e| e.level),
            );
        }
        if cycle.level == 5 {
            return AdmitIconHitResult::rejected(id, AdmitRejectReason::EmptyNoop, 0);
        }
        self.admit_cycle(app_id, cycle, false, cx)
    }

    fn admit_cycle(
        &mut self,
        app_id: &str,
        cycle: &IconCycleResult,
        force: bool,
        cx: &mut Context<Self>,
    ) -> AdmitIconHitResult {
        if cycle.level == 5 {
            return self.admit_icon_hit(AdmitIconHitArgs::explicit_badge(app_id).force(force), cx);
        }
        let remote = cycle.remote_url.trim();
        let mut args = if let Some(path) = cycle.path.as_ref().filter(|p| is_local_image_path(p)) {
            let mut args = AdmitIconHitArgs::local(app_id, path.clone());
            if is_remote_http_url(remote) {
                args.remote_url = Some(remote.to_owned());
            }
            args
        } else if is_remote_http_url(remote) {
            AdmitIconHitArgs::remote(app_id, remote)
        } else {
            return AdmitIconHitResult::rejected(
                canonical_lookup_id(app_id),
                AdmitRejectReason::EmptyNoop,
                0,
            );
        };
        args.level = u8::try_from(cycle.level).ok();
        self.admit_icon_hit(args.force(force), cx)
    }

    /// 针对已有远端图标 URL 的列表行触发按需落盘（同 URL 自动防重与单飞）。
    pub fn ensure_remote_icon(
        &mut self,
        app_id: Option<&str>,
        remote_url: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let trimmed = remote_url.trim();
        if !is_remote_http_url(trimmed) {
            return false;
        }
        let norm_id = app_id.map(canonical_lookup_id).unwrap_or_default();
        if !norm_id.is_empty() {
            // 列表中的旧 URL 不能替换已选图标或抢占另一来源的轮换请求。
            if self.entries.get(&norm_id).is_some_and(|entry| {
                entry.is_explicit_badge
                    || entry.path.is_some()
                    || self
                        .source_url_by_id
                        .get(&norm_id)
                        .is_some_and(|source| source != trimmed)
            }) {
                return false;
            }
            self.source_url_by_id
                .insert(norm_id.clone(), trimmed.to_owned());
        }
        let norm_url = normalize_url_key(trimmed);
        if let Some(cached) = self.url_to_path.get(&norm_url).cloned() {
            if is_local_image_path(&cached) {
                if !norm_id.is_empty() {
                    let level = self.entries.get(&norm_id).map(|e| e.level).unwrap_or(0);
                    self.remember_entry(
                        norm_id,
                        IconEntry {
                            path: Some(cached),
                            level,
                            is_explicit_badge: false,
                        },
                        cx,
                    );
                }
                return false;
            }
            self.url_to_path.remove(&norm_url);
        }
        self.enqueue_remote_fetch(&norm_id, trimmed, cx)
    }

    /// 按 `(app_id, icon)` 行分流预热：本地图片路径直接入表，远端 `http(s)` 链接走 [`Self::queue_assembled_row_icons`]。
    pub fn queue_row_icons(&mut self, rows: &[(String, String)], cx: &mut Context<Self>) {
        let mut remote: Vec<(&str, &str)> = Vec::new();
        for (id, icon) in rows {
            if is_remote_http_url(icon) {
                remote.push((id.as_str(), icon.as_str()));
            } else if is_local_image_path(Path::new(icon)) {
                self.admit_icon_hit(
                    AdmitIconHitArgs::local(id.as_str(), PathBuf::from(icon)),
                    cx,
                );
            }
        }
        if !remote.is_empty() {
            self.queue_assembled_row_icons(&remote, cx);
        }
    }

    /// 批量预热已组装列表行的远端图标（单批最多 [`ASSEMBLED_ROW_ICON_QUEUE_CAP`] 条）。
    pub fn queue_assembled_row_icons(&mut self, rows: &[(&str, &str)], cx: &mut Context<Self>) {
        let mut count = 0usize;
        let mut seen = HashSet::new();
        for &(id, url) in rows {
            if count >= ASSEMBLED_ROW_ICON_QUEUE_CAP {
                break;
            }
            let trimmed = url.trim();
            if !is_remote_http_url(trimmed) {
                continue;
            }
            let norm_url = normalize_url_key(trimmed);
            if !seen.insert((canonical_lookup_id(id), norm_url)) {
                continue;
            }
            if self.ensure_remote_icon((!id.trim().is_empty()).then_some(id), trimmed, cx) {
                count += 1;
            }
        }
    }

    /// 同路径可能只命中 URL 索引。显式覆盖失败不应删除另一个应用图标。
    pub(crate) fn reject_path(
        &mut self,
        id: Option<&str>,
        url: Option<&str>,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = id.filter(|id| self.resolved_path(id).is_some_and(|p| p == path)) {
            self.report_decode_failure(id, cx);
        } else if let Some(url) =
            url.filter(|url| self.cached_path_for_url(url).is_some_and(|p| p == path))
        {
            let norm = normalize_url_key(url);
            self.url_to_path.remove(&norm);
            self.url_order.get_mut().remove(&norm);
            self.changed(Resource::IconUrl(norm.clone()), cx);
            self.backoff_until.insert(
                norm,
                Instant::now() + Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS),
            );
        }
    }

    /// 当已入库路径在磁盘被 core LRU 淘汰或 GPUI 解码失败时，清除坏条目并仅重请一次。
    pub fn report_decode_failure(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let key = canonical_lookup_id(id);
        if key.is_empty() {
            return false;
        }
        let active = self.entries.get(&key).cloned();
        let old_level = active.as_ref().map_or(0, |e| e.level);
        if let Some(bad_path) = active.and_then(|e| e.path) {
            let next = self
                .choices
                .get_mut(&key)
                .and_then(|c| c.next_after_failure(&bad_path));
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.path = None;
                entry.level = 0;
            }
            let stale: Vec<_> = self
                .url_to_path
                .iter()
                .filter(|(_, p)| **p == bad_path)
                .map(|(k, _)| k.clone())
                .collect();
            for url in stale {
                self.url_to_path.remove(&url);
                self.url_order.get_mut().remove(&url);
                self.changed(Resource::IconUrl(url), cx);
            }
            self.changed(Resource::Icon(key.clone()), cx);
            if let Some(next) = next {
                self.source_url_by_id.remove(&key);
                self.remember_entry(key.clone(), next, cx);
                return self.try_deferred_icon(&key, cx);
            }
            if self.try_deferred_icon(&key, cx) {
                return true;
            }
            if self.resolved_path(&key).is_some() {
                return false;
            }
        }
        let source_url = self.source_url_by_id.get(&key).cloned();

        let Some(url) = source_url.filter(|u| is_remote_http_url(u)) else {
            return false;
        };
        let norm_url = normalize_url_key(&url);
        if !self.retried_decode_failures.insert(key.clone()) {
            self.backoff_until.insert(
                norm_url,
                Instant::now() + Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS),
            );
            return false;
        }
        self.backoff_until.remove(&norm_url);
        let queued = self.enqueue_remote_fetch(&key, &url, cx);
        if queued {
            self.choices.entry(key).or_default().remember_remote(
                old_level,
                PendingIcon {
                    url: norm_url,
                    context: None,
                    gate: None,
                    queued,
                },
            );
        }
        queued
    }

    fn forget_pending_rank(&mut self, id: &str, level: u8) {
        // 同级的新实图已到；之前排队的 URL 即使随后同级命中，也不是当前候选。
        if let Some(waiters) = self
            .choices
            .get_mut(id)
            .and_then(|choices| choices.pending.get_mut(usize::from(level)))
        {
            *waiters = Default::default();
        }
    }

    fn try_deferred_icon(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let visible = self
            .entry(id)
            .and_then(|e| e.path.as_ref().map(|_| e.level));
        for level in CANDIDATE_RANKS {
            if visible.is_some_and(|current| {
                compare_icon_priority(level as u8, current) != Ordering::Less
            }) {
                break;
            }
            for slot in 0..=WITHOUT_LANE {
                let Some(candidate) = self
                    .choices
                    .get_mut(id)
                    .and_then(|choices| choices.pending[level][slot].take_if(|req| !req.queued))
                else {
                    continue;
                };
                let mut args = AdmitIconHitArgs::remote(id, candidate.url).level(level as u8);
                args.context = candidate.context;
                args.gate = candidate.gate;
                let result = self.admit_icon_hit(args, cx);
                if result.queued || result.accepted && result.path.is_some() {
                    return result.queued;
                }
            }
        }
        false
    }

    fn enqueue_remote_fetch(
        &mut self,
        id_lower: &str,
        remote_url: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let norm_url = normalize_url_key(remote_url);
        if norm_url.is_empty() {
            return false;
        }
        if let Some(until) = self.backoff_until.get(&norm_url) {
            if *until > Instant::now() {
                return false;
            }
            self.backoff_until.remove(&norm_url);
        }
        if let Some(aliases) = self.pending_urls.get_mut(&norm_url) {
            if !id_lower.is_empty() {
                aliases.insert(id_lower.to_string());
            }
            return true;
        }
        let entry = self.preload_queue.entry(norm_url).or_default();
        if !id_lower.is_empty() {
            entry.insert(id_lower.to_string());
        }
        while self.preload_queue.len() > ICON_STORE_MAX_ENTRIES {
            let Some(first_key) = self.preload_queue.keys().next().cloned() else {
                break;
            };
            self.preload_queue.remove(&first_key);
        }
        self.schedule_preload_drain(cx);
        true
    }

    fn schedule_preload_drain(&mut self, cx: &mut Context<Self>) {
        if self.preload_scheduled
            || self.preload_queue.is_empty()
            || self.preload_in_flight >= MAX_PRELOAD_IN_FLIGHT
        {
            return;
        }
        self.preload_scheduled = true;
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| {
                this.drain_preload_queue(cx);
            });
        });
    }

    /// 排空预热队列并通过 `YeziGlobal` 派发 `core.icons().get_or_fetch_icon`。
    pub fn drain_preload_queue(&mut self, cx: &mut Context<Self>) {
        self.preload_scheduled = false;
        if self.preload_queue.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            self.preload_queue.clear();
            return;
        };
        let core = global.core.clone();

        while self.preload_in_flight < MAX_PRELOAD_IN_FLIGHT {
            let Some(url) = self.preload_queue.keys().next().cloned() else {
                break;
            };
            let aliases = self.preload_queue.remove(&url).unwrap_or_default();
            let norm_url = normalize_url_key(&url);
            if let Some(cached) = self.url_to_path.get(&norm_url).cloned() {
                if is_local_image_path(&cached) {
                    self.apply_fetched_path(&aliases, &norm_url, &cached, cx);
                    continue;
                }
            }
            if let Some(pending_aliases) = self.pending_urls.get_mut(&norm_url) {
                pending_aliases.extend(aliases);
                continue;
            }
            if let Some(until) = self.backoff_until.get(&norm_url) {
                if *until > Instant::now() {
                    continue;
                }
            }

            let primary_id = aliases.iter().next().cloned();
            let fetched_for = primary_id.clone();
            self.pending_urls.insert(norm_url.clone(), aliases);
            self.preload_in_flight += 1;
            crate::frame_trace::count("24.icon.dispatched");
            let core_cloned = core.clone();
            let url_for_fetch = url.clone();
            let norm_for_done = norm_url.clone();
            let session = self.session;

            spawn_core(
                cx,
                async move {
                    core_cloned
                        .icons()
                        .get_or_fetch_icon(primary_id.as_deref(), &url_for_fetch)
                        .await
                },
                move |this, res, cx| {
                    // Old-session work still occupies capacity until it really
                    // completes. Retire its permit, never the newer URL entry.
                    this.preload_in_flight -= 1;
                    this.schedule_preload_drain(cx);
                    if this.session != session {
                        return;
                    }
                    let aliases = this.pending_urls.remove(&norm_for_done).unwrap_or_default();
                    match res {
                        Ok(hit) if is_local_image_path(&hit.path) => {
                            this.record_download(&url, fetched_for.as_deref(), &aliases, hit, cx);
                        }
                        _ => this.finish_failed_download(&norm_for_done, &aliases, cx),
                    }
                },
            )
            .detach();
        }
    }

    fn record_download(
        &mut self,
        requested: &str,
        primary_id: Option<&str>,
        aliases: &HashSet<String>,
        hit: IconHit,
        cx: &mut Context<Self>,
    ) {
        let norm = normalize_url_key(requested);
        if let Some(cached) = self.url_to_path.get(&norm).cloned() {
            self.apply_fetched_path(aliases, &norm, &cached, cx);
            return;
        }
        super::local_image::invalidate(&hit.path, cx);
        // 返回值的 level 不保证标识文件来源。换源只对发起请求的应用生效，
        // 也不能沿用旧 URL 的级别或把返回的图片写到共享 URL 缓存。
        let source = hit.source_url.trim();
        if source != norm {
            if !source.is_empty() {
                if let Some(id) = primary_id.filter(|id| aliases.contains(*id)) {
                    self.apply_fetched_icon(id, &norm, &hit.path, Some(source), cx);
                }
            }
            self.finish_failed_download(&norm, aliases, cx);
            return;
        }
        self.backoff_until.remove(&norm);
        self.remember_url_path(norm.clone(), hit.path.clone(), cx);
        self.apply_fetched_path(aliases, &norm, &hit.path, cx);
    }

    fn finish_failed_download(
        &mut self,
        url: &str,
        aliases: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        self.backoff_until.insert(
            url.to_owned(),
            Instant::now() + Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS),
        );
        for id in aliases {
            self.take_pending_for_url(id, url);
            self.try_deferred_icon(id, cx);
        }
    }

    fn take_pending_for_url(&mut self, id: &str, url: &str) -> Vec<(usize, PendingIcon)> {
        let Some(choices) = self.choices.get_mut(id) else {
            return Vec::new();
        };
        let mut requests = Vec::new();
        for level in CANDIDATE_RANKS {
            for entry in &mut choices.pending[level] {
                if let Some(req) = entry.take_if(|r| r.url == url) {
                    requests.push((level, req));
                }
            }
        }
        requests
    }

    fn apply_fetched_path(
        &mut self,
        aliases: &HashSet<String>,
        norm_url: &str,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        for id in aliases {
            self.apply_fetched_icon(id, norm_url, path, None, cx);
        }
    }

    fn apply_fetched_icon(
        &mut self,
        id: &str,
        url: &str,
        path: &Path,
        returned_source: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let rank = self
            .take_pending_for_url(id, url)
            .into_iter()
            .find_map(|(level, req)| {
                self.check_and_record_gate(req.context.as_ref(), req.gate.as_ref())
                    .ok()
                    .map(|_| level as u8)
            });
        let listed = self.source_url_by_id.get(id).is_some_and(|s| s == url);
        if rank.is_none() && !listed {
            return;
        }
        let mut args = AdmitIconHitArgs::local(id, path.to_path_buf());
        if let Some(source) = returned_source {
            args.level = self.rank_for_pending_source(id, source);
        } else {
            args.level = rank;
            args.remote_url = Some(url.to_owned());
        }
        self.admit_icon_hit(args, cx);
    }

    fn rank_for_pending_source(&mut self, id: &str, source: &str) -> Option<u8> {
        // 只复用同一应用、精确 URL 的核心事件，并重新检查 lane 的活跃世代。
        let choices = self.choices.get(id)?;
        let candidates: Vec<_> = CANDIDATE_RANKS
            .into_iter()
            .filter(|level| *level != 0)
            .flat_map(|level| {
                choices.pending[level]
                    .iter()
                    .flatten()
                    .filter(|req| req.url == source)
                    .filter_map(move |req| {
                        Some((level as u8, req.context.clone()?, req.gate.clone()))
                    })
            })
            .collect();
        candidates.into_iter().find_map(|(level, ctx, gate)| {
            self.check_and_record_gate(Some(&ctx), gate.as_ref())
                .ok()
                .map(|_| level)
        })
    }
}

#[derive(Clone)]
struct GlobalIconStore(gpui::Entity<IconStore>);

impl Global for GlobalIconStore {}

#[derive(Clone)]
struct GlobalAssetImageCache(gpui::Entity<AssetImageCache>);

impl Global for GlobalAssetImageCache {}

#[derive(Debug, Clone)]
struct AssetCacheEntry {
    path: PathBuf,
    expires_at: Option<Instant>,
}

impl AssetCacheEntry {
    fn is_valid_at(&self, now: Instant) -> bool {
        is_local_image_path(&self.path) && self.expires_at.is_none_or(|exp| exp > now)
    }
}

#[derive(Default)]
struct AssetCacheEntries {
    entries: HashMap<String, AssetCacheEntry>,
    lru_order: VecDeque<String>,
}

impl AssetCacheEntries {
    fn release(&mut self, key: &str) {
        if !self.lru_order.iter().any(|entry| entry == key) {
            self.entries.remove(key);
        }
    }

    fn touch(&mut self, key: String, capacity: usize, views: &ViewDependencies) {
        self.lru_order.retain(|k| k != &key);
        self.lru_order.push_back(key);
        if self.lru_order.len() > capacity {
            let oldest = self.lru_order.pop_front().unwrap();
            // 长 README 每帧都会查询全部图片，淘汰仍在使用的路径会触发循环重载。
            if !views.is_tracked(&Resource::Asset(oldest.clone())) {
                self.entries.remove(&oldest);
            }
        }
    }

    fn remove(&mut self, key: &str) {
        self.entries.remove(key);
        self.lru_order.retain(|k| k != key);
    }

    fn lookup_or_evict(&mut self, key: &str, now: Instant) -> Option<PathBuf> {
        let valid_path = self
            .entries
            .get(key)
            .filter(|entry| entry.is_valid_at(now))
            .map(|entry| entry.path.clone());
        if valid_path.is_none() && self.entries.contains_key(key) {
            self.remove(key);
        }
        valid_path
    }
}

/// 头像与详情/讨论插图的远端资产磁盘缓存（`detail().fetch_or_cache_asset` + 内存 LRU）。
/// 动态徽章条目附加与后端一致的 5 分钟短时过期时间戳，过期或临时文件被清理后自动重拉。
pub struct AssetImageCache {
    session: u64,
    views: ViewDependencies,
    entries: std::rc::Rc<std::cell::RefCell<AssetCacheEntries>>,
    in_flight: HashSet<String>,
    failed_backoff: HashMap<String, Instant>,
    retried_decode: std::cell::RefCell<HashSet<String>>,
    max_entries: usize,
}

impl Default for AssetImageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetImageCache {
    pub fn new() -> Self {
        Self::with_capacity(ASSET_CACHE_MAX_ENTRIES)
    }

    pub fn with_capacity(max_entries: usize) -> Self {
        let entries = std::rc::Rc::new(std::cell::RefCell::new(AssetCacheEntries::default()));
        let store = entries.clone();
        let views = ViewDependencies::with_release(move |resource| {
            if let Resource::Asset(key) = resource {
                store.borrow_mut().release(key);
            }
        });
        Self {
            session: 0,
            views,
            entries,
            in_flight: HashSet::new(),
            failed_backoff: HashMap::new(),
            retried_decode: Default::default(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn install_global(cx: &mut App, cache: gpui::Entity<Self>) {
        cx.set_global(GlobalAssetImageCache(cache));
    }

    pub fn try_global(cx: &App) -> Option<gpui::Entity<Self>> {
        cx.try_global::<GlobalAssetImageCache>()
            .map(|g| g.0.clone())
    }

    pub fn len(&self) -> usize {
        self.entries.borrow().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.borrow().entries.is_empty()
    }

    /// 元素移除后自动解除该 URL 的依赖，其他图片落盘不影响本视图。
    pub(crate) fn track(&self, url: &str, window: &mut gpui::Window) {
        self.views
            .track(Resource::Asset(url.trim().to_owned()), window);
    }

    fn notify_url(&self, url: &str, cx: &mut Context<Self>) {
        self.views
            .notify(&[Resource::Asset(url.trim().to_owned())], cx);
    }

    pub(crate) fn publish_cached(&mut self, url: &str, path: PathBuf, cx: &mut Context<Self>) {
        if self.retried_decode.get_mut().contains(url)
            || yezi_core::github::asset_fetch::is_dynamic_asset_url(url)
        {
            super::local_image::invalidate(&path, cx);
        }
        if self.insert_cached(url, path) {
            self.notify_url(url, cx);
        }
    }

    pub(crate) fn decoded(&self, url: &str) {
        self.retried_decode.borrow_mut().remove(url);
    }

    pub(super) fn clear_session(&mut self, cx: &mut Context<Self>) {
        self.session = self.session.wrapping_add(1);
        let old = self.entries.take();
        for key in std::mem::take(&mut self.in_flight) {
            self.notify_url(&key, cx);
        }
        self.failed_backoff.clear();
        self.retried_decode.get_mut().clear();
        for key in old.entries.keys() {
            self.notify_url(key, cx);
        }
    }

    /// 渲染阶段只读判断：该远端资产是否正在后台下载落盘中。
    pub fn is_in_flight(&self, url: &str) -> bool {
        self.in_flight.contains(url.trim())
    }

    /// 渲染阶段只读判断：该远端资产是否近期拉取失败处于退避窗口。
    pub fn is_failed_backoff(&self, url: &str) -> bool {
        self.failed_backoff
            .get(url.trim())
            .is_some_and(|until| *until > Instant::now())
    }

    /// 渲染阶段判断是否需要调度后台落盘（遇到已过期条目时立即剔除陈旧缓存）。
    pub fn should_request_cached(&self, url: &str) -> bool {
        let trimmed = url.trim();
        if !is_remote_http_url(trimmed) {
            return false;
        }
        let now = Instant::now();
        if self
            .entries
            .borrow_mut()
            .lookup_or_evict(trimmed, now)
            .is_some()
        {
            return false;
        }
        if self.in_flight.contains(trimmed) {
            return false;
        }
        if let Some(until) = self.failed_backoff.get(trimmed) {
            if *until > now {
                return false;
            }
        }
        true
    }

    /// 渲染阶段查询已缓存的本地路径（遇到已过期条目时视作未命中并剔除旧项）。
    pub fn peek_cached(&self, url_or_path: &str) -> Option<PathBuf> {
        let trimmed = url_or_path.trim();
        if trimmed.is_empty() {
            return None;
        }
        if !is_remote_http_url(trimmed) {
            let p = PathBuf::from(trimmed);
            return is_local_image_path(&p).then_some(p);
        }
        let now = Instant::now();
        self.entries.borrow_mut().lookup_or_evict(trimmed, now)
    }

    /// 查询缓存并提升 LRU 活跃度。
    pub fn get_cached(&mut self, url: &str) -> Option<PathBuf> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        if !is_remote_http_url(trimmed) {
            let p = PathBuf::from(trimmed);
            return is_local_image_path(&p).then_some(p);
        }
        let now = Instant::now();
        let mut store = self.entries.borrow_mut();
        let path = store.lookup_or_evict(trimmed, now)?;
        store.touch(trimmed.to_owned(), self.max_entries, &self.views);
        Some(path)
    }

    fn insert_entry(&mut self, url: &str, path: PathBuf, expires_at: Option<Instant>) -> bool {
        let key = url.trim().to_string();
        if key.is_empty() || !is_local_image_path(&path) {
            return false;
        }
        let mut store = self.entries.borrow_mut();
        store.touch(key.clone(), self.max_entries, &self.views);
        store
            .entries
            .insert(key, AssetCacheEntry { path, expires_at });
        true
    }

    /// 将本地缓存路径写入 LRU（拒绝 `http(s)://` / `data:` 路径；动态徽章自动附加 5 分钟 TTL）。
    pub fn insert_cached(&mut self, url: &str, path: PathBuf) -> bool {
        let key = url.trim();
        let expires_at = yezi_core::github::asset_fetch::is_dynamic_asset_url(key)
            .then(|| Instant::now() + DYNAMIC_ASSET_CACHE_TTL);
        self.insert_entry(key, path, expires_at)
    }

    #[cfg(test)]
    pub(crate) fn insert_cached_with_expiry(
        &mut self,
        url: &str,
        path: PathBuf,
        expires_at: Option<Instant>,
    ) -> bool {
        self.insert_entry(url, path, expires_at)
    }

    /// 命中直返本地路径，未命中则去重调用 `core.detail().fetch_or_cache_asset` 落盘。
    pub fn ensure_cached(
        &mut self,
        url: &str,
        app_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(hit) = self.get_cached(trimmed) {
            return Some(hit);
        }
        if !is_remote_http_url(trimmed) {
            return None;
        }
        if let Some(until) = self.failed_backoff.get(trimmed) {
            if *until > Instant::now() {
                return None;
            }
            self.failed_backoff.remove(trimmed);
        }
        if self.in_flight.contains(trimmed) {
            return None;
        }
        let global = YeziGlobal::try_global(cx)?;
        let core = global.core.clone();
        let url_owned = trimmed.to_string();
        let app_owned = app_id.map(str::to_string);
        self.in_flight.insert(url_owned.clone());
        let session = self.session;

        spawn_core(
            cx,
            async move {
                core.detail()
                    .fetch_or_cache_asset(&url_owned, app_owned.as_deref())
                    .await
            },
            {
                let url_key = trimmed.to_string();
                move |this, res, cx| {
                    if this.session != session || !this.in_flight.remove(&url_key) {
                        return;
                    }
                    match res {
                        Ok(path) if is_local_image_path(&path) => {
                            this.failed_backoff.remove(&url_key);
                            this.publish_cached(&url_key, path, cx);
                        }
                        _ => {
                            this.notify_url(&url_key, cx);
                            this.failed_backoff.insert(
                                url_key,
                                Instant::now() + Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS),
                            );
                        }
                    }
                }
            },
        )
        .detach();
        None
    }

    /// 本地磁盘文件丢失或解码失败时失效内存条目并仅重拉一次。
    pub fn report_decode_failure(
        &mut self,
        url: &str,
        app_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = url.trim().to_string();
        if key.is_empty() {
            return false;
        }
        self.entries.borrow_mut().remove(&key);
        self.notify_url(&key, cx);
        if !is_remote_http_url(&key) || !self.retried_decode.get_mut().insert(key.clone()) {
            self.failed_backoff.insert(
                key,
                Instant::now() + Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS),
            );
            return false;
        }
        self.failed_backoff.remove(&key);
        self.ensure_cached(&key, app_id, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn icon_entry_and_url_hits_protect_hot_items_from_capacity_eviction(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        let path = PathBuf::from("local/icon.png");
        store.update(cx, |store, cx| {
            let put = |store: &mut IconStore, n, cx: &mut Context<IconStore>| {
                store.remember_entry(
                    format!("sample/tool-{n}"),
                    IconEntry {
                        path: Some(path.clone()),
                        level: 1,
                        is_explicit_badge: false,
                    },
                    cx,
                );
                store.remember_url_path(
                    format!("https://example.invalid/{n}.png"),
                    path.clone(),
                    cx,
                );
            };
            for n in 0..ICON_STORE_MAX_ENTRIES {
                put(store, n, cx);
            }
            assert!(store.resolved_path("sample/tool-0").is_some());
            assert!(store
                .cached_path_for_url("https://example.invalid/0.png")
                .is_some());
            put(store, ICON_STORE_MAX_ENTRIES, cx);
            assert_eq!(store.entry_count(), ICON_STORE_MAX_ENTRIES);
            assert!(store.resolved_path("sample/tool-0").is_some());
            assert!(store.resolved_path("sample/tool-1").is_none());
            assert!(store
                .cached_path_for_url("https://example.invalid/0.png")
                .is_some());
            assert!(store
                .cached_path_for_url("https://example.invalid/1.png")
                .is_none());
        });
    }

    use gpui::{AppContext as _, TestAppContext};
    use std::fs;

    #[test]
    fn compare_icon_priority_ranks_l5_highest_then_l1_to_l4() {
        assert_eq!(compare_icon_priority(5, 1), Ordering::Less);
        assert_eq!(compare_icon_priority(5, 4), Ordering::Less);
        assert_eq!(compare_icon_priority(1, 2), Ordering::Less);
        assert_eq!(compare_icon_priority(2, 3), Ordering::Less);
        assert_eq!(compare_icon_priority(3, 4), Ordering::Less);
        assert_eq!(compare_icon_priority(4, 1), Ordering::Greater);
        assert_eq!(compare_icon_priority(2, 2), Ordering::Equal);
    }

    #[test]
    fn is_local_image_path_rejects_remote_http_and_data_uris() {
        assert!(!is_local_image_path(Path::new("")));
        assert!(!is_local_image_path(Path::new("https://example.com/a.png")));
        assert!(!is_local_image_path(Path::new("http://example.com/a.png")));
        assert!(!is_local_image_path(Path::new("DATA:image/png;base64,AAA")));
        assert!(!is_local_image_path(Path::new("asset://localhost/a.png")));
        assert!(is_local_image_path(Path::new("/tmp/icons/a.png")));
        assert!(is_local_image_path(Path::new("C:\\cache\\icons\\a.png")));
    }

    #[gpui::test]
    fn icon_store_enforces_l1_to_l5_monotonicity_and_force_rotation(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let p_l1 = dir.path().join("l1.png");
        let p_l2 = dir.path().join("l2.png");
        let p_l3 = dir.path().join("l3.png");
        fs::write(&p_l1, b"png").unwrap();
        fs::write(&p_l2, b"png").unwrap();
        fs::write(&p_l3, b"png").unwrap();

        let store = cx.new(|_| IconStore::new());

        // L3 admitted first
        let r1 = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("Acme/Tool", p_l3.clone()).level(3),
                cx,
            )
        });
        assert!(r1.accepted);
        assert_eq!(r1.level, 3);

        // L2 upgrades L3
        let r2 = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("acme/tool", p_l2.clone()).level(2),
                cx,
            )
        });
        assert!(r2.accepted);
        assert_eq!(r2.level, 2);

        // L3 downgraded attempt is rejected as LevelStale
        let r3 = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("acme/tool", p_l3.clone()).level(3),
                cx,
            )
        });
        assert!(!r3.accepted);
        assert_eq!(r3.reject_reason, Some(AdmitRejectReason::LevelStale));
        cx.read(|cx| {
            assert_eq!(store.read(cx).resolved_path("acme/tool"), Some(&p_l2));
        });

        // L1 upgrades L2
        let r4 = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("acme/tool", p_l1.clone()).level(1),
                cx,
            )
        });
        assert!(r4.accepted);
        assert_eq!(r4.level, 1);

        // L5 explicit badge overrides L1 (rank 0) and pins explicit badge
        let r5 = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::explicit_badge("acme/tool").force(true),
                cx,
            )
        });
        assert!(r5.accepted);
        assert_eq!(r5.level, 5);
        cx.read(|cx| {
            let s = store.read(cx);
            assert!(s.is_explicit_badge("acme/tool"));
            assert!(s.resolved_path("acme/tool").is_none());
        });

        // Non-forced L1 cannot overwrite L5 explicit badge
        let r6 = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("acme/tool", p_l1.clone()).level(1),
                cx,
            )
        });
        assert!(!r6.accepted);
        assert_eq!(r6.reject_reason, Some(AdmitRejectReason::LevelStale));

        // Forced manual rotation (force=true / cycle result) CAN leave L5 back to L2!
        let r7 = store.update(cx, |s, cx| {
            s.admit_icon_cycle_result(
                "acme/tool",
                &IconCycleResult {
                    path: Some(p_l2.clone()),
                    remote_url: "https://cdn.simpleicons.org/tool".to_string(),
                    level: 2,
                    source: "simpleicons".to_string(),
                    is_fallback: false,
                    total_levels: 5,
                    is_cataloged: false,
                },
                cx,
            )
        });
        assert!(r7.accepted);
        assert_eq!(r7.level, 2);
        cx.read(|cx| {
            let s = store.read(cx);
            assert!(!s.is_explicit_badge("acme/tool"));
            assert_eq!(s.resolved_path("acme/tool"), Some(&p_l2));
        });
    }

    #[gpui::test]
    fn icon_store_falls_through_decoding_failures_in_rank_order(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            let id = "alice/tool";
            let hit =
                |level| AdmitIconHitArgs::local(id, format!("l{level}.png").into()).level(level);
            for level in [3, 1, 4, 2] {
                s.admit_icon_hit(hit(level), cx);
            }
            // A stale summary has no rank and must not inherit L1.
            s.queue_row_icons(&[(id.into(), "summary.png".into())], cx);
            for level in 1..=4 {
                assert_eq!(s.entry(id).unwrap().level, level);
                assert_eq!(s.resolved_path(id), hit(level).path.as_ref());
                s.report_decode_failure(id, cx);
            }
            assert!(!s.is_explicit_badge(id));
            assert!(s.admit_icon_hit(hit(3), cx).accepted);
            assert_eq!(s.resolved_path(id), hit(3).path.as_ref());
        });
    }

    #[gpui::test]
    fn icon_store_shared_download_preserves_per_app_rank_in_both_alias_orders(
        cx: &mut TestAppContext,
    ) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            for (n, order) in [[1_u8, 3], [3, 1]].into_iter().enumerate() {
                let url = format!("https://example.invalid/shared-{n}.png");
                let ids = |level| format!("owner/rank-{n}-{level}");
                for level in order {
                    s.admit_icon_hit(AdmitIconHitArgs::remote(ids(level), &url).level(level), cx);
                }
                let aliases = s.preload_queue[&url].clone();
                s.record_download(
                    &url,
                    Some(&ids(order[0])),
                    &aliases,
                    IconHit {
                        path: "shared.png".into(),
                        source_url: url.clone(),
                        level: Some(i32::from(order[0])),
                    },
                    cx,
                );
                for level in order {
                    let id = ids(level);
                    assert_eq!(s.entry(&id).unwrap().level, level);
                    assert_eq!(s.resolved_path(&id).unwrap(), Path::new("shared.png"));
                }
                let unknown = ids(0);
                s.ensure_remote_icon(Some(&unknown), &url, cx);
                assert_eq!(s.entry(&unknown).unwrap().level, 0);
            }
        });
    }

    #[gpui::test]
    fn icon_store_changed_source_requires_current_same_app_rank_evidence(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            for evidence in [
                "unknown",
                "l3-first",
                "l3-later",
                "same-app",
                "stale",
                "peer",
                "other-url",
            ] {
                let id = format!("alice/tool-{evidence}");
                let peer = format!("bob/peer-{evidence}");
                let shared = format!("https://example.invalid/default-{evidence}.png");
                let fallback = format!("https://cdn.simpleicons.org/{evidence}");
                for (key, level) in [(&id, 1), (&peer, 3)] {
                    s.admit_icon_hit(AdmitIconHitArgs::remote(key, &shared).level(level), cx);
                }
                if matches!(evidence, "same-app" | "stale" | "peer" | "other-url") {
                    s.set_search_gate(Some("search".into()), Some(20));
                    s.admit_core_icon_ready(
                        &IconReadyPayload {
                            id: if evidence == "peer" {
                                peer.clone()
                            } else {
                                id.clone()
                            },
                            path: PathBuf::new(),
                            url: if evidence == "other-url" {
                                format!("{fallback}-different")
                            } else {
                                fallback.clone()
                            },
                            level: 2,
                            via: "live".into(),
                            context: IconFetchCtx::Search {
                                search_id: "search".into(),
                                gen: 20,
                            },
                        },
                        cx,
                    );
                    if evidence == "stale" {
                        s.set_search_gate(Some("search".into()), Some(21));
                    }
                }
                let l3 = AdmitIconHitArgs::local(&id, "repo.png".into()).level(3);
                if evidence != "unknown" && evidence != "l3-later" {
                    s.admit_icon_hit(l3.clone(), cx);
                }
                let aliases = s.preload_queue[&shared].clone();
                s.record_download(
                    &shared,
                    Some(&id),
                    &aliases,
                    IconHit {
                        path: "brand.png".into(),
                        source_url: fallback.clone(),
                        level: Some(1),
                    },
                    cx,
                );
                if evidence == "l3-later" {
                    assert!(s.admit_icon_hit(l3, cx).accepted);
                }
                let (rank, path) = match evidence {
                    "unknown" => (0, "brand.png"),
                    "same-app" => (2, "brand.png"),
                    _ => (3, "repo.png"),
                };
                assert_eq!(s.entry(&id).unwrap().level, rank, "{evidence}");
                assert_eq!(s.resolved_path(&id).unwrap(), Path::new(path), "{evidence}");
                assert!(s.resolved_path(&peer).is_none(), "{evidence}");
                assert!(s.cached_path_for_url(&shared).is_none());
                assert!(s.cached_path_for_url(&fallback).is_none());
            }
        });
    }

    #[gpui::test]
    fn icon_store_url_waiters_survive_other_lane_advancing_in_either_order(
        cx: &mut TestAppContext,
    ) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            for reverse in [false, true] {
                let id = format!("alice/tool-{reverse}");
                let url = format!("https://example.invalid/{reverse}.png");
                s.set_search_gate(Some("search".into()), Some(11));
                s.set_trend_gate(Some("weekly".into()), Some(21));
                let mut contexts = [
                    IconFetchCtx::Search {
                        search_id: "search".into(),
                        gen: 11,
                    },
                    IconFetchCtx::Trend {
                        board: "weekly".into(),
                        gen: 21,
                    },
                ];
                if reverse {
                    contexts.reverse();
                }
                for context in contexts {
                    assert!(
                        s.admit_core_icon_ready(
                            &IconReadyPayload {
                                path: PathBuf::new(),
                                id: id.clone(),
                                url: url.clone(),
                                level: 3,
                                via: "live".into(),
                                context,
                            },
                            cx
                        )
                        .queued
                    );
                }
                if reverse {
                    s.set_search_gate(Some("next-search".into()), Some(12));
                } else {
                    s.set_trend_gate(Some("weekly".into()), Some(22));
                }
                let aliases = s.preload_queue.remove(&url).unwrap();
                s.apply_fetched_path(&aliases, &url, Path::new("both-lanes.png"), cx);
                assert_eq!(s.entry(&id).unwrap().level, 3);
                assert_eq!(s.resolved_path(&id).unwrap(), Path::new("both-lanes.png"));
            }
        });
    }

    #[gpui::test]
    fn icon_store_newer_same_rank_local_retires_only_older_requests(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            let id = "alice/tool";
            let a = "https://example.invalid/old.png";
            let c = "https://example.invalid/new.png";
            assert!(
                s.admit_icon_hit(AdmitIconHitArgs::remote(id, a).level(1), cx)
                    .queued
            );
            let aliases = s.preload_queue.remove(a).unwrap();
            assert!(
                s.admit_icon_hit(AdmitIconHitArgs::local(id, "fresh.png".into()).level(1), cx)
                    .accepted
            );
            s.record_download(
                a,
                Some(id),
                &aliases,
                IconHit {
                    path: "old.png".into(),
                    level: Some(1),
                    source_url: a.into(),
                },
                cx,
            );
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("fresh.png"));

            assert!(
                s.admit_icon_hit(AdmitIconHitArgs::remote(id, c).level(1), cx)
                    .queued
            );
            let aliases = s.preload_queue.remove(c).unwrap();
            s.record_download(
                c,
                Some(id),
                &aliases,
                IconHit {
                    path: "new.png".into(),
                    level: Some(1),
                    source_url: c.into(),
                },
                cx,
            );
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("new.png"));
        });
    }

    #[gpui::test]
    fn icon_store_weaker_url_waits_for_decode_failure_and_stale_waiters_do_not_fetch(
        cx: &mut TestAppContext,
    ) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            for stale in [false, true] {
                let id = format!("alice/tool-{stale}");
                let primary = "broken.png";
                let weak_url = format!("https://example.invalid/l2-{stale}.png");
                let weaker_url = format!("https://example.invalid/l3-{stale}.png");
                s.set_search_gate(Some("search".into()), Some(11));
                s.admit_icon_hit(AdmitIconHitArgs::local(&id, primary.into()).level(1), cx);
                let weak = AdmitIconHitArgs::remote(&id, &weak_url).level(2).context(
                    IconFetchCtx::Search {
                        search_id: "search".into(),
                        gen: 11,
                    },
                );
                let weaker = AdmitIconHitArgs::remote(&id, &weaker_url).level(3);
                assert!(!s.admit_icon_hit(weak, cx).queued);
                assert!(!s.admit_icon_hit(weaker, cx).queued);
                assert_eq!(s.resolved_path(&id).unwrap(), Path::new(primary));
                assert_eq!(s.pending_count(), 0);
                if stale {
                    s.set_search_gate(Some("search".into()), Some(12));
                }
                assert!(s.report_decode_failure(&id, cx));
                assert!(s.resolved_path(&id).is_none());
                if !stale {
                    let aliases = s.preload_queue.remove(&weak_url).unwrap();
                    s.finish_failed_download(&weak_url, &aliases, cx);
                } else {
                    assert!(!s.preload_queue.contains_key(&weak_url));
                }
                let aliases = s.preload_queue.remove(&weaker_url).unwrap();
                s.apply_fetched_path(&aliases, &weaker_url, Path::new("repo.png"), cx);
                assert_eq!(s.resolved_path(&id).unwrap(), Path::new("repo.png"));
                assert_eq!(s.entry(&id).unwrap().level, 3);
                assert_eq!(s.pending_count(), 0);
            }
        });
    }

    #[gpui::test]
    fn icon_store_url_only_core_hit_retries_once_and_respects_generation(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            let id = "alice/tool";
            let url = "https://example.invalid/write-failed.png";
            let payload = |gen| IconReadyPayload {
                id: id.to_owned(),
                path: PathBuf::new(),
                url: url.to_owned(),
                level: 3,
                via: "m2".to_owned(),
                context: IconFetchCtx::Search {
                    search_id: "search".to_owned(),
                    gen,
                },
            };
            s.set_search_gate(Some("search".to_owned()), Some(11));
            assert_eq!(
                s.admit_core_icon_ready(&payload(10), cx).reject_reason,
                Some(AdmitRejectReason::StaleSearchGen)
            );
            assert_eq!(s.pending_count(), 0);
            assert!(s.admit_core_icon_ready(&payload(11), cx).queued);
            assert!(!s.admit_core_icon_ready(&payload(11), cx).queued);
            let aliases = s.preload_queue.remove(url).unwrap();
            s.set_search_gate(Some("search".to_owned()), Some(12));
            s.apply_fetched_path(&aliases, url, Path::new("old.png"), cx);
            assert!(s.resolved_path(id).is_none());
            assert!(s.admit_core_icon_ready(&payload(12), cx).queued);
            let aliases = s.preload_queue.remove(url).unwrap();
            s.apply_fetched_path(&aliases, url, Path::new("new.png"), cx);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("new.png"));
            assert_eq!(s.entry(id).unwrap().level, 3);
            assert!(!s.admit_core_icon_ready(&payload(12), cx).queued);
        });
    }

    #[gpui::test]
    fn icon_store_restore_cannot_reverse_priority_or_manual_choice(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            let id = "alice/tool";
            let cycle = |level, is_cataloged| IconCycleResult {
                path: (level != 5).then(|| format!("l{level}.png").into()),
                remote_url: String::new(),
                level,
                source: String::new(),
                is_fallback: level > 1,
                total_levels: 5,
                is_cataloged,
            };
            assert!(!s.admit_restored_icon(id, &cycle(5, true), cx).accepted);
            assert!(!s.is_explicit_badge(id));
            assert!(s.admit_restored_icon(id, &cycle(2, false), cx).accepted);
            assert!(!s.admit_restored_icon(id, &cycle(5, false), cx).accepted);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("l2.png"));
            assert!(!s.is_explicit_badge(id));
            assert!(!s.admit_restored_icon(id, &cycle(3, false), cx).accepted);
            assert!(s.admit_restored_icon(id, &cycle(1, false), cx).accepted);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("l1.png"));
            assert!(s.admit_icon_cycle_result(id, &cycle(4, false), cx).accepted);
            assert!(!s.admit_restored_icon(id, &cycle(5, false), cx).accepted);
            assert!(!s.admit_restored_icon(id, &cycle(2, false), cx).accepted);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("l4.png"));
            assert!(s.admit_icon_cycle_result(id, &cycle(5, false), cx).accepted);
            assert!(!s.admit_restored_icon(id, &cycle(2, false), cx).accepted);
            assert!(s.is_explicit_badge(id));
            assert!(s.admit_restored_icon(id, &cycle(1, true), cx).accepted);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("l1.png"));
            assert!(!s.is_explicit_badge(id));

            let second = "alice/second";
            assert!(
                s.admit_icon_cycle_result(second, &cycle(4, false), cx)
                    .accepted
            );
            assert!(!s.admit_restored_icon(second, &cycle(2, false), cx).accepted);
            assert!(s.admit_restored_icon(second, &cycle(1, true), cx).accepted);
            assert_eq!(s.resolved_path(second).unwrap(), Path::new("l1.png"));
        });
    }

    #[gpui::test]
    fn icon_store_pending_l1_does_not_relabel_or_block_local_alternatives(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            let id = "alice/tool";
            let remote = "https://example.invalid/catalog.png";
            s.admit_icon_hit(AdmitIconHitArgs::local(id, "repo.png".into()).level(3), cx);
            assert!(
                s.admit_icon_hit(AdmitIconHitArgs::remote(id, remote).level(1), cx)
                    .queued
            );
            let aliases = s.preload_queue[remote].clone();
            assert_eq!(s.entry(id).unwrap().level, 3);
            assert!(
                s.admit_icon_hit(AdmitIconHitArgs::local(id, "brand.png".into()).level(2), cx)
                    .accepted
            );
            s.apply_fetched_path(&aliases, remote, Path::new("official.png"), cx);
            assert_eq!(s.entry(id).unwrap().level, 1);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("official.png"));
            s.report_decode_failure(id, cx);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("brand.png"));
        });
    }

    #[gpui::test]
    fn icon_store_enforces_four_lane_generation_gating(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let img_path = dir.path().join("icon.png");
        fs::write(&img_path, b"png").unwrap();

        let store = cx.new(|_| IconStore::new());

        // 1. Search lane: search_id & gen gating
        store.update(cx, |s, _| {
            s.set_search_gate(Some("search-2".to_string()), Some(2));
        });
        let stale_search = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("a/b", img_path.clone()).context(IconFetchCtx::Search {
                    search_id: "search-1".to_string(),
                    gen: 1,
                }),
                cx,
            )
        });
        assert!(!stale_search.accepted);
        assert_eq!(
            stale_search.reject_reason,
            Some(AdmitRejectReason::StaleSearchId)
        );

        let fresh_search = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("a/b", img_path.clone()).context(IconFetchCtx::Search {
                    search_id: "search-2".to_string(),
                    gen: 2,
                }),
                cx,
            )
        });
        assert!(fresh_search.accepted);

        // 2. Trend lane: board & gen + watermark after board switch / advance
        store.update(cx, |s, _| {
            s.set_trend_gate(Some("daily".to_string()), Some(5));
        });
        let wrong_board = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("c/d", img_path.clone()).context(IconFetchCtx::Trend {
                    board: "weekly".to_string(),
                    gen: 5,
                }),
                cx,
            )
        });
        assert!(!wrong_board.accepted);
        assert_eq!(
            wrong_board.reject_reason,
            Some(AdmitRejectReason::StaleBoard)
        );

        let ok_trend = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("c/d", img_path.clone()).context(IconFetchCtx::Trend {
                    board: "daily".to_string(),
                    gen: 5,
                }),
                cx,
            )
        });
        assert!(ok_trend.accepted);

        store.update(cx, |s, _| {
            s.advance_trend_gate();
            s.set_trend_gate(Some("daily".to_string()), None);
        });
        let stale_trend_gen = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("c/d2", img_path.clone()).context(IconFetchCtx::Trend {
                    board: "daily".to_string(),
                    gen: 5,
                }),
                cx,
            )
        });
        assert!(!stale_trend_gen.accepted);
        assert_eq!(
            stale_trend_gen.reject_reason,
            Some(AdmitRejectReason::StaleTrendGen)
        );

        // 3. Starred lane
        store.update(cx, |s, _| {
            s.set_starred_gate(Some(3));
        });
        let stale_starred = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("e/f", img_path.clone())
                    .context(IconFetchCtx::Starred { gen: 2 }),
                cx,
            )
        });
        assert!(!stale_starred.accepted);
        assert_eq!(
            stale_starred.reject_reason,
            Some(AdmitRejectReason::StaleStarredGen)
        );

        let ok_starred = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("e/f", img_path.clone())
                    .context(IconFetchCtx::Starred { gen: 3 }),
                cx,
            )
        });
        assert!(ok_starred.accepted);

        // 4. Launchpad lane
        store.update(cx, |s, _| {
            s.set_launchpad_gate(Some(4));
        });
        let stale_lp = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("g/h", img_path.clone())
                    .context(IconFetchCtx::Launchpad { gen: 3 }),
                cx,
            )
        });
        assert!(!stale_lp.accepted);
        assert_eq!(
            stale_lp.reject_reason,
            Some(AdmitRejectReason::StaleLaunchpadGen)
        );

        let ok_lp = store.update(cx, |s, cx| {
            s.admit_icon_hit(
                AdmitIconHitArgs::local("g/h", img_path.clone())
                    .context(IconFetchCtx::Launchpad { gen: 4 }),
                cx,
            )
        });
        assert!(ok_lp.accepted);
    }

    #[gpui::test]
    fn late_preload_cannot_overwrite_rotation_or_downgrade_current_path(cx: &mut TestAppContext) {
        let store = cx.new(|_| IconStore::new());
        let old = "https://example.invalid/old.png";
        let new = "https://example.invalid/new.png";
        let id = "acme/tool";
        let peer = "acme/peer";
        store.update(cx, |s, cx| {
            for key in [id, peer] {
                assert!(s.ensure_remote_icon(Some(key), old, cx));
            }
            let aliases = s.preload_queue[old].clone();
            let mut rotation = AdmitIconHitArgs::local(id, "new.png".into())
                .level(1)
                .force(true);
            rotation.remote_url = Some(new.to_owned());
            assert!(s.admit_icon_hit(rotation, cx).accepted);
            s.apply_fetched_path(&aliases, old, Path::new("old.png"), cx);
            assert_eq!(s.resolved_path(peer).unwrap(), Path::new("old.png"));
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("new.png"));
            s.apply_fetched_path(&aliases, new, Path::new("lower.png"), cx);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("new.png"));
            assert_eq!(s.entry(id).unwrap().level, 1);
            assert!(!s.ensure_remote_icon(Some(id), old, cx));
            assert!(
                s.admit_icon_hit(
                    AdmitIconHitArgs::local(id, "local.png".into()).force(true),
                    cx
                )
                .accepted
            );
            s.apply_fetched_path(&aliases, new, Path::new("new.png"), cx);
            assert_eq!(s.resolved_path(id).unwrap(), Path::new("local.png"));
        });
    }

    #[gpui::test]
    fn icon_store_retries_decode_failure_once_and_bounds_entries(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let img_path = dir.path().join("evicted.png");
        fs::write(&img_path, b"png").unwrap();

        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, cx| {
            let mut args = AdmitIconHitArgs::local("acme/evicted", img_path.clone()).level(2);
            args.remote_url = Some("https://cdn.example.com/evicted.png".to_string());
            s.admit_icon_hit(args, cx);
        });

        // Simulate eviction/decode failure: first report clears path and queues single retry.
        let first_retry = store.update(cx, |s, cx| s.report_decode_failure("acme/evicted", cx));
        assert!(first_retry);
        cx.read(|cx| {
            assert!(store.read(cx).resolved_path("acme/evicted").is_none());
        });

        // Second decode failure for the same id must NOT trigger another retry loop.
        let second_retry = store.update(cx, |s, cx| s.report_decode_failure("acme/evicted", cx));
        assert!(!second_retry);

        // Bounded FIFO cap check.
        store.update(cx, |s, cx| {
            for i in 0..(ICON_STORE_MAX_ENTRIES + 25) {
                s.admit_icon_hit(
                    AdmitIconHitArgs::local(format!("org/app-{i}"), img_path.clone()).level(2),
                    cx,
                );
            }
        });
        cx.read(|cx| {
            assert_eq!(store.read(cx).entry_count(), ICON_STORE_MAX_ENTRIES);
        });
    }

    #[test]
    fn asset_image_cache_enforces_lru_and_rejects_non_local_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = AssetImageCache::with_capacity(2);
        assert!(!cache.insert_cached(
            "https://avatars.githubusercontent.com/u/1",
            PathBuf::from("https://avatars.githubusercontent.com/u/1"),
        ));
        assert!(!cache.insert_cached(
            "https://avatars.githubusercontent.com/u/1",
            PathBuf::from("data:image/png;base64,AAA"),
        ));
        assert!(cache.is_empty());

        let p1 = dir.path().join("1.png");
        let p2 = dir.path().join("2.png");
        let p3 = dir.path().join("3.png");
        fs::write(&p1, b"png").unwrap();
        fs::write(&p2, b"png").unwrap();
        fs::write(&p3, b"png").unwrap();

        assert!(cache.insert_cached("https://a.test/1.png", p1.clone()));
        assert!(cache.insert_cached("https://a.test/2.png", p2.clone()));
        // Touch key 1 so key 2 becomes LRU oldest.
        assert_eq!(cache.get_cached("https://a.test/1.png"), Some(p1.clone()));
        assert!(cache.insert_cached("https://a.test/3.png", p3.clone()));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.peek_cached("https://a.test/1.png"), Some(p1));
        assert_eq!(cache.peek_cached("https://a.test/2.png"), None);
        assert_eq!(cache.peek_cached("https://a.test/3.png"), Some(p3));
    }

    #[test]
    fn asset_image_cache_expires_dynamic_urls_and_evicts_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = AssetImageCache::new();

        let badge_path = dir.path().join("badge.svg");
        let avatar_path = dir.path().join("avatar.png");
        fs::write(&badge_path, b"<svg/>").unwrap();
        fs::write(&avatar_path, b"png").unwrap();

        let badge_url = "https://img.shields.io/badge/YeZi-demo-111111";
        let avatar_url = "https://avatars.githubusercontent.com/u/42";
        assert!(cache.insert_cached(badge_url, badge_path.clone()));
        assert!(cache.insert_cached(avatar_url, avatar_path.clone()));

        assert!(cache.entries.borrow().entries[badge_url]
            .expires_at
            .is_some());
        assert!(cache.entries.borrow().entries[avatar_url]
            .expires_at
            .is_none());
        assert_eq!(cache.peek_cached(badge_url), Some(badge_path.clone()));
        assert!(!cache.should_request_cached(badge_url));

        // 动态徽章过期后：`peek_cached` / `should_request_cached` 均立即清理旧项并允许重新调度拉取
        let expired_url = "https://github.com/o/r/actions/workflows/ci.yml/badge.svg";
        let expired_path = dir.path().join("ci.svg");
        fs::write(&expired_path, b"<svg/>").unwrap();
        assert!(cache.insert_cached_with_expiry(
            expired_url,
            expired_path.clone(),
            Some(Instant::now() - Duration::from_secs(1)),
        ));
        assert!(cache.peek_cached(expired_url).is_none());
        assert!(!cache.entries.borrow().entries.contains_key(expired_url));

        assert!(cache.insert_cached_with_expiry(
            expired_url,
            expired_path,
            Some(Instant::now() - Duration::from_secs(1)),
        ));
        assert!(cache.should_request_cached(expired_url));
        assert!(!cache.entries.borrow().entries.contains_key(expired_url));
        assert!(cache.get_cached(expired_url).is_none());

        // 渲染只读取内存，文件删除由后台解码反馈。
        fs::remove_file(&badge_path).unwrap();
        assert_eq!(cache.peek_cached(badge_url), Some(badge_path));

        // 非动态 URL 仍保持长驻 LRU
        assert_eq!(cache.peek_cached(avatar_url), Some(avatar_path));
        assert!(!cache.should_request_cached(avatar_url));
    }

    #[gpui::test]
    fn icon_store_admit_core_icon_ready_and_dedupes_assembled_rows(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let disk_path = dir.path().join("ready.png");
        fs::write(&disk_path, b"png").unwrap();

        let store = cx.new(|_| IconStore::new());
        store.update(cx, |s, _| {
            s.set_search_gate(Some("s-42".to_string()), Some(7));
        });

        let stale = store.update(cx, |s, cx| {
            s.admit_core_icon_ready(
                &IconReadyPayload {
                    id: "Owner/Repo".to_string(),
                    path: disk_path.clone(),
                    url: "https://cdn.simpleicons.org/repo".to_string(),
                    level: 2,
                    via: "live".to_string(),
                    context: IconFetchCtx::Search {
                        search_id: "s-41".to_string(),
                        gen: 7,
                    },
                },
                cx,
            )
        });
        assert!(!stale.accepted);
        assert_eq!(stale.reject_reason, Some(AdmitRejectReason::StaleSearchId));

        let fresh = store.update(cx, |s, cx| {
            s.admit_core_icon_ready(
                &IconReadyPayload {
                    id: "Owner/Repo".to_string(),
                    path: disk_path.clone(),
                    url: "https://cdn.simpleicons.org/repo".to_string(),
                    level: 2,
                    via: "live".to_string(),
                    context: IconFetchCtx::Search {
                        search_id: "s-42".to_string(),
                        gen: 7,
                    },
                },
                cx,
            )
        });
        assert!(fresh.accepted);
        assert_eq!(fresh.target_id, "owner/repo");
        assert_eq!(fresh.path, Some(disk_path.clone()));

        // Duplicate URLs coalesce in queue and respect ASSEMBLED_ROW_ICON_QUEUE_CAP = 30.
        store.update(cx, |s, cx| {
            let mut rows = Vec::new();
            let mut owned = Vec::new();
            for i in 0..40 {
                let id = format!("org/app-{i}");
                let url = if i < 5 {
                    "https://cdn.example.com/shared.png".to_string()
                } else {
                    format!("https://cdn.example.com/u-{i}.png")
                };
                owned.push((id, url));
            }
            for (id, url) in &owned {
                rows.push((id.as_str(), url.as_str()));
            }
            s.queue_assembled_row_icons(&rows, cx);
            assert!(s.pending_count() <= ASSEMBLED_ROW_ICON_QUEUE_CAP);
        });
    }
}

#[cfg(test)]
#[gpui::test]
fn issue24_bounded_icon_queue_drains_sixty_retiring_old_session_permits(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext as _;
    use yezi_core::runtime::BootstrapOptions;
    cx.executor().allow_parking();
    let rt = crate::app_runtime::build_tokio_runtime().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(rt.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = crate::app_runtime::bootstrap_core(&rt, opts).unwrap();
    crate::test_support::use_offline_catalog_fixture(&core);
    let icons = cx.update(|cx| {
        YeziGlobal::init(cx, core, rt);
        crate::frame_trace::enable_for_test();
        cx.new(|_| IconStore::new())
    });
    icons.update(cx, |s, cx| {
        for i in 0..60 {
            assert!(s.enqueue_remote_fetch(
                "",
                &format!("data:image/png;base64,offline-fixture-{i}"),
                cx
            ));
        }
        assert!(s.enqueue_remote_fetch(
            "fixture/alias",
            "data:image/png;base64,offline-fixture-0",
            cx
        ));
        s.drain_preload_queue(cx);
        assert_eq!(s.preload_in_flight, 12);
        assert_eq!(s.preload_queue.len(), 48);
    });
    crate::test_support::wait_until(cx, |cx| {
        let s = icons.read(cx);
        assert!(s.preload_in_flight <= 12);
        s.preload_in_flight == 0 && s.preload_queue.is_empty()
    });
    assert_eq!(crate::frame_trace::value("24.icon.dispatched"), 60);

    // Clear the owning session before the foreground executor can consume
    // any result. Capacity still reflects old work but issuing a new identical
    // URL is legal and the old callback cannot consume the younger request.
    icons.update(cx, |s, cx| {
        for i in 0..12 {
            assert!(s.enqueue_remote_fetch(
                "",
                &format!("data:image/png;base64,session-fixture-{i}"),
                cx
            ));
        }
        s.drain_preload_queue(cx);
        assert_eq!(s.preload_in_flight, 12);
        s.clear_session(cx);
        assert!(s.enqueue_remote_fetch(
            "fixture/new",
            "data:image/png;base64,session-fixture-0",
            cx
        ));
        s.drain_preload_queue(cx);
        assert_eq!(s.preload_queue.len(), 1);
        assert!(s.pending_urls.is_empty());
        assert_eq!(s.preload_in_flight, 12);
    });
    crate::test_support::wait_until(cx, |cx| {
        let s = icons.read(cx);
        assert!(s.preload_in_flight <= 12);
        s.preload_queue.is_empty() && s.pending_urls.is_empty() && s.preload_in_flight == 0
    });
    assert_eq!(crate::frame_trace::value("24.icon.dispatched"), 73);
    eprintln!("YEZI24_QUEUE fixture=60 peak=12 refill=60 prior_session_permits_honored=true");
}

#[cfg(test)]
mod issue24_shared_asset_test {
    use super::*;
    use gpui::{
        div, AppContext as _, Context, Entity, Render, TestAppContext, VisualTestContext, Window,
    };
    use std::cell::Cell;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::rc::Rc;
    use std::sync::mpsc;
    use yezi_core::runtime::BootstrapOptions;

    struct Reader {
        cache: Entity<AssetImageCache>,
        url: String,
        delivered: Rc<Cell<bool>>,
    }

    impl Render for Reader {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> impl gpui::IntoElement {
            let cache = self.cache.read(cx);
            cache.track(&self.url, window);
            if cache.peek_cached(&self.url).is_some() {
                self.delivered.set(true);
            }
            div()
        }
    }

    struct Readers {
        first: Option<Entity<Reader>>,
        second: Entity<Reader>,
    }

    impl Render for Readers {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
            use gpui::ParentElement as _;
            div()
                .children(self.first.clone())
                .child(self.second.clone())
        }
    }

    fn draw(window: &mut VisualTestContext) {
        window.run_until_parked();
        window.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    #[gpui::test]
    fn issue24_two_view_readers_share_one_asset_when_the_first_leaves(cx: &mut TestAppContext) {
        const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="red"/></svg>"#;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/issue24.svg", listener.local_addr().unwrap());
        let (request, started) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(3));
                    }
                    Err(e) => panic!("fixture did not receive the shared request: {e}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request_line = String::new();
            let mut input = BufReader::new(&mut stream);
            input.read_line(&mut request_line).unwrap();
            assert!(request_line.starts_with("GET /issue24.svg "));
            loop {
                let mut line = String::new();
                if input.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            request.send(()).unwrap();
            held.recv_timeout(Duration::from_secs(5)).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", SVG.len()).unwrap();
            stream.write_all(SVG).unwrap();
            assert!(
                matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
            );
        });
        cx.executor().allow_parking();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(temp.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        let first_hit = Rc::new(Cell::new(false));
        let second_hit = Rc::new(Cell::new(false));
        let (cache, a, b) = cx.update(|cx| {
            YeziGlobal::init(cx, core, tokio);
            let cache = cx.new(|_| AssetImageCache::new());
            let make = |hit: Rc<Cell<bool>>, cx: &mut gpui::App| {
                cx.new(|_| Reader {
                    cache: cache.clone(),
                    url: url.clone(),
                    delivered: hit,
                })
            };
            let a = make(first_hit.clone(), cx);
            let b = make(second_hit.clone(), cx);
            (cache, a, b)
        });
        let window = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |_, _| Readers {
            first: Some(a.clone()),
            second: b.clone(),
        });
        let pair = window.root(cx).unwrap();
        let mut window = VisualTestContext::from_window(window.into(), cx);
        draw(&mut window);
        let tracked = Resource::Asset(url.clone());
        assert!(cache.read_with(&window, |c, _| c.views.is_tracked(&tracked)));
        cache.update(&mut window, |c, cx| {
            assert!(c.ensure_cached(&url, None, cx).is_none());
            assert!(c.ensure_cached(&url, None, cx).is_none());
            assert_eq!(c.in_flight.len(), 1);
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        pair.update(&mut window, |pair, cx| {
            pair.first = None;
            cx.notify();
        });
        draw(&mut window);
        assert!(cache.read_with(&window, |c, _| c.views.is_tracked(&tracked)));
        crate::frame_trace::enable_for_test();
        release.send(()).unwrap();
        server.join().unwrap();
        crate::test_support::wait_until(cx, |cx| cache.read(cx).peek_cached(&url).is_some());
        assert_eq!(crate::frame_trace::value("notify.consumer"), 1);
        draw(&mut window);
        assert!(
            !first_hit.get(),
            "removed reader must not apply shared result"
        );
        assert!(second_hit.get(), "remaining reader must apply it");
        let path = cache.read_with(&window, |c, _| c.peek_cached(&url).unwrap());
        assert_eq!(std::fs::read(path).unwrap(), SVG);
    }
}
