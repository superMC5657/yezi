//! 目录状态域：严格隔离 `full_catalog_apps` 与 `search_local_apps`，管理本地库合并、最近浏览掩码与未收录补充池。

use crate::stores::platform_filter::{match_platform_set_with_loading, PlatformCounts, PlatformId};
use crate::stores::selectors::{
    annotate_online_cataloged, build_catalog_id_set, build_local_alias_status,
    custom_entry_to_summary, has_id_alias_match, is_local_library_status, restamp_local_marks,
    row_alias_keys, select_merged_catalog_apps, select_platform_counts, LocalAliasStatus,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use yezi_core::db::CustomAppEntry;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;
use yezi_core::services::RecentlyViewedApp;

/// 最近浏览前端清空遮罩（存储于 `ui_prefs` 的 `ui.recent.views_mask` 键，保留后端 `view_history` 供画像使用）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentViewsMask {
    pub cleared_at_sec: i64,
    pub reopened_at_ms: HashMap<String, i64>,
}

impl RecentViewsMask {
    pub fn from_json(raw: Option<&str>) -> Self {
        let Some(src) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::default();
        };
        let Ok(wire) = serde_json::from_str::<RecentViewsMaskWire>(src) else {
            return Self::default();
        };
        Self {
            cleared_at_sec: wire.cleared_at_sec.max(0),
            reopened_at_ms: wire
                .reopened_at
                .into_iter()
                .map(|(app_id, ts)| (canonical_lookup_id(&app_id), ts))
                .filter(|(key, ts)| !key.is_empty() && *ts > 0)
                .collect(),
        }
    }

    pub fn to_json(&self) -> String {
        let wire = RecentViewsMaskWire {
            cleared_at_sec: self.cleared_at_sec,
            reopened_at: self.reopened_at_ms.clone(),
        };
        serde_json::to_string(&wire).unwrap_or_default()
    }

    pub fn mark_cleared(&mut self, items: &[RecentlyViewedApp], now_sec: i64) {
        let max_viewed = items
            .iter()
            .map(|item| item.viewed_at)
            .filter(|&v| v > 0)
            .max()
            .unwrap_or(0);
        self.cleared_at_sec = now_sec.max(max_viewed).max(1);
        self.reopened_at_ms.clear();
    }

    pub fn unmask_app(&mut self, app_id: &str, now_ms: i64) -> bool {
        if self.cleared_at_sec <= 0 {
            return false;
        }
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return false;
        }
        self.reopened_at_ms.insert(key, now_ms);
        true
    }

    pub fn filter_items(&self, items: Vec<RecentlyViewedApp>) -> Vec<RecentlyViewedApp> {
        if self.cleared_at_sec <= 0 {
            return items;
        }
        let mut kept: Vec<(usize, i64, RecentlyViewedApp)> = Vec::new();
        let mut has_reopened = false;
        for (idx, item) in items.into_iter().enumerate() {
            let key = canonical_lookup_id(&item.summary.core.id);
            let reopened_ms = self.reopened_at_ms.get(&key).copied();
            let viewed_ms = item.viewed_at.saturating_mul(1000);
            let after_clear = item.viewed_at > self.cleared_at_sec;
            if let Some(reopened) = reopened_ms {
                has_reopened = true;
                kept.push((idx, viewed_ms.max(reopened), item));
            } else if after_clear {
                kept.push((idx, viewed_ms, item));
            }
        }
        if has_reopened && kept.len() > 1 {
            kept.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        kept.into_iter().map(|(_, _, item)| item).collect()
    }
}

/// `ui.recent.views_mask` 的 JSON 线格式（camelCase；出现未知字段时整体视为非法并回退默认掩码）。
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecentViewsMaskWire {
    #[serde(default)]
    cleared_at_sec: i64,
    #[serde(default)]
    reopened_at: HashMap<String, i64>,
}

