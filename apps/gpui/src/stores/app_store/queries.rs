//! 派生选择器：委托 `selectors.rs` 的全站同源闭合查询与视图聚合读取接口。

use super::*;
use crate::components::InstallStatus;
use crate::stores::platform_filter::is_summary_platform_loading;
use std::rc::Rc;

/// 应用卡片所需的 `AppStore` 聚合快照（安装态、收藏/关注、平台加载与收录态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppCardState {
    pub install_status: InstallStatus,
    pub is_favorite: bool,
    pub is_watched: bool,
    pub platform_loading: bool,
    pub is_custom_existing: bool,
    pub is_moving_in: bool,
}

/// 行顺序跟随安装快照。同一规范键的筛选以首行为准，分布逐行计数。
pub(super) struct InstalledPlatforms {
    revisions: (u64, u64),
    rows: Vec<(String, Vec<String>)>,
    positions: HashMap<String, Vec<usize>>,
}

impl InstalledPlatforms {
    fn new(store: &AppStore, revisions: (u64, u64)) -> Self {
        crate::frame_trace::count("build.platform");
        let mut positions = HashMap::with_capacity(store.library.installed_apps.len());
        let rows = store
            .library
            .installed_apps
            .iter()
            .enumerate()
            .map(|(i, app)| {
                let key = canonical_lookup_id(&app.app_id);
                if !key.is_empty() {
                    positions
                        .entry(key.clone())
                        .or_insert_with(Vec::new)
                        .push(i);
                }
                let platforms = store.resolve_platforms(&key, app);
                (key, platforms)
            })
            .collect();
        Self {
            revisions,
            rows,
            positions,
        }
    }

    fn refresh(&mut self, store: &AppStore, key: &str) {
        if self.rows.len() != store.library.installed_apps.len()
            || self.revisions
                != (
                    store.catalog.merged_revision,
                    store.library.installed_revision,
                )
        {
            return;
        }
        if let Some(indices) = self.positions.get(key) {
            for &i in indices {
                self.rows[i].1 = store.resolve_platforms(key, &store.library.installed_apps[i]);
            }
        }
    }

    fn matches(&self, key: &str, filter: &PlatformFilterStore) -> bool {
        self.positions.get(key).is_some_and(|indices| {
            let i = indices[0];
            crate::stores::match_platform_set_with_loading(
                Some(key),
                &self.rows[i].1,
                &filter.selected_platforms,
                &filter.resolved_other_ids,
            )
        })
    }
}

pub(super) struct AllowedCatalog {
    revisions: (u64, u64),
    selected: BTreeSet<PlatformId>,
    ids: Rc<Vec<String>>,
}

pub(crate) struct SearchProjection {
    revisions: (u64, u64),
    selected: BTreeSet<PlatformId>,
    pub(crate) raw_local: usize,
    pub(crate) local: Rc<Vec<AppSummary>>,
    pub(crate) online: Rc<Vec<AppSummary>>,
    counts: PlatformCounts,
}

impl AppStore {
    pub(crate) fn search_projection(&self) -> Rc<SearchProjection> {
        let revisions = (self.catalog.search_revision, self.catalog.merged_revision);
        let filter = &self.platform_filter;
        let mut cached = self.search_projection.borrow_mut();
        if let Some(rows) = cached.as_ref() {
            if rows.revisions == revisions && rows.selected == filter.selected_platforms {
                return rows.clone();
            }
        }
        crate::frame_trace::count("derive.search");
        let mut local = self.catalog.search_merged_apps();
        let mut online = self.annotated_online_apps();
        let raw_local = local.len();
        let combined = merge_apps_for_platform_counts(&local, &online);
        let counts = select_platform_counts(&combined, &filter.resolved_other_ids);
        let matches = |app: &AppSummary| {
            !filter.is_empty()
                && crate::stores::match_platform_set_with_loading(
                    Some(&app.core.id),
                    &app.core.platforms,
                    &filter.selected_platforms,
                    &filter.resolved_other_ids,
                )
        };
        local.retain(matches);
        online.retain(matches);
        let result = Rc::new(SearchProjection {
            revisions,
            selected: filter.selected_platforms.clone(),
            raw_local,
            local: Rc::new(local),
            online: Rc::new(online),
            counts,
        });
        *cached = Some(result.clone());
        result
    }

