//! 双维设备平台筛选（6 平台集合、三态加载状态、`resolved_other_ids`、视图分布覆盖槽与 `ui_prefs` 持久化）。

use crate::i18n::{t, Locale};
use crate::stores::navigation::ViewType;
use std::collections::{BTreeSet, HashSet};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

/// 平台筛选持久化键：与 `yezi-core` 权威常量 [`yezi_core::db::UI_PREF_PLATFORM_FILTER`] 同源。
pub const UI_PREF_PLATFORM_FILTER_KEY: &str = yezi_core::db::UI_PREF_PLATFORM_FILTER;

/// 旧版 GPUI 平台筛选键：仅在权威键缺失时只读迁移，不再写入。
pub const LEGACY_UI_PREF_PLATFORM_FILTER_KEY: &str = "ui.platform_filter.selected";

/// 选择平台筛选持久化原始值：权威键优先，缺失时回退旧键；返回 `(raw, needs_migration)`。
pub fn pick_platform_filter_pref(
    authoritative: Option<String>,
    legacy: Option<String>,
) -> (Option<String>, bool) {
    match authoritative {
        Some(raw) => (Some(raw), false),
        None => {
            let migrated = legacy.is_some();
            (legacy, migrated)
        }
    }
}

/// 平台加载落定超时（毫秒）：超时后仍未获平台信息则降级为已确认 Other，避免无限 shimmer。
pub const LOADING_SETTLE_MS: u64 = 15_000;
/// `get_platforms_lite` 分批并发大小。
pub const LITE_BATCH_SIZE: usize = 5;
/// 单次 `lazy_backfill_platforms` 目标上限。
pub const LITE_TARGET_CAP: usize = 20;

/// 6 个设备平台标识（按侧栏 3+3 宫格渲染顺序定义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlatformId {
    Windows,
    Macos,
    Linux,
    Ios,
    Android,
    Other,
}

/// 侧栏渲染与序列化的固定顺序。
pub const PLATFORM_IDS: [PlatformId; 6] = [
    PlatformId::Windows,
    PlatformId::Macos,
    PlatformId::Linux,
    PlatformId::Ios,
    PlatformId::Android,
    PlatformId::Other,
];

impl PlatformId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Macos => "macos",
            Self::Linux => "linux",
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Other => "other",
        }
    }

    pub const fn default_label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Macos => "macOS",
            Self::Linux => "Linux",
            Self::Ios => "iOS",
            Self::Android => "Android",
            Self::Other => "Other",
        }
    }

    /// 按界面语言返回平台展示名（`Other` 走 i18n，其余为品牌名）。
    pub fn label(self, locale: Locale) -> String {
        match self {
            Self::Other => t(locale, "nav.platforms_other").to_string(),
            _ => self.default_label().to_string(),
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "windows" => Some(Self::Windows),
            "macos" => Some(Self::Macos),
            "linux" => Some(Self::Linux),
            "ios" => Some(Self::Ios),
            "android" => Some(Self::Android),
            "other" => Some(Self::Other),
            _ => None,
        }
    }

    /// 返回包含全部 6 个平台的默认全选集合。
    pub fn all_set() -> BTreeSet<Self> {
        PLATFORM_IDS.into_iter().collect()
    }
}