/// Cached category membership is positional, never a copy of the card payload.
#[derive(Debug, Default)]
pub(crate) struct CategoryStats {
    positions: Vec<Vec<usize>>,
    previews: OnceCell<Vec<Vec<usize>>>,
    pub(crate) total_count: usize,
    pub(crate) visible_count: usize,
}

impl CategoryStats {
    pub(crate) fn count(&self, category: usize) -> usize {
        self.positions.get(category).map_or(0, Vec::len)
    }

    pub(crate) fn preview(&self, category: usize) -> &[usize] {
        self.previews
            .get()
            .and_then(|previews| previews.get(category))
            .map_or(&[], Vec::as_slice)
    }
}

#[derive(Debug, Clone)]
struct CategoryProjection {
    revisions: (u64, u64, u64),
    selected: BTreeSet<PlatformId>,
    categories: Vec<&'static str>,
    value: Rc<CategoryStats>,
}

type IconPositions = HashMap<String, Vec<usize>>;

#[derive(Debug, Clone, Default)]
struct IconIndexes {
    raw: OnceCell<IconPositions>,
    merged_duplicates: OnceCell<IconPositions>,
    local: OnceCell<IconPositions>,
    search: OnceCell<IconPositions>,
    online: OnceCell<IconPositions>,
    extra: OnceCell<IconPositions>,
    recents: OnceCell<IconPositions>,
}

fn icon_positions<'a>(rows: impl Iterator<Item = &'a AppSummary>) -> IconPositions {
    let mut positions: IconPositions = HashMap::new();
    for (index, row) in rows.enumerate() {
        crate::frame_trace::count("24.icon.index_row");
        let key = canonical_lookup_id(&row.core.id);
        // The old walker also accepted a blank-key batch for a malformed row.
        positions.entry(key).or_default().push(index);
    }
    positions
}

fn patch_one_icon(row: &mut AppSummary, path: &str) -> bool {
    crate::frame_trace::count("24.icon.point_hit");
    if row.core.icon == path {
        return false;
    }
    row.core.icon.clear();
    row.core.icon.push_str(path);
    true
}

fn patch_indexed_icons(
    rows: &mut [AppSummary],
    positions: &IconPositions,
    icons: &HashMap<String, String>,
) -> bool {
    let mut changed = false;
    for (key, icon) in icons {
        if let Some(indices) = positions.get(key) {
            for &index in indices {
                changed |= patch_one_icon(&mut rows[index], icon);
            }
        }
    }
    changed
}

/// 全局目录与搜索隔离容器。
#[derive(Debug, Clone)]
pub struct CatalogStore {
    /// 权威全量远端目录（来自 `search_apps("")`，绝不受顶栏搜索词裁剪）。
    pub full_catalog_apps: Vec<AppSummary>,
    full_catalog_loaded: bool,
    /// 顶栏搜索命中的本地段（仅顶栏搜索非空时更新，仅 `SearchResultsView` 消费）。
    pub search_local_apps: Vec<AppSummary>,
    /// 顶栏在线搜索命中段（仅 `SearchResultsView` 消费）。
    pub online_apps: Vec<AppSummary>,
    /// 顶栏搜索词。
    pub search_query: String,
    /// 未归档且属于本地库（`collected`/`local_collected`/`submitted`）的自维护摘要行。
    pub local_library_summaries: Vec<AppSummary>,
    /// 自维护草稿表是否已完成首读（`false` 时 `restamp` 原样透传已有本地标注）。
    pub local_library_loaded: bool,
    /// `show_custom` 开关（默认 `true`）。
    pub show_custom: bool,
    /// 合并远端全量与本地库的权威派生切片。
    pub full_merged_catalog_apps: Vec<AppSummary>,
    merged_positions: OnceCell<HashMap<String, usize>>,
    icon_indexes: IconIndexes,
    trend_positions: OnceCell<HashMap<String, (bool, usize)>>,
    catalog_ids: OnceCell<HashSet<String>>,
    merged_catalog_ids: OnceCell<HashSet<String>>,
    explicit_local_aliases: OnceCell<LocalAliasStatus>,
    online_local_aliases: OnceCell<LocalAliasStatus>,
    extra_positions: OnceCell<HashMap<String, usize>>,
    categories: RefCell<Option<CategoryProjection>>,
    platforms: Cell<Option<((u64, u64), PlatformCounts)>>,
    category_order_revision: u64,
    local_revision: u64,
    extras_revision: u64,
    pub(super) search_revision: u64,
    pub(super) merged_revision: u64,
    pub(crate) platform_revision: u64,
    /// 最近浏览展示条目（经 `RecentViewsMask` 过滤并叠加本地收录标记）。
    pub recently_viewed: Vec<RecentlyViewedApp>,
    /// 最近浏览清空掩码。
    pub recent_views_mask: RecentViewsMask,
    /// 收藏/关注未收录占位补充池。
    pub uncataloged_extra_apps: Vec<AppSummary>,
}

