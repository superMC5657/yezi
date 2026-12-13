//! 派生选择器：委托 `selectors.rs` 的全站同源闭合查询与视图聚合读取接口。

use super::*;
use crate::components::InstallStatus;
use crate::stores::platform_filter::is_summary_platform_loading;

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

impl AppStore {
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

    pub fn apps_by_id(&self) -> HashMap<String, AppSummary> {
        build_apps_by_id(&self.catalog.full_merged_catalog_apps)
    }

    pub fn filtered_installed_apps(&self) -> Vec<InstalledApp> {
        let apps_by_id = self.apps_by_id();
        let rows = crate::stores::selectors::resolve_installed_platform_rows(
            &self.library.installed_apps,
            &apps_by_id,
            &self.library.installed_hydrated_by_id,
            host_platform(),
        );
        select_platform_filtered_installed(
            &self.library.installed_apps,
            &rows,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn filtered_updates(&self) -> Vec<UpdateItem> {
        let apps_by_id = self.apps_by_id();
        let rows = crate::stores::selectors::resolve_installed_platform_rows(
            &self.library.installed_apps,
            &apps_by_id,
            &self.library.installed_hydrated_by_id,
            host_platform(),
        );
        select_platform_filtered_updates(
            &self.library.updates,
            &rows,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn sidebar_updates_count(&self) -> usize {
        let apps_by_id = self.apps_by_id();
        sidebar_updates_count(&SidebarUpdatesInput {
            installed_apps: &self.library.installed_apps,
            updates: &self.library.updates,
            rules: &self.library.update_rules,
            apps_by_id: &apps_by_id,
            cached_details_by_id: &self.library.installed_hydrated_by_id,
            selected: &self.platform_filter.selected_platforms,
            resolved_other_ids: &self.platform_filter.resolved_other_ids,
            host: host_platform(),
        })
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
        let catalog_counts = select_platform_counts(
            &self.catalog.full_merged_catalog_apps,
            &self.platform_filter.resolved_other_ids,
        );
        let search_counts = (self.navigation.current_view == ViewType::Home
            && !self.catalog.search_query.trim().is_empty())
        .then(|| {
            let search_merged = self.catalog.search_merged_apps();
            let online = self.annotated_online_apps();
            let combined = if online.is_empty() {
                search_merged
            } else {
                merge_apps_for_platform_counts(&search_merged, &online)
            };
            select_platform_counts(&combined, &self.platform_filter.resolved_other_ids)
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

    /// 将确认无平台信息的条目归入 `Other`（不触发通知）。
    pub fn mark_platform_other_ids(&mut self, ids: &[String]) {
        if !ids.is_empty() {
            self.platform_filter.confirm_other_ids(ids);
        }
    }
}
