//! 目录状态域：严格隔离 `full_catalog_apps` 与 `search_local_apps`，管理本地库合并、最近浏览掩码与未收录补充池。

use crate::stores::selectors::{
    build_catalog_id_set, custom_entry_to_summary, has_id_alias_match, is_local_library_status,
    restamp_local_marks, row_alias_keys, select_merged_catalog_apps,
};
use std::collections::HashMap;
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
    merged_positions: std::cell::OnceCell<HashMap<String, usize>>,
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

    pub fn recompute_merged(&mut self) {
        self.merged_positions.take();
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
        self.full_catalog_loaded = true;
        self.recompute_merged();
        self.restamp_recent_views();
    }

    /// 更新顶栏搜索本地结果（不会触碰 `full_catalog_apps`）。
    pub fn set_search_local_apps(&mut self, apps: Vec<AppSummary>) {
        self.search_revision = self.search_revision.wrapping_add(1);
        self.search_local_apps = apps;
    }

    /// 更新在线搜索结果（不会触碰 `full_catalog_apps`）。
    pub fn set_online_apps(&mut self, apps: Vec<AppSummary>) {
        self.search_revision = self.search_revision.wrapping_add(1);
        self.online_apps = apps;
    }

    /// 设置顶栏搜索词；若搜索词清空则清空搜索结果段，绝不影响 `full_catalog_apps`。
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        let query = query.into();
        if self.search_query.trim() != query.trim() {
            self.search_revision = self.search_revision.wrapping_add(1);
            self.search_local_apps.clear();
            self.online_apps.clear();
        }
        self.search_query = query;
        if self.search_query.trim().is_empty() {
            self.search_local_apps.clear();
            self.online_apps.clear();
        }
    }

    /// 从后端 `custom_apps` 全量条目刷新本地库摘要并重标最近浏览行。
    pub fn sync_local_library_from_entries(&mut self, entries: &[CustomAppEntry]) {
        self.local_library_loaded = true;
        self.local_library_summaries = entries
            .iter()
            .filter(|e| !e.archived && is_local_library_status(Some(e.status.as_str())))
            .map(custom_entry_to_summary)
            .collect();
        self.recompute_merged();
        self.restamp_recent_views();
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
        let catalog_ids = build_catalog_id_set(&self.full_catalog_apps);
        let local_opt = self
            .local_library_loaded
            .then_some(self.local_library_summaries.as_slice());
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
        let restamped = restamp_local_marks(&raw_summaries, &catalog_ids, local_opt);
        for (entry, updated) in self.recently_viewed.iter_mut().zip(restamped) {
            entry.summary = updated;
        }
    }

    pub fn set_recently_viewed(&mut self, items: Vec<RecentlyViewedApp>) {
        let filtered = self.recent_views_mask.filter_items(items);
        self.recently_viewed = filtered;
        self.restamp_recent_views();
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

    /// 每批只遍历一次列表，空路径表示显式首字母徽章。
    pub(super) fn patch_icon_batch(&mut self, icons: &HashMap<String, String>) {
        self.search_revision = self.search_revision.wrapping_add(1);
        let rows = self
            .full_catalog_apps
            .iter_mut()
            .chain(&mut self.full_merged_catalog_apps)
            .chain(&mut self.local_library_summaries)
            .chain(&mut self.search_local_apps)
            .chain(&mut self.online_apps)
            .chain(&mut self.uncataloged_extra_apps)
            .chain(self.recently_viewed.iter_mut().map(|r| &mut r.summary));
        for row in rows {
            if let Some(icon) = icons.get(&canonical_lookup_id(&row.core.id)) {
                row.core.icon.clone_from(icon);
            }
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
        if !detail.core.platforms.is_empty()
            && self
                .merged_by_key(&key)
                .is_some_and(|row| row.core.platforms != detail.core.platforms)
        {
            self.platform_revision = self.platform_revision.wrapping_add(1);
        }
        let apply_one = |core: &mut yezi_core::models::AppCore| {
            core.stars = detail.core.stars;
            core.forks = detail.core.forks;
            if !detail.core.license.trim().is_empty() {
                core.license = detail.core.license.clone();
            }
            if !detail.core.latest_version.trim().is_empty() {
                core.latest_version = detail.core.latest_version.clone();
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
            for item in items {
                if canonical_lookup_id(&item.core.id) == key {
                    apply_one(&mut item.core);
                }
            }
        };
        patch_slice(&mut self.full_catalog_apps);
        patch_slice(&mut self.full_merged_catalog_apps);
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