impl Default for CatalogStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogStore {
    pub fn new() -> Self {
        Self {
            full_catalog_apps: Vec::new(),
            full_catalog_loaded: false,
            search_local_apps: Vec::new(),
            online_apps: Vec::new(),
            search_query: String::new(),
            local_library_summaries: Vec::new(),
            local_library_loaded: false,
            show_custom: true,
            full_merged_catalog_apps: Vec::new(),
            merged_positions: Default::default(),
            icon_indexes: IconIndexes::default(),
            trend_positions: Default::default(),
            catalog_ids: Default::default(),
            merged_catalog_ids: Default::default(),
            explicit_local_aliases: Default::default(),
            online_local_aliases: Default::default(),
            extra_positions: Default::default(),
            categories: Default::default(),
            platforms: Default::default(),
            category_order_revision: 0,
            local_revision: 0,
            extras_revision: 0,
            search_revision: 0,
            merged_revision: 0,
            platform_revision: 0,
            recently_viewed: Vec::new(),
            recent_views_mask: RecentViewsMask::default(),
            uncataloged_extra_apps: Vec::new(),
        }
    }

    /// 只缓存首个规范键的位置，图标与详情写透后仍读取同一行的最新内容。
    pub fn merged_by_key(&self, key: &str) -> Option<&AppSummary> {
        self.full_merged_catalog_apps
            .get(*self.merged_positions().get(key)?)
    }

    pub(super) fn merged_positions(&self) -> &HashMap<String, usize> {
        self.merged_positions.get_or_init(|| {
            crate::frame_trace::count("build.catalog");
            let mut positions = HashMap::with_capacity(self.full_merged_catalog_apps.len());
            for (index, app) in self.full_merged_catalog_apps.iter().enumerate() {
                let key = canonical_lookup_id(&app.core.id);
                if !key.is_empty() {
                    positions.entry(key).or_insert(index);
                }
            }
            positions
        })
    }

    /// Confirmation can affect a second raw row even when the indexed first
    /// row for that canonical ID already has a known platform.
    pub(super) fn merged_platform_pending(&self, key: &str) -> bool {
        let Some(first) = self.merged_by_key(key) else {
            return false;
        };
        first.core.platforms.is_empty()
            || (self.merged_positions().len() < self.full_merged_catalog_apps.len()
                && self.full_merged_catalog_apps.iter().any(|row| {
                    row.core.platforms.is_empty() && canonical_lookup_id(&row.core.id) == key
                }))
    }