    /// 三个发现页共享筛选快照。只在请求交给核心时复制 ID，空选择也显式传空列表。
    pub(crate) fn allowed_catalog_ids(&self) -> Rc<Vec<String>> {
        let filter = &self.platform_filter;
        let revisions = (self.catalog.merged_revision, self.catalog.platform_revision);
        let mut cache = self.allowed_catalog.borrow_mut();
        if let Some(cached) = cache.as_ref() {
            if cached.revisions == revisions && cached.selected == filter.selected_platforms {
                return cached.ids.clone();
            }
        }
        crate::frame_trace::count(match self.current_view() {
            ViewType::Home => "filter.featured",
            ViewType::Latest => "filter.latest",
            ViewType::Categories => "filter.categories",
            _ => "filter.catalog",
        });
        let mut ids = Vec::new();
        if !filter.is_empty() {
            for (key, &index) in self.catalog.merged_positions() {
                let row = &self.catalog.full_merged_catalog_apps[index];
                if crate::stores::match_platform_set_with_loading(
                    Some(key),
                    &row.core.platforms,
                    &filter.selected_platforms,
                    &filter.resolved_other_ids,
                ) {
                    ids.push(key.clone());
                }
            }
            ids.sort_unstable();
        }
        // 平台元数据变化可只影响计数。真实清单替换即使 ID 相同也要重新分页。
        let ids = match cache.as_ref() {
            Some(prev) if prev.revisions.0 == revisions.0 && *prev.ids == ids => prev.ids.clone(),
            _ => Rc::new(ids),
        };
        *cache = Some(AllowedCatalog {
            revisions,
            selected: filter.selected_platforms.clone(),
            ids: ids.clone(),
        });
        ids
    }

    // ── 派生选择器（委托 `selectors.rs`，全站同源闭合） ────────────────────────

    pub fn full_merged_catalog_apps(&self) -> &[AppSummary] {
        &self.catalog.full_merged_catalog_apps
    }