/// 按界面语言格式化平台展示名列表（未知平台原样保留）。
pub fn format_platform_labels_localized(platforms: &[String], locale: Locale) -> String {
    platforms
        .iter()
        .map(|raw| {
            PlatformId::parse(raw)
                .map(|pid| pid.label(locale))
                .unwrap_or_else(|| raw.clone())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// 格式化平台品牌名列表（`Other` 为英文；界面展示应使用 [`format_platform_labels_localized`]）。
pub fn format_platform_labels(platforms: &[String]) -> String {
    platforms
        .iter()
        .map(|raw| {
            PlatformId::parse(raw)
                .map(PlatformId::default_label)
                .unwrap_or(raw.as_str())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// 各平台应用分布计数（侧栏 6 枚平台芯片第二行数字）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlatformCounts {
    pub windows: usize,
    pub macos: usize,
    pub linux: usize,
    pub ios: usize,
    pub android: usize,
    pub other: usize,
}

impl PlatformCounts {
    pub const fn get(&self, id: PlatformId) -> usize {
        match id {
            PlatformId::Windows => self.windows,
            PlatformId::Macos => self.macos,
            PlatformId::Linux => self.linux,
            PlatformId::Ios => self.ios,
            PlatformId::Android => self.android,
            PlatformId::Other => self.other,
        }
    }

    pub fn inc(&mut self, id: PlatformId) {
        match id {
            PlatformId::Windows => self.windows += 1,
            PlatformId::Macos => self.macos += 1,
            PlatformId::Linux => self.linux += 1,
            PlatformId::Ios => self.ios += 1,
            PlatformId::Android => self.android += 1,
            PlatformId::Other => self.other += 1,
        }
    }

    pub fn set(&mut self, id: PlatformId, count: usize) {
        match id {
            PlatformId::Windows => self.windows = count,
            PlatformId::Macos => self.macos = count,
            PlatformId::Linux => self.linux = count,
            PlatformId::Ios => self.ios = count,
            PlatformId::Android => self.android = count,
            PlatformId::Other => self.other = count,
        }
    }
}

/// 行平台解析的三态状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformLoadState {
    /// 已有明确平台列表（不归 `Other` 也不处于加载中）。
    Known,
    /// `platforms` 为空且尚未确认归入 `Other`（加载中：非空选集下恒放行，不计入 `other` 桶）。
    Loading,
    /// `platforms` 为空且已确认无可安装资产（归入 `Other`）。
    ConfirmedOther,
}

/// 归一化加载键（委托 `canonical_lookup_id`）。
pub fn normalize_loading_key(id: Option<&str>) -> String {
    id.map(canonical_lookup_id).unwrap_or_default()
}

/// 计算行的三态平台加载状态。
pub fn platform_load_state(
    app_id: Option<&str>,
    platforms: &[String],
    resolved_other_ids: &HashSet<String>,
) -> PlatformLoadState {
    if !platforms.is_empty() {
        return PlatformLoadState::Known;
    }
    let key = normalize_loading_key(app_id);
    if key.is_empty() || !resolved_other_ids.contains(&key) {
        PlatformLoadState::Loading
    } else {
        PlatformLoadState::ConfirmedOther
    }
}

/// 判定行是否处于「平台为空且尚未确认归属」的加载中状态。
pub fn is_platform_loading(
    app_id: Option<&str>,
    platforms: &[String],
    resolved_other_ids: &HashSet<String>,
) -> bool {
    platform_load_state(app_id, platforms, resolved_other_ids) == PlatformLoadState::Loading
}

/// 判定 `AppSummary` 是否处于平台加载中状态。
pub fn is_summary_platform_loading(app: &AppSummary, resolved_other_ids: &HashSet<String>) -> bool {
    is_platform_loading(
        Some(app.core.id.as_str()),
        &app.core.platforms,
        resolved_other_ids,
    )
}

/// 按已选平台集合匹配：空选择返回 `false`；空 `platforms` 仅匹配 `Other` 桶。
pub fn match_platform_set(platforms: &[String], selected: &BTreeSet<PlatformId>) -> bool {
    if selected.is_empty() {
        return false;
    }
    if platforms.is_empty() {
        return selected.contains(&PlatformId::Other);
    }
    platforms
        .iter()
        .any(|p| PlatformId::parse(p).is_some_and(|pid| selected.contains(&pid)))
}

/// 结合加载中状态的平台匹配：
/// - 空选择 `∅` 恒返回 `false`（杜绝任何视图/加载行穿透）；
/// - 非空选择下，未确认加载中行保持可见，已落定行按 `match_platform_set` 过滤。
pub fn match_platform_set_with_loading(
    app_id: Option<&str>,
    platforms: &[String],
    selected: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> bool {
    if selected.is_empty() {
        return false;
    }
    if is_platform_loading(app_id, platforms, resolved_other_ids) {
        return true;
    }
    match_platform_set(platforms, selected)
}

/// 切换单个平台选中态（空集合是合法状态）。
pub fn toggle_platform_set(prev: &BTreeSet<PlatformId>, id: PlatformId) -> BTreeSet<PlatformId> {
    let mut next = prev.clone();
    if !next.remove(&id) {
        next.insert(id);
    }
    next
}

/// 将 `ui_prefs` 中的 JSON 字符串解析为平台集合：
/// - `None`、空串、非法的非数组 JSON -> 回退全部 6 平台全选；
/// - 合法 JSON 数组 `[]` -> 返回空集合 `∅`（绝不回退全选）；
/// - 未知平台名过滤丢弃（仅含未知名的合法数组返回空集合）。
pub fn parse_selected_platforms_json(raw: Option<&str>) -> BTreeSet<PlatformId> {
    let Some(raw) = raw else {
        return PlatformId::all_set();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PlatformId::all_set();
    }
    match parse_json_string_array(trimmed) {
        Some(items) => items
            .into_iter()
            .filter_map(|s| PlatformId::parse(&s))
            .collect(),
        None => PlatformId::all_set(),
    }
}

/// 将平台集合序列化为标准 JSON 字符串数组（按 `PLATFORM_IDS` 固定顺序）。
pub fn serialize_selected_platforms_json(selected: &BTreeSet<PlatformId>) -> String {
    let parts: Vec<String> = PLATFORM_IDS
        .iter()
        .filter(|id| selected.contains(id))
        .map(|id| format!("\"{}\"", id.as_str()))
        .collect();
    format!("[{}]", parts.join(","))
}

/// 轻量 JSON 字符串数组解析器（不引入额外依赖；非法格式或非数组返回 `None`）。
fn parse_json_string_array(src: &str) -> Option<Vec<String>> {
    let bytes = src.as_bytes();
    let mut pos = 0usize;
    let skip_ws = |pos: &mut usize| {
        while let Some(&b) = bytes.get(*pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                *pos += 1;
            } else {
                break;
            }
        }
    };

    skip_ws(&mut pos);
    if bytes.get(pos) != Some(&b'[') {
        return None;
    }
    pos += 1;
    skip_ws(&mut pos);

    let mut out = Vec::new();
    if bytes.get(pos) == Some(&b']') {
        pos += 1;
        skip_ws(&mut pos);
        return (pos == bytes.len()).then_some(out);
    }

    loop {
        skip_ws(&mut pos);
        if bytes.get(pos) != Some(&b'"') {
            return None;
        }
        pos += 1;
        let mut item = String::new();
        let mut closed = false;
        while pos < bytes.len() {
            let b = bytes[pos];
            if b == b'"' {
                pos += 1;
                closed = true;
                break;
            }
            if b == b'\\' {
                pos += 1;
                let esc = *bytes.get(pos)?;
                pos += 1;
                match esc {
                    b'"' => item.push('"'),
                    b'\\' => item.push('\\'),
                    b'/' => item.push('/'),
                    b'n' => item.push('\n'),
                    b'r' => item.push('\r'),
                    b't' => item.push('\t'),
                    _ => item.push(esc as char),
                }
            } else {
                let ch = src[pos..].chars().next()?;
                item.push(ch);
                pos += ch.len_utf8();
            }
        }
        if !closed {
            return None;
        }
        out.push(item);

        skip_ws(&mut pos);
        match bytes.get(pos) {
            Some(&b',') => pos += 1,
            Some(&b']') => {
                pos += 1;
                skip_ws(&mut pos);
                return (pos == bytes.len()).then_some(out);
            }
            _ => return None,
        }
    }
}

/// 待 `get_platforms_lite` 回填的目标条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformLiteTarget {
    pub key: String,
    pub lite_id: String,
}

/// 筛选需要轻量回填平台的未收录空平台行（跳过已收录行、已确认 other 与在途键，上限 `cap`）。
pub fn select_list_lite_targets(
    summaries: &[AppSummary],
    resolved_other_ids: &HashSet<String>,
    inflight: &HashSet<String>,
    cap: usize,
) -> Vec<PlatformLiteTarget> {
    let limit = if cap == 0 { LITE_TARGET_CAP } else { cap };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for s in summaries {
        if !s.core.platforms.is_empty() {
            continue;
        }
        if s.core.is_cataloged == Some(true) {
            continue;
        }
        let key = normalize_loading_key(Some(s.core.id.as_str()));
        if key.is_empty()
            || resolved_other_ids.contains(&key)
            || inflight.contains(&key)
            || !seen.insert(key.clone())
        {
            continue;
        }
        out.push(PlatformLiteTarget {
            key,
            lite_id: s.core.id.clone(),
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// 全局设备平台筛选与视图分布槽状态容器。
#[derive(Debug, Clone)]
pub struct PlatformFilterStore {
    pub selected_platforms: BTreeSet<PlatformId>,
    pub resolved_other_ids: HashSet<String>,
    pub view_platform_counts: Option<(ViewType, PlatformCounts)>,
    pub inflight_backfill: HashSet<String>,
    pub backfill_seq: u64,
}

impl Default for PlatformFilterStore {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformFilterStore {
    pub fn new() -> Self {
        Self {
            selected_platforms: PlatformId::all_set(),
            resolved_other_ids: HashSet::new(),
            view_platform_counts: None,
            inflight_backfill: HashSet::new(),
            backfill_seq: 0,
        }
    }

    pub fn load_from_pref(&mut self, raw: Option<&str>) {
        self.selected_platforms = parse_selected_platforms_json(raw);
    }

    pub fn serialize_selected(&self) -> String {
        serialize_selected_platforms_json(&self.selected_platforms)
    }

    pub fn toggle_platform(&mut self, id: PlatformId) {
        self.selected_platforms = toggle_platform_set(&self.selected_platforms, id);
    }

    pub fn set_selected(&mut self, selected: BTreeSet<PlatformId>) {
        self.selected_platforms = selected;
    }

    pub fn reset(&mut self) {
        self.selected_platforms = PlatformId::all_set();
    }

    pub fn is_empty(&self) -> bool {
        self.selected_platforms.is_empty()
    }

    pub fn is_platform_loading(&self, app_id: Option<&str>, platforms: &[String]) -> bool {
        is_platform_loading(app_id, platforms, &self.resolved_other_ids)
    }

    pub fn platform_load_state(
        &self,
        app_id: Option<&str>,
        platforms: &[String],
    ) -> PlatformLoadState {
        platform_load_state(app_id, platforms, &self.resolved_other_ids)
    }

    /// 确认一批空平台应用的真实归属为 `Other`。
    pub fn confirm_other_ids(&mut self, ids: &[String]) -> bool {
        let mut changed = false;
        for raw in ids {
            let key = canonical_lookup_id(raw);
            if !key.is_empty() && self.resolved_other_ids.insert(key) {
                changed = true;
            }
        }
        changed
    }

    /// 当已有具体平台到达时移除 `resolved_other_ids` 中的旧记录。
    pub fn clear_resolved_other_for_patched(&mut self, ids: impl IntoIterator<Item = String>) {
        for raw in ids {
            let key = canonical_lookup_id(&raw);
            self.resolved_other_ids.remove(&key);
        }
    }

    /// 上报当前视图作用域的平台分布（`None` 清空并回落至全库口径）。
    pub fn report_view_counts(
        &mut self,
        current_view: ViewType,
        view: ViewType,
        counts: Option<PlatformCounts>,
    ) {
        if view != current_view {
            return;
        }
        self.view_platform_counts = counts.map(|c| (view, c));
    }

    /// 切换视图时自动清空视图级覆盖槽，回落至全库/搜索分布。
    pub fn clear_view_counts_on_switch(&mut self) {
        self.view_platform_counts = None;
    }

    /// 递增回填世代（搜索词变更或重搜时调用，丢弃过期在途回填）。
    pub fn advance_backfill_seq(&mut self) -> u64 {
        self.backfill_seq = self.backfill_seq.wrapping_add(1);
        self.backfill_seq
    }

    /// 计算最终生效的侧栏平台分布计数。
    pub fn effective_sidebar_counts(
        &self,
        current_view: ViewType,
        catalog_counts: PlatformCounts,
        search_counts: Option<PlatformCounts>,
    ) -> PlatformCounts {
        if let Some((slot_view, counts)) = self.view_platform_counts {
            if slot_view == current_view {
                return counts;
            }
        }
        search_counts.unwrap_or(catalog_counts)
    }
}

#[cfg(test)]
mod pref_key_tests {
    use super::*;

    #[test]
    fn platform_filter_key_matches_core_and_legacy_is_read_only_fallback() {
        assert_eq!(UI_PREF_PLATFORM_FILTER_KEY, "ui.filter.platforms");
        let new = Some(r#"["linux"]"#.to_string());
        let old = Some(r#"["windows"]"#.to_string());
        assert_eq!(
            pick_platform_filter_pref(new.clone(), old.clone()),
            (new, false)
        );
        assert_eq!(pick_platform_filter_pref(None, old.clone()), (old, true));
        assert_eq!(pick_platform_filter_pref(None, None), (None, false));
    }

    #[test]
    fn other_label_is_localized() {
        assert_eq!(PlatformId::Other.label(Locale::EnUs), "Other");
        assert_eq!(PlatformId::Other.label(Locale::ZhCn), "其他");
        assert_eq!(PlatformId::Macos.label(Locale::ZhCn), "macOS");
        assert_eq!(
            format_platform_labels_localized(&["other".into(), "x".into()], Locale::EnUs),
            "Other, x"
        );
    }
}