    /// Trends use raw remote rows followed by explicit local rows, even
    /// when a local row is hidden from the merged discovery catalog.
    pub(crate) fn trend_by_key(&self, key: &str) -> Option<&AppSummary> {
        if key.is_empty() {
            return None;
        }
        let aliases = self.trend_positions.get_or_init(|| {
            crate::frame_trace::count("19.trend_alias_positions");
            let mut positions = HashMap::new();
            for (local, rows) in [
                (false, &self.full_catalog_apps),
                (true, &self.local_library_summaries),
            ] {
                for (index, app) in rows.iter().enumerate() {
                    for alias in std::iter::once(app.core.id.trim().to_ascii_lowercase()).chain(
                        row_alias_keys(
                            &app.core.id,
                            Some(&app.core.owner),
                            Some(&app.core.repo),
                            app.core.forge.as_deref(),
                        ),
                    ) {
                        if !alias.is_empty() {
                            positions.entry(alias).or_insert((local, index));
                        }
                    }
                }
            }
            positions
        });
        let (local, position) = *aliases.get(key)?;
        let rows = if local {
            &self.local_library_summaries
        } else {
            &self.full_catalog_apps
        };
        rows.get(position)
    }

    pub(crate) fn catalog_id_set(&self) -> &HashSet<String> {
        self.catalog_ids.get_or_init(|| {
            crate::frame_trace::count("19.catalog_alias_builds");
            build_catalog_id_set(&self.full_catalog_apps)
        })
    }

    pub(crate) fn merged_catalog_id_set(&self) -> &HashSet<String> {
        self.merged_catalog_ids.get_or_init(|| {
            crate::frame_trace::count("19.catalog_alias_builds");
            build_catalog_id_set(&self.full_merged_catalog_apps)
        })
    }

    pub(crate) fn local_alias_status(&self) -> &LocalAliasStatus {
        self.explicit_local_aliases
            .get_or_init(|| build_local_alias_status(&self.local_library_summaries))
    }

    pub(crate) fn loaded_local_aliases(&self) -> Option<&LocalAliasStatus> {
        self.local_library_loaded.then(|| self.local_alias_status())
    }

    fn merged_local_rows(&self) -> impl Iterator<Item = &AppSummary> {
        self.full_merged_catalog_apps
            .iter()
            .filter(|a| a.core.source.as_deref() == Some("local"))
    }

    pub(crate) fn annotate_online(&self, rows: &[AppSummary]) -> Vec<AppSummary> {
        if rows.is_empty() {
            return Vec::new();
        }
        let local = self.online_local_aliases.get_or_init(|| {
            build_local_alias_status(
                self.merged_local_rows()
                    .chain(&self.local_library_summaries),
            )
        });
        let local = (self.local_library_loaded || !local.is_empty()).then_some(local);
        annotate_online_cataloged(rows, self.merged_catalog_id_set(), local)
    }

    pub(crate) fn favorite_by_key(&self, key: &str) -> Option<&AppSummary> {
        self.merged_by_key(key).or_else(|| {
            let extra_positions = self.extra_positions.get_or_init(|| {
                let mut positions = HashMap::new();
                for (idx, row) in self.uncataloged_extra_apps.iter().enumerate() {
                    let key = canonical_lookup_id(&row.core.id);
                    if !key.is_empty() {
                        positions.entry(key).or_insert(idx);
                    }
                }
                positions
            });
            self.uncataloged_extra_apps.get(*extra_positions.get(key)?)
        })
    }

    pub(crate) fn set_uncataloged_extras(&mut self, apps: Vec<AppSummary>) {
        self.uncataloged_extra_apps = apps;
        self.icon_indexes.extra.take();
        self.extra_positions.take();
        self.extras_revision = self.extras_revision.wrapping_add(1);
    }

    pub(crate) fn favorite_revisions(&self) -> (u64, u64, u64, u64) {
        (
            self.merged_revision,
            self.search_revision,
            self.local_revision,
            self.extras_revision,
        )
    }

    pub(crate) fn platform_counts(&self, resolved_other: &HashSet<String>) -> PlatformCounts {
        let revisions = (self.merged_revision, self.platform_revision);
        if let Some((cached_revisions, counts)) = self.platforms.get() {
            if cached_revisions == revisions {
                return counts;
            }
        }
        crate::frame_trace::count("19.platform_counts");
        let counts = select_platform_counts(&self.full_merged_catalog_apps, resolved_other);
        self.platforms.set(Some((revisions, counts)));
        counts
    }