    pub fn catalog_platform_filtered_apps(&self) -> Vec<AppSummary> {
        select_platform_filtered_apps(
            &self.catalog.full_merged_catalog_apps,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn search_merged_apps(&self) -> Vec<AppSummary> {
        self.catalog.search_merged_apps()
    }

    pub fn search_platform_filtered_apps(&self) -> Vec<AppSummary> {
        let merged = self.catalog.search_merged_apps();
        select_platform_filtered_apps(
            &merged,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn annotated_online_apps(&self) -> Vec<AppSummary> {
        crate::stores::selectors::annotate_online_cataloged(
            &self.catalog.online_apps,
            &self.catalog.full_merged_catalog_apps,
            &self.catalog.local_library_summaries,
        )
    }

    pub fn platform_filtered_online_apps(&self) -> Vec<AppSummary> {
        let annotated = self.annotated_online_apps();
        select_platform_filtered_apps(
            &annotated,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn platform_filtered_recent_apps(&self) -> Vec<AppSummary> {
        let summaries = self.catalog.recently_viewed_summaries();
        select_platform_filtered_apps(
            &summaries,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn favorites_view_apps(&self) -> Vec<AppSummary> {
        let catalog_filtered = self.catalog_platform_filtered_apps();
        select_favorites_view_apps(
            &catalog_filtered,
            &self.catalog.uncataloged_extra_apps,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    fn resolve_platforms(&self, key: &str, inst: &InstalledApp) -> Vec<String> {
        self.catalog
            .merged_by_key(key)
            .filter(|app| !app.core.platforms.is_empty())
            .or_else(|| {
                self.library
                    .installed_hydrated_by_id
                    .get(key)
                    .filter(|app| !app.core.platforms.is_empty())
            })
            .map(|app| app.core.platforms.clone())
            .unwrap_or_else(|| {
                crate::stores::infer_installed_fallback_platforms(
                    &inst.install_method,
                    host_platform(),
                )
            })
    }

    fn installed_platforms(&self) -> std::cell::Ref<'_, InstalledPlatforms> {
        let revisions = (
            self.catalog.merged_revision,
            self.library.installed_revision,
        );
        let mut cache = self.installed_platforms.borrow_mut();
        if cache.as_ref().is_none_or(|p| {
            p.revisions != revisions || p.rows.len() != self.library.installed_apps.len()
        }) {
            *cache = Some(InstalledPlatforms::new(self, revisions));
        }
        drop(cache);
        std::cell::Ref::map(self.installed_platforms.borrow(), |p| p.as_ref().unwrap())
    }

    /// 详情和轻量平台补丁不改变安装顺序，只更新命中的行。旧快照由下次读取重建。
    pub(super) fn refresh_installed_platform(&self, key: &str) {
        if let Some(projection) = self.installed_platforms.borrow_mut().as_mut() {
            projection.refresh(self, key);
        }
    }

    pub fn filtered_installed_apps(&self) -> Vec<InstalledApp> {
        let platforms = self.installed_platforms();
        self.library
            .installed_apps
            .iter()
            .zip(&platforms.rows)
            .filter(|(_, (key, _))| platforms.matches(key, &self.platform_filter))
            .map(|(app, _)| app.clone())
            .collect()
    }

    pub fn filtered_updates(&self) -> Vec<UpdateItem> {
        let platforms = self.installed_platforms();
        self.library
            .updates
            .iter()
            .filter(|update| {
                platforms.matches(&canonical_lookup_id(&update.app_id), &self.platform_filter)
            })
            .cloned()
            .collect()
    }

    /// 「我的应用」平台分布只区分隐藏签，与全局平台选择及页内搜索无关。
    pub fn installed_platform_counts(&self, hidden: bool) -> PlatformCounts {
        let platforms = self.installed_platforms();
        let rules: HashMap<_, _> = self
            .library
            .update_rules
            .iter()
            .map(|r| (canonical_lookup_id(&r.app_id), r.is_hidden))
            .collect();
        crate::stores::selectors::count_platform_rows(
            platforms
                .rows
                .iter()
                .filter(|(key, _)| rules.get(key).copied().unwrap_or(false) == hidden)
                .map(|(key, platforms)| (key.as_str(), platforms.as_slice())),
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn sidebar_updates_count(&self) -> usize {
        if self.platform_filter.is_empty() || self.library.updates.is_empty() {
            return 0;
        }
        let platforms = self.installed_platforms();
        let updates: HashSet<_> = self
            .library
            .updates
            .iter()
            .map(|u| canonical_lookup_id(&u.app_id))
            .collect();
        let rules: HashMap<_, _> = self
            .library
            .update_rules
            .iter()
            .map(|r| (canonical_lookup_id(&r.app_id), r))
            .collect();
        platforms
            .rows
            .iter()
            .filter(|(key, _)| {
                updates.contains(key)
                    && !rules.get(key).is_some_and(|r| r.is_hidden || r.is_frozen)
                    && platforms.matches(key, &self.platform_filter)
            })
            .count()
    }

    pub fn sidebar_favorites_count(&self) -> usize {
        sidebar_favorites_count(
            &self.library.favorite_ids,
            &self.catalog.full_merged_catalog_apps,
            &self.catalog.uncataloged_extra_apps,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn pending_group_counts(&self) -> PendingGroupCounts {
        let Some(entries) = self.library.custom_app_entries.as_deref() else {
            return PendingGroupCounts::default();
        };
        crate::stores::selectors::select_pending_group_counts(
            entries,
            &self.platform_filter.selected_platforms,
        )
    }

    pub fn sidebar_pending_count(&self) -> usize {
        let Some(entries) = self.library.custom_app_entries.as_deref() else {
            return 0;
        };
        sidebar_pending_count(entries, &self.platform_filter.selected_platforms)
    }

    pub fn sidebar_platform_counts(&self) -> PlatformCounts {
        crate::frame_trace::count("derive.sidebar");
        if let Some((view, counts)) = self.platform_filter.view_platform_counts {
            if view == self.navigation.current_view {
                return counts;
            }
        }
        let search_counts = (self.navigation.current_view == ViewType::Home
            && !self.catalog.search_query.trim().is_empty())
        .then(|| self.search_projection().counts);
        let catalog_counts = search_counts.unwrap_or_else(|| {
            select_platform_counts(
                &self.catalog.full_merged_catalog_apps,
                &self.platform_filter.resolved_other_ids,
            )
        });
        self.platform_filter.effective_sidebar_counts(
            self.navigation.current_view,
            catalog_counts,
            search_counts,
        )
    }

    // ── 视图聚合读取接口 ──────────────────────────────────────────────────────

    /// 按原始与 canonical 两种 id 派生安装状态（已装 / 纳管 / 安装中 / 卸载中 / 下载进度）。
    pub fn install_status(&self, app_id: &str) -> InstallStatus {
        self.install_status_for(app_id, &canonical_lookup_id(app_id))
    }

    fn install_status_for(&self, app_id: &str, canon: &str) -> InstallStatus {
        let is_installed = self.library.installed_by_key(canon).is_some()
            || (app_id != canon && self.library.installed_by_key(app_id).is_some());
        let is_managed = self.library.installed_loaded.then_some(is_installed);
        let dl_task = self.downloads.get(app_id);
        let is_dl_active = dl_task.is_some_and(|t| t.status.is_active());
        let pct = dl_task.and_then(|t| {
            if t.status.is_active() && t.total_bytes > 0 {
                Some(((t.downloaded_bytes.saturating_mul(100)) / t.total_bytes).min(100) as u8)
            } else {
                None
            }
        });
        let is_installing = self.library.installing_app_ids.contains(app_id)
            || self.library.installing_app_ids.contains(canon)
            || is_dl_active;
        let is_uninstalling = self.library.uninstalling_app_ids.contains(app_id)
            || self.library.uninstalling_app_ids.contains(canon);
        InstallStatus::new(is_installed, is_managed, is_installing)
            .uninstalling(is_uninstalling)
            .progress_pct(pct)
    }

    /// 已安装且具备启动入口（安装路径或 Node 包管理器）。
    pub fn can_launch_app(&self, app_id: &str) -> bool {
        let key = canonical_lookup_id(app_id);
        !key.is_empty()
            && self
                .library
                .installed_by_key(&key)
                .is_some_and(crate::stores::selectors::installed_app_can_launch)
    }

    /// 应用卡片聚合状态（含可启动判定的安装态）。
    pub fn app_card_state(&self, app: &AppSummary) -> AppCardState {
        crate::frame_trace::count("derive.card");
        let id = &app.core.id;
        let canon = canonical_lookup_id(id);
        let status = self.install_status_for(id, &canon);
        let can_launch = status.is_installed && self.can_launch_app(id);
        AppCardState {
            install_status: status.can_launch(can_launch),
            is_favorite: self.library.favorite_ids.contains(&canon),
            is_watched: self.library.watched_ids.contains(&canon),
            platform_loading: is_summary_platform_loading(
                app,
                &self.platform_filter.resolved_other_ids,
            ),
            is_custom_existing: self.library.has_custom_id(&canon),
            is_moving_in: self.library.is_moving_in(&canon),
        }
    }

    /// 共享仓库充实缓存（只读）。
    pub fn enrich_cache(&self) -> &RepoEnrichCache {
        &self.enrich_cache
    }

    /// 就地突变共享仓库充实缓存（不触发通知）。
    pub fn update_enrich_cache<R>(&mut self, mutate: impl FnOnce(&mut RepoEnrichCache) -> R) -> R {
        mutate(&mut self.enrich_cache)
    }
}