    fn categories_projection(
        &self,
        categories: &[&'static str],
        selected: &BTreeSet<PlatformId>,
        resolved_other: &HashSet<String>,
    ) -> Rc<CategoryStats> {
        let revisions = (
            self.merged_revision,
            self.platform_revision,
            self.category_order_revision,
        );
        let mut cache = self.categories.borrow_mut();
        if let Some(cached) = cache.as_ref() {
            if cached.revisions == revisions
                && &cached.selected == selected
                && cached.categories == categories
            {
                return cached.value.clone();
            }
        }

        crate::frame_trace::count("19.category_members");
        let mut positions = vec![Vec::new(); categories.len()];
        let mut visible_count = 0;
        if !selected.is_empty() {
            for (idx, app) in self.full_merged_catalog_apps.iter().enumerate() {
                if !match_platform_set_with_loading(
                    Some(&app.core.id),
                    &app.core.platforms,
                    selected,
                    resolved_other,
                ) {
                    continue;
                }
                visible_count += 1;
                let category = app.core.category.trim();
                let name = app.core.category_name.trim();
                for (slot, key) in categories.iter().enumerate() {
                    if category.eq_ignore_ascii_case(key) || name.eq_ignore_ascii_case(key) {
                        positions[slot].push(idx);
                    }
                }
            }
        }
        let value = Rc::new(CategoryStats {
            total_count: positions.iter().map(Vec::len).sum(),
            visible_count,
            positions,
            previews: OnceCell::new(),
        });
        *cache = Some(CategoryProjection {
            revisions,
            selected: selected.clone(),
            categories: categories.to_vec(),
            value: value.clone(),
        });
        value
    }

    pub(crate) fn category_count(
        &self,
        categories: &[&'static str],
        selected: &BTreeSet<PlatformId>,
        resolved_other: &HashSet<String>,
        slot: usize,
    ) -> usize {
        // Detail does not prepare any preview rows.
        self.categories_projection(categories, selected, resolved_other)
            .count(slot)
    }

    pub(crate) fn category_stats(
        &self,
        categories: &[&'static str],
        selected: &BTreeSet<PlatformId>,
        resolved_other: &HashSet<String>,
    ) -> Rc<CategoryStats> {
        let projection = self.categories_projection(categories, selected, resolved_other);
        projection.previews.get_or_init(|| {
            crate::frame_trace::count("19.category_previews");
            projection
                .positions
                .iter()
                .map(|positions| {
                    let mut top = Vec::with_capacity(4);
                    for &position in positions {
                        let row = &self.full_merged_catalog_apps[position].core;
                        let at = top.partition_point(|&index: &usize| {
                            let other = &self.full_merged_catalog_apps[index].core;
                            other.stars > row.stars
                                || (other.stars == row.stars && other.id <= row.id)
                        });
                        if at < 3 {
                            top.insert(at, position);
                            top.truncate(3);
                        }
                    }
                    top
                })
                .collect()
        });
        projection
    }

    pub fn recompute_merged(&mut self) {
        self.merged_positions.take();
        self.icon_indexes.merged_duplicates.take();
        self.trend_positions.take();
        self.merged_catalog_ids.take();
        self.online_local_aliases.take();
        self.merged_revision = self.merged_revision.wrapping_add(1);
        self.full_merged_catalog_apps = select_merged_catalog_apps(
            &self.full_catalog_apps,
            &self.local_library_summaries,
            self.show_custom,
            None,
        );
    }

    /// 刷新权威全量远端目录（不会触碰 `search_local_apps`），并重标最近浏览行。
    pub fn set_full_catalog_apps(&mut self, apps: Vec<AppSummary>) {
        self.full_catalog_apps = apps;
        self.icon_indexes.raw.take();
        self.catalog_ids.take();
        self.full_catalog_loaded = true;
        self.recompute_merged();
        self.restamp_recent_views();
    }

    /// 更新顶栏搜索本地结果（不会触碰 `full_catalog_apps`）。
    pub fn set_search_local_apps(&mut self, apps: Vec<AppSummary>) {
        self.search_revision = self.search_revision.wrapping_add(1);
        self.icon_indexes.search.take();
        self.search_local_apps = apps;
    }

    /// 更新在线搜索结果（不会触碰 `full_catalog_apps`）。
    pub fn set_online_apps(&mut self, apps: Vec<AppSummary>) {
        self.search_revision = self.search_revision.wrapping_add(1);
        self.icon_indexes.online.take();
        self.online_apps = apps;
    }

    /// 设置顶栏搜索词；若搜索词清空则清空搜索结果段，绝不影响 `full_catalog_apps`。
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        let query = query.into();
        let changed = self.search_query.trim() != query.trim();
        if changed {
            self.search_revision = self.search_revision.wrapping_add(1);
        }
        if changed || query.trim().is_empty() {
            self.icon_indexes.search.take();
            self.icon_indexes.online.take();
            self.search_local_apps.clear();
            self.online_apps.clear();
        }
        self.search_query = query;
    }

    /// 从后端 `custom_apps` 全量条目刷新本地库摘要并重标最近浏览行。
    pub fn sync_local_library_from_entries(&mut self, entries: &[CustomAppEntry]) {
        self.local_library_loaded = true;
        self.local_revision = self.local_revision.wrapping_add(1);
        self.explicit_local_aliases.take();
        self.icon_indexes.local.take();
        self.local_library_summaries = entries
            .iter()
            .filter(|e| !e.archived && is_local_library_status(Some(e.status.as_str())))
            .map(custom_entry_to_summary)
            .collect();
        self.recompute_merged();
        self.restamp_recent_views();
        // 收藏或关注详情可能先于本地库返回，首读和后续变更都要修正已缓存的标记。
        if !self.uncataloged_extra_apps.is_empty() {
            let rows = restamp_local_marks(
                &self.uncataloged_extra_apps,
                self.merged_catalog_id_set(),
                self.loaded_local_aliases(),
            );
            self.set_uncataloged_extras(rows);
        }
    }

    pub fn set_show_custom(&mut self, show: bool) {
        if self.show_custom != show {
            self.show_custom = show;
            self.recompute_merged();
        }
    }

    /// 按当前目录与本地库重标最近浏览行的认证和收录状态，保留历史条目。
    pub fn restamp_recent_views(&mut self) {
        if self.recently_viewed.is_empty() {
            return;
        }
        let catalog_ids = self.catalog_id_set();
        let local_opt = self.loaded_local_aliases();
        let mut raw_summaries: Vec<AppSummary> = self
            .recently_viewed
            .iter()
            .map(|r| r.summary.clone())
            .collect();
        if self.full_catalog_loaded {
            let verified_ids = self
                .full_catalog_apps
                .iter()
                .filter(|app| app.core.is_verified)
                .flat_map(|app| {
                    row_alias_keys(
                        &app.core.id,
                        Some(&app.core.owner),
                        Some(&app.core.repo),
                        app.core.forge.as_deref(),
                    )
                })
                .collect();
            for row in &mut raw_summaries {
                let core = &mut row.core;
                if core.source.as_deref() != Some("custom") {
                    core.is_verified = has_id_alias_match(
                        &core.id,
                        Some(&core.owner),
                        Some(&core.repo),
                        core.forge.as_deref(),
                        &verified_ids,
                    );
                }
            }
        }
        let restamped = restamp_local_marks(&raw_summaries, catalog_ids, local_opt);
        for (entry, updated) in self.recently_viewed.iter_mut().zip(restamped) {
            entry.summary = updated;
        }
    }

    pub fn set_recently_viewed(&mut self, items: Vec<RecentlyViewedApp>) {
        let filtered = self.recent_views_mask.filter_items(items);
        self.icon_indexes.recents.take();
        self.recently_viewed = filtered;
        self.restamp_recent_views();
    }

    pub(crate) fn clear_recently_viewed(&mut self) {
        self.icon_indexes.recents.take();
        self.recently_viewed.clear();
    }

    pub fn recently_viewed_summaries(&self) -> Vec<AppSummary> {
        self.recently_viewed
            .iter()
            .map(|r| r.summary.clone())
            .collect()
    }

    /// 返回合并本地库并按 `search_query` 过滤后的搜索本地段（仅 `SearchResultsView` 消费）。
    pub fn search_merged_apps(&self) -> Vec<AppSummary> {
        let q = self.search_query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        select_merged_catalog_apps(
            &self.search_local_apps,
            &self.local_library_summaries,
            self.show_custom,
            Some(q),
        )
    }

    /// Only touch the affected positions. The first merged slot already has
    /// a canonical index; retain the extra slots (including malformed keys)
    /// separately so duplicates receive the same update as the old walker.
    pub(super) fn patch_icon_batch(&mut self, icons: &HashMap<String, String>) {
        if icons.is_empty() {
            return;
        }
        let first = self.merged_positions();
        let first_hits: Vec<_> = icons
            .iter()
            .filter_map(|(key, icon)| first.get(key).map(|&index| (index, icon)))
            .collect();
        let duplicates = self.icon_indexes.merged_duplicates.get_or_init(|| {
            let mut out: IconPositions = HashMap::new();
            if first.len() != self.full_merged_catalog_apps.len() {
                for (index, app) in self.full_merged_catalog_apps.iter().enumerate() {
                    crate::frame_trace::count("24.icon.index_row");
                    let key = canonical_lookup_id(&app.core.id);
                    if first.get(&key) != Some(&index) {
                        out.entry(key).or_default().push(index);
                    }
                }
            }
            out
        });
        for (index, icon) in first_hits {
            patch_one_icon(&mut self.full_merged_catalog_apps[index], icon);
        }
        patch_indexed_icons(&mut self.full_merged_catalog_apps, duplicates, icons);
        macro_rules! patch {
            ($rows:ident, $index:ident) => {{
                let positions = self
                    .icon_indexes
                    .$index
                    .get_or_init(|| icon_positions(self.$rows.iter()));
                patch_indexed_icons(&mut self.$rows, positions, icons)
            }};
        }
        patch!(full_catalog_apps, raw);
        patch!(local_library_summaries, local);
        let local_search_changed = patch!(search_local_apps, search);
        let online_changed = patch!(online_apps, online);
        patch!(uncataloged_extra_apps, extra);
        let recents = self
            .icon_indexes
            .recents
            .get_or_init(|| icon_positions(self.recently_viewed.iter().map(|row| &row.summary)));
        for (key, icon) in icons {
            if let Some(indices) = recents.get(key) {
                for &index in indices {
                    patch_one_icon(&mut self.recently_viewed[index].summary, icon);
                }
            }
        }
        if local_search_changed || online_changed {
            self.search_revision = self.search_revision.wrapping_add(1);
        }
    }

    /// 回写轻量探测得到的平台列表至各非权威列表缓存。
    pub fn patch_platforms(&mut self, patched: &HashMap<String, Vec<String>>) {
        if patched.is_empty() {
            return;
        }
        let apply = |items: &mut [AppSummary]| {
            for item in items {
                let key = canonical_lookup_id(&item.core.id);
                if let Some(platforms) = patched.get(&key) {
                    if !platforms.is_empty() {
                        item.core.platforms = platforms.clone();
                    }
                }
            }
        };
        self.search_revision = self.search_revision.wrapping_add(1);
        apply(&mut self.search_local_apps);
        apply(&mut self.online_apps);
        apply(&mut self.uncataloged_extra_apps);
        for rec in &mut self.recently_viewed {
            let key = canonical_lookup_id(&rec.summary.core.id);
            if let Some(platforms) = patched.get(&key) {
                if !platforms.is_empty() {
                    rec.summary.core.platforms = platforms.clone();
                }
            }
        }
    }

    /// 详情拉取落定后写透各列表缓存中的公共元数据（保留本地收录标记与已确认的高优先级图标）。
    pub fn patch_detail_summary(&mut self, detail: &yezi_core::models::AppDetail) {
        let key = canonical_lookup_id(&detail.core.id);
        if key.is_empty() {
            return;
        }
        let apply_one = |core: &mut yezi_core::models::AppCore| {
            core.stars = detail.core.stars;
            core.forks = detail.core.forks;
            if !detail.core.license.trim().is_empty() {
                core.license = detail.core.license.clone();
            }
            if detail.is_stale != Some(true)
                && (detail.release.is_some() || !detail.core.latest_version.trim().is_empty())
            {
                core.latest_version.clone_from(&detail.core.latest_version);
                core.released_at = match &detail.release {
                    Some(record) => record.date.clone(),
                    None => detail.core.released_at.clone(),
                };
            }
            if !detail.core.platforms.is_empty() {
                core.platforms = detail.core.platforms.clone();
            }
            if !detail.core.description.trim().is_empty() {
                core.description = detail.core.description.clone();
            }
            if detail.core.description_en.is_some() {
                core.description_en = detail.core.description_en.clone();
            }
            if detail.core.homepage.is_some() {
                core.homepage = detail.core.homepage.clone();
            }
            if detail.core.is_verified {
                core.is_verified = true;
            }
            if !detail.core.icon.trim().is_empty() && core.icon.trim().is_empty() {
                core.icon = detail.core.icon.clone();
            }
        };
        let patch_slice = |items: &mut [AppSummary]| {
            let (mut platforms_changed, mut stars_changed) = (false, false);
            for item in items {
                if canonical_lookup_id(&item.core.id) == key {
                    platforms_changed |= !detail.core.platforms.is_empty()
                        && item.core.platforms != detail.core.platforms;
                    stars_changed |= item.core.stars != detail.core.stars;
                    apply_one(&mut item.core);
                }
            }
            (platforms_changed, stars_changed)
        };
        patch_slice(&mut self.full_catalog_apps);
        let (platforms_changed, stars_changed) = patch_slice(&mut self.full_merged_catalog_apps);
        if platforms_changed {
            self.platform_revision = self.platform_revision.wrapping_add(1);
        }
        if stars_changed {
            self.category_order_revision = self.category_order_revision.wrapping_add(1);
        }
        self.search_revision = self.search_revision.wrapping_add(1);
        patch_slice(&mut self.search_local_apps);
        patch_slice(&mut self.online_apps);
        patch_slice(&mut self.uncataloged_extra_apps);
        for rec in &mut self.recently_viewed {
            if canonical_lookup_id(&rec.summary.core.id) == key {
                apply_one(&mut rec.summary.core);
            }
        }
    }

    pub fn find_by_id(&self, id: &str) -> Option<&AppSummary> {
        let key = canonical_lookup_id(id);
        if key.is_empty() {
            return None;
        }
        self.merged_by_key(&key)
            .or_else(|| {
                self.search_local_apps
                    .iter()
                    .find(|a| canonical_lookup_id(&a.core.id) == key)
            })
            .or_else(|| {
                self.online_apps
                    .iter()
                    .find(|a| canonical_lookup_id(&a.core.id) == key)
            })
            .or_else(|| {
                self.recently_viewed
                    .iter()
                    .find(|r| canonical_lookup_id(&r.summary.core.id) == key)
                    .map(|r| &r.summary)
            })
            .or_else(|| {
                self.uncataloged_extra_apps
                    .iter()
                    .find(|a| canonical_lookup_id(&a.core.id) == key)
            })
    }
}
