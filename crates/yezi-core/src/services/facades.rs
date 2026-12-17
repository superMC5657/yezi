//! 面向进程内 GPUI 调用的领域门面集合（经 [`crate::runtime::CoreRuntime`] 访问）。

use crate::db::{CustomAppEntry, FeedbackScope};
use crate::github::models::CatalogItem;
use crate::icons::{IconCycleResult, IconHit};
use crate::launchpad::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadFeedResponse,
    LaunchpadPreflightResult, LaunchpadPulseItem, LaunchpadReactionResult, LaunchpadUpvoteResult,
};
use crate::models::{
    AppDetail, AppSummary, DeepLinkAction, DeveloperProfile, DevicePollResult, DownloadTask,
    FavoriteEntry, HydratedRepoCard, ImportUserDataResult, InstalledApp, ReadmeVariantsResponse,
    SearchListCacheEntry, StarredFeedCacheEntry, StarredPageResult, SyncCatalogResult, UpdateItem,
    UpdateRule, WatchDismissedEntry, WatchUpdatedPayload, WatchedApp,
};
use crate::oauth::{DeviceStartResult, OAuthUser, StarRepoOutcome};
use crate::recommend::FeaturedPage;
use crate::scanner::scan_dirs::CustomScanDirEntry;
use crate::scanner::{AppMatchResult, ImportAppRequest};
use crate::trends::models::{TrendBoardId, TrendBoardResponse};
use crate::{AppResult, AppState};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{
    AffinityProfileSummary, DownloadAssetResult, FeedPage, LatestWindow, LicenseAllowlist,
    OnlineSearchResult, ProxyTestResult, ReactionContent, RecentlyViewedApp, RuntimeConfigPayload,
    SimilarAppsResponse, TrendEnrichRequest,
};

/// `get_similar_apps` 强类型查询入参。
#[derive(Debug, Clone, Default)]
pub struct SimilarAppsQuery {
    pub app_id: String,
    pub name: Option<String>,
    pub owner: Option<String>,
    pub category: Option<String>,
    pub description: Option<String>,
    pub description_en: Option<String>,
    pub limit: Option<usize>,
}

impl SimilarAppsQuery {
    pub fn new(app_id: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            ..Default::default()
        }
    }

    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }
}

#[derive(Clone)]
pub struct CatalogFacade {
    pub(crate) state: Arc<AppState>,
}

impl CatalogFacade {
    pub async fn search_apps(
        &self,
        query: &str,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> AppResult<Vec<AppSummary>> {
        super::catalog_search::search_apps(&self.state, query.to_string(), limit, offset).await
    }

    pub async fn search_apps_online(
        &self,
        query: &str,
        search_id: Option<&str>,
        page: Option<u32>,
        per_page: Option<u32>,
        force_refresh: bool,
    ) -> AppResult<OnlineSearchResult> {
        super::catalog_search::search_apps_online(
            &self.state,
            query.to_string(),
            search_id.map(str::to_string),
            page,
            per_page,
            force_refresh,
        )
        .await
    }

    pub async fn enrich_trend_repos(
        &self,
        repos: Vec<TrendEnrichRequest>,
        board: Option<TrendBoardId>,
        force_refresh: bool,
    ) -> AppResult<Vec<Option<super::TrendEnrichedCard>>> {
        super::catalog_search::enrich_trend_repos(
            &self.state,
            repos,
            board.map(|b| b.as_str().to_string()),
            force_refresh,
        )
        .await
    }

    pub fn get_category_apps(
        &self,
        category: &str,
        page: Option<u32>,
        per_page: Option<u32>,
        allowed_ids: Option<Vec<String>>,
    ) -> AppResult<FeedPage> {
        super::catalog_feed::get_category_apps(
            &self.state,
            category.to_string(),
            page,
            per_page,
            allowed_ids,
        )
    }

    pub fn get_latest_catalog_apps(
        &self,
        window: LatestWindow,
        page: Option<u32>,
        per_page: Option<u32>,
        allowed_ids: Option<Vec<String>>,
    ) -> AppResult<FeedPage> {
        super::catalog_feed::get_latest_catalog_apps(
            &self.state,
            window,
            page,
            per_page,
            allowed_ids,
        )
    }

    pub fn get_featured_page(
        &self,
        visit_seed: u64,
        allowed_ids: Option<Vec<String>>,
    ) -> AppResult<FeaturedPage> {
        super::recommend::get_featured_page(&self.state, visit_seed, allowed_ids)
    }

    pub async fn sync_catalog(&self, force: bool) -> AppResult<SyncCatalogResult> {
        super::catalog_sync::sync_catalog(&self.state, force).await
    }

    pub fn consume_startup_catalog_synced(&self) -> bool {
        super::catalog_sync::consume_startup_catalog_synced(&self.state)
    }

    pub fn get_search_list_cache(
        &self,
        cache_key: &str,
    ) -> AppResult<Option<SearchListCacheEntry>> {
        super::trends_cache::get_search_list_cache(&self.state, cache_key.to_string())
    }

    pub fn save_search_list_cache(
        &self,
        cache_key: &str,
        norm_query: &str,
        payload_json: &str,
        has_private: bool,
    ) -> AppResult<()> {
        super::trends_cache::save_search_list_cache(
            &self.state,
            cache_key.to_string(),
            norm_query.to_string(),
            payload_json.to_string(),
            has_private,
        )
    }
}

#[derive(Clone)]
pub struct DetailFacade {
    pub(crate) state: Arc<AppState>,
}

impl DetailFacade {
    pub async fn get_app_details(&self, id: &str, force_refresh: bool) -> AppResult<AppDetail> {
        super::catalog_detail::get_app_details(&self.state, id.to_string(), force_refresh).await
    }

    pub async fn get_similar_apps(
        &self,
        query: SimilarAppsQuery,
    ) -> AppResult<SimilarAppsResponse> {
        super::catalog_detail::get_similar_apps(
            &self.state,
            query.app_id,
            query.name,
            query.owner,
            query.category,
            query.description,
            query.description_en,
            query.limit,
        )
        .await
    }

    pub async fn resolve_collection_apps(
        &self,
        app_ids: Vec<String>,
    ) -> AppResult<Vec<AppSummary>> {
        super::catalog_detail::resolve_collection_apps(&self.state, app_ids).await
    }

    pub async fn get_platforms_lite(
        &self,
        id: &str,
        force_refresh: bool,
    ) -> AppResult<crate::models::PlatformsLiteResult> {
        super::catalog_detail::get_platforms_lite(&self.state, id.to_string(), force_refresh).await
    }

    pub async fn get_cached_app_details_batch(
        &self,
        ids: Vec<String>,
    ) -> AppResult<Vec<Option<AppSummary>>> {
        super::catalog_detail::get_cached_app_details_batch(&self.state, ids).await
    }

    pub async fn get_confirmed_icons_batch(
        &self,
        ids: Vec<String>,
    ) -> AppResult<Vec<Option<super::catalog_detail::ConfirmedIcon>>> {
        super::catalog_detail::get_confirmed_icons_batch(&self.state, ids).await
    }

    pub async fn get_repo_cards_batch(
        &self,
        ids: Vec<String>,
    ) -> AppResult<Vec<Option<HydratedRepoCard>>> {
        super::catalog_detail::get_repo_cards_batch(&self.state, ids).await
    }

    pub async fn get_readme_variants(
        &self,
        app_id: &str,
        force_refresh: bool,
    ) -> AppResult<ReadmeVariantsResponse> {
        super::catalog_detail::get_readme_variants(&self.state, app_id.to_string(), force_refresh)
            .await
    }

    pub async fn fetch_or_cache_asset(
        &self,
        url: &str,
        app_id: Option<&str>,
    ) -> AppResult<PathBuf> {
        super::catalog_detail::fetch_or_cache_asset(
            &self.state,
            url.to_string(),
            app_id.map(str::to_string),
        )
        .await
    }
}

#[derive(Clone)]
pub struct CustomAppsFacade {
    pub(crate) state: Arc<AppState>,
}

impl CustomAppsFacade {
    /// 将 GitHub 摘要补全并保存为收录草稿，返回持久化后的条目。
    pub async fn move_in_to_draft(&self, app: AppSummary) -> AppResult<CustomAppEntry> {
        super::catalog_draft::move_in_to_draft(&self.state, app).await
    }

    pub fn list_custom_apps(&self, include_archived: bool) -> AppResult<Vec<CustomAppEntry>> {
        super::catalog_custom::list_custom_apps(&self.state, include_archived)
    }

    pub fn save_custom_app(&self, item: CatalogItem) -> AppResult<CustomAppEntry> {
        super::catalog_custom::save_custom_app(&self.state, item)
    }

    pub fn write_custom_draft(
        &self,
        item: CatalogItem,
        intent: super::DraftWrite,
    ) -> AppResult<CustomAppEntry> {
        super::catalog_custom::write_custom_draft(&self.state, item, intent)
    }

    pub fn delete_custom_app(&self, id: &str) -> AppResult<bool> {
        super::catalog_custom::delete_custom_app(&self.state, id.to_string())
    }

    pub fn collect_local_app(&self, id: &str) -> AppResult<CustomAppEntry> {
        super::catalog_custom::collect_local_app(&self.state, id.to_string())
    }

    pub fn revert_collected_to_draft(&self, id: &str) -> AppResult<CustomAppEntry> {
        super::catalog_custom::revert_collected_to_draft(&self.state, id.to_string())
    }

    pub fn withdraw_submitted(&self, id: &str) -> AppResult<CustomAppEntry> {
        super::catalog_custom::withdraw_submitted(&self.state, id.to_string())
    }

    pub fn mark_submitted(&self, id: &str, pr_url: &str) -> AppResult<CustomAppEntry> {
        super::catalog_custom::mark_submitted(&self.state, id.to_string(), pr_url.to_string())
    }

    pub fn get_custom_app_pr_url(&self, id: &str) -> AppResult<String> {
        super::catalog_custom::get_custom_app_pr_url(&self.state, id.to_string())
    }

    pub fn get_custom_app_pr_payload(&self, id: &str) -> AppResult<String> {
        super::catalog_custom::get_custom_app_pr_payload(&self.state, id.to_string())
    }

    pub fn get_license_allowlist(&self) -> LicenseAllowlist {
        super::catalog_custom::get_license_allowlist()
    }
}

#[derive(Clone)]
pub struct InstallerFacade {
    pub(crate) state: Arc<AppState>,
}

impl InstallerFacade {
    pub async fn cached_card_actions(
        &self,
        ids: Vec<String>,
    ) -> AppResult<std::collections::HashMap<String, crate::models::ActionAvailability>> {
        super::installer_query::cached_card_actions(self.state.clone(), ids).await
    }

    pub async fn installed_inventory_json(&self) -> AppResult<Option<String>> {
        super::installer_query::installed_inventory_json(&self.state).await
    }

    pub async fn get_installed_apps(&self) -> AppResult<Vec<InstalledApp>> {
        #[cfg(target_os = "linux")]
        if !self.state.db()?.deb_pending_intents()?.is_empty() {
            let state = self.state.clone();
            crate::installer::run_blocking(move || {
                crate::installer::startup::refresh_deb(state.as_ref())
            })
            .await??;
        }
        super::installer_query::get_installed_apps(&self.state).await
    }

    pub async fn install_app(
        &self,
        req: crate::installer::InstallRequest,
    ) -> AppResult<InstalledApp> {
        super::installer_install::install_app(&self.state, req).await
    }

    pub async fn install_app_with_approval(
        &self,
        req: crate::installer::InstallRequest,
        approval: Option<String>,
    ) -> Result<InstalledApp, crate::installer::InstallFailure> {
        super::installer_install::install_app_with_approval(&self.state, req, approval).await
    }

    pub async fn download_asset(
        &self,
        app_id: &str,
        asset_name: Option<&str>,
    ) -> AppResult<DownloadAssetResult> {
        super::installer_download::download_asset(
            &self.state,
            app_id.to_string(),
            asset_name.map(str::to_string),
        )
        .await
    }

    pub async fn install_app_attempt(
        &self,
        req: crate::installer::InstallRequest,
        approval: Option<String>,
        attempt_id: Option<u64>,
    ) -> Result<InstalledApp, crate::installer::InstallFailure> {
        super::installer_install::install_app_attempt(&self.state, req, approval, attempt_id).await
    }

    pub async fn download_asset_attempt(
        &self,
        app_id: &str,
        asset_name: Option<&str>,
        attempt_id: Option<u64>,
    ) -> AppResult<DownloadAssetResult> {
        super::installer_download::download_asset_attempt(
            &self.state,
            app_id.to_string(),
            asset_name.map(str::to_string),
            attempt_id,
        )
        .await
    }

    pub fn cancel_download_attempt(
        &self,
        app_id: &str,
        attempt_id: Option<u64>,
    ) -> AppResult<bool> {
        super::installer_download::cancel_download_attempt(
            &self.state,
            app_id.to_string(),
            attempt_id,
        )
    }

    pub fn cancel_download(&self, app_id: &str) -> AppResult<bool> {
        super::installer_download::cancel_download(&self.state, app_id.to_string())
    }

    pub fn show_file_in_folder(&self, path: &Path) -> AppResult<bool> {
        super::installer_download::show_file_in_folder(path)
    }

    pub fn open_folder(&self, path: &Path) -> AppResult<bool> {
        super::installer_download::open_folder(path)
    }

    pub async fn uninstall_reviewed(
        &self,
        app_id: &str,
        token: Option<String>,
        purge: bool,
    ) -> AppResult<super::UninstallOutcome> {
        super::uninstall_reviewed(&self.state, app_id.to_string(), token, purge).await
    }

    pub fn revoke_review(&self, token: String) -> bool {
        super::revoke_review(&self.state, token)
    }

    pub fn uninstall_history_page(
        &self,
        offset: u32,
        count: u32,
    ) -> AppResult<Vec<super::UninstallHistory>> {
        super::uninstall_history_page(&self.state, offset, count)
    }

    pub fn uninstall_history(&self) -> AppResult<Vec<super::UninstallHistory>> {
        super::uninstall_history(&self.state)
    }
    pub fn open_leftover_directory(&self, token: &str, id: usize) -> AppResult<bool> {
        super::open_leftover_directory(&self.state, token.into(), id)
    }
    pub async fn rescan_leftovers(&self, id: String) -> AppResult<super::UninstallOutcome> {
        super::rescan_leftovers(&self.state, id).await
    }
    pub fn preview_single_file(&self, dir: String, file_name: String) -> AppResult<String> {
        super::preview_single_file(dir, file_name)
    }
    pub async fn preview_file_consent(
        &self,
        app_id: &str,
        action: super::LifecycleAction,
    ) -> AppResult<Option<super::ActionPreview>> {
        super::preview_file_consent(&self.state, app_id.into(), action).await
    }

    pub async fn preview_action(
        &self,
        id: String,
        action: super::LifecycleAction,
    ) -> AppResult<super::ActionPreview> {
        super::preview_action(&self.state, id, action).await
    }
    pub async fn apply_action(&self, token: String) -> AppResult<()> {
        super::apply_action(&self.state, token).await
    }
    pub async fn tool_options(&self, app_id: &str) -> AppResult<super::ToolOptions> {
        super::tool_options(&self.state, app_id.into()).await
    }
    pub async fn launch_terminal(&self, app_id: &str, work_dir: Option<String>) -> AppResult<()> {
        super::launch_terminal(&self.state, app_id.into(), work_dir).await
    }
    pub async fn clean_leftovers(
        &self,
        token: String,
        selected: Vec<usize>,
    ) -> AppResult<super::CleanupReport> {
        super::clean_leftovers(&self.state, token, selected).await
    }

    pub async fn uninstall_app(&self, app_id: &str) -> AppResult<bool> {
        super::installer_uninstall::uninstall_app(&self.state, app_id.to_string()).await
    }

    pub fn unmanage_app(&self, app_id: &str) -> AppResult<bool> {
        super::installer_uninstall::unmanage_app(&self.state, app_id.to_string())
    }

    pub async fn launch_app(&self, app_id: &str) -> AppResult<bool> {
        super::installer_query::launch_app(Arc::clone(&self.state), app_id.to_string()).await
    }

    pub async fn probe_app_version(&self, app_id: &str) -> AppResult<String> {
        super::installer_query::probe_app_version(&self.state, app_id.to_string()).await
    }

    pub async fn set_app_version(&self, app_id: &str, version: &str) -> AppResult<String> {
        super::installer_query::set_app_version(
            &self.state,
            app_id.to_string(),
            version.to_string(),
        )
        .await
    }

    pub fn downloads_snapshot(&self) -> Vec<DownloadTask> {
        self.state.downloads.snapshot()
    }
}

#[derive(Clone)]
pub struct UpdatesFacade {
    pub(crate) state: Arc<AppState>,
}

impl UpdatesFacade {
    pub async fn check_for_updates(&self, force_refresh: bool) -> AppResult<Vec<UpdateItem>> {
        super::updates_check::check_for_updates(&self.state, force_refresh).await
    }

    pub async fn check_inventory_updates(&self, force_refresh: bool) -> AppResult<Vec<UpdateItem>> {
        super::updates_check::check_inventory_updates(&self.state, force_refresh).await
    }

    pub fn get_cached_updates(&self) -> AppResult<Vec<UpdateItem>> {
        super::updates_check::get_cached_updates(&self.state)
    }

    pub fn get_update_rules(&self) -> AppResult<Vec<UpdateRule>> {
        super::updates_rules::get_update_rules(&self.state)
    }

    pub fn set_app_skip_version(&self, app_id: &str, version: Option<&str>) -> AppResult<bool> {
        super::updates_rules::set_app_skip_version(
            &self.state,
            app_id.to_string(),
            version.map(str::to_string),
        )
    }

    pub fn set_app_frozen(&self, app_id: &str, is_frozen: bool) -> AppResult<bool> {
        super::updates_rules::set_app_frozen(&self.state, app_id.to_string(), is_frozen)
    }

    pub fn set_app_hidden(&self, app_id: &str, is_hidden: bool) -> AppResult<bool> {
        super::updates_rules::set_app_hidden(&self.state, app_id.to_string(), is_hidden)
    }
}

#[derive(Clone)]
pub struct ScannerFacade {
    pub(crate) state: Arc<AppState>,
}

impl ScannerFacade {
    pub async fn scan_and_match_local_apps(&self) -> AppResult<Vec<AppMatchResult>> {
        super::scanner::scan_and_match_local_apps(Arc::clone(&self.state)).await
    }

    pub async fn import_matched_apps(&self, apps: Vec<ImportAppRequest>) -> AppResult<usize> {
        super::scanner::import_matched_apps(Arc::clone(&self.state), apps).await
    }

    pub fn list_custom_scan_dirs(&self) -> AppResult<Vec<CustomScanDirEntry>> {
        super::scanner::list_custom_scan_dirs(&self.state)
    }

    pub fn save_custom_scan_dirs(&self, dirs: &[PathBuf]) -> AppResult<Vec<CustomScanDirEntry>> {
        super::scanner::save_custom_scan_dirs_paths(&self.state, dirs)
    }
}

#[derive(Clone)]
pub struct SocialFacade {
    pub(crate) state: Arc<AppState>,
}

impl SocialFacade {
    pub fn get_favorites(&self) -> AppResult<Vec<String>> {
        super::history::get_favorites(&self.state)
    }

    pub fn get_favorite_entries(&self) -> AppResult<Vec<FavoriteEntry>> {
        super::history::get_favorite_entries(&self.state)
    }

    /// 返回是否新增；现有收藏保持原样。
    pub fn add_favorite(&self, app_id: &str) -> AppResult<bool> {
        super::history::add_favorite(&self.state, app_id)
    }

    pub fn toggle_favorite(&self, app_id: &str) -> AppResult<bool> {
        super::history::toggle_favorite(&self.state, app_id.to_string())
    }

    pub fn record_search_query(&self, query: &str) -> AppResult<()> {
        super::history::record_search_query(&self.state, query.to_string())
    }

    pub fn get_search_history(&self) -> AppResult<Vec<String>> {
        super::history::get_search_history(&self.state)
    }

    pub fn clear_search_history(&self) -> AppResult<()> {
        super::history::clear_search_history(&self.state)
    }

    pub fn remove_search_query(&self, query: &str) -> AppResult<()> {
        super::history::remove_search_query(&self.state, query.to_string())
    }

    pub fn record_app_view(&self, app_id: &str) -> AppResult<()> {
        super::history::record_app_view(&self.state, app_id.to_string())
    }

    pub async fn get_recently_viewed_apps(&self) -> AppResult<Vec<RecentlyViewedApp>> {
        super::history::get_recently_viewed_apps(&self.state).await
    }

    pub fn watch_app(&self, app_id: &str) -> AppResult<bool> {
        super::history::watch_app(&self.state, app_id.to_string())
    }

    pub fn unwatch_app(&self, app_id: &str) -> AppResult<bool> {
        super::history::unwatch_app(&self.state, app_id.to_string())
    }

    pub fn get_watched_apps(&self) -> AppResult<Vec<WatchedApp>> {
        super::history::get_watched_apps(&self.state)
    }

    pub fn get_watch_notifications(&self) -> AppResult<Vec<WatchUpdatedPayload>> {
        super::history::get_watch_notifications(&self.state)
    }

    pub async fn check_watched_updates(
        &self,
        force_refresh: bool,
    ) -> AppResult<Vec<WatchUpdatedPayload>> {
        super::updates_check::check_watched_updates(&self.state, force_refresh).await
    }

    pub fn dismiss_watch_notification(&self, app_id: &str) -> AppResult<bool> {
        super::history::dismiss_watch_notification(&self.state, app_id.to_string())
    }

    pub fn dismiss_watch_notification_if_version(
        &self,
        app_id: &str,
        expected_version: &str,
    ) -> AppResult<bool> {
        super::history::dismiss_watch_notification_if_version(
            &self.state,
            app_id.to_string(),
            Some(expected_version),
        )
    }

    pub fn get_dismissed_watch_notifications(&self) -> AppResult<Vec<WatchDismissedEntry>> {
        super::history::get_dismissed_watch_notifications(&self.state)
    }

    pub fn restore_watch_notification(&self, app_id: &str) -> AppResult<bool> {
        super::history::restore_watch_notification(&self.state, app_id.to_string())
    }

    pub fn get_affinity_profile_summary(&self) -> AppResult<AffinityProfileSummary> {
        super::recommend::get_affinity_profile_summary(&self.state)
    }

    pub fn save_interest_seeds(&self, categories: Vec<String>) -> AppResult<()> {
        super::recommend::save_interest_seeds(&self.state, categories)
    }

    pub fn dismiss_featured(
        &self,
        target: &str,
        scope: FeedbackScope,
        app_id: Option<&str>,
    ) -> AppResult<()> {
        super::recommend::dismiss_featured(
            &self.state,
            target.to_string(),
            scope,
            app_id.map(str::to_string),
        )
    }

    pub fn clear_feed_feedback(&self) -> AppResult<usize> {
        super::recommend::clear_feed_feedback(&self.state)
    }

    pub async fn sync_affinity_signals(&self) -> AppResult<usize> {
        super::recommend::sync_affinity_signals(&self.state).await
    }

    pub fn import_user_data(&self, json: &str) -> AppResult<ImportUserDataResult> {
        super::history::import_user_data(&self.state, json.to_string())
    }

    pub fn export_backup_to(&self, path: &Path) -> AppResult<PathBuf> {
        super::history::export_backup_to(&self.state, path)
    }

    pub fn export_raw_backup_to(&self, path: &Path, content: String) -> AppResult<String> {
        super::history::export_backup_file(path, content)
    }
}

#[derive(Clone)]
pub struct ForgeFacade {
    pub(crate) state: Arc<AppState>,
}

impl ForgeFacade {
    pub async fn get_developer_profile(&self, developer: &str) -> AppResult<DeveloperProfile> {
        super::forge::get_developer_profile(&self.state, developer.to_string()).await
    }

    pub async fn list_github_starred(
        &self,
        username: Option<&str>,
        page: Option<u32>,
        per_page: Option<u32>,
        force_refresh: bool,
    ) -> AppResult<StarredPageResult> {
        super::forge::list_github_starred(
            &self.state,
            username.map(str::to_string),
            page,
            per_page,
            force_refresh,
        )
        .await
    }

    pub fn get_starred_feed_cache(
        &self,
        cache_key: &str,
    ) -> AppResult<Option<StarredFeedCacheEntry>> {
        super::forge::get_starred_feed_cache(&self.state, cache_key.to_string())
    }

    pub fn save_starred_feed_cache(
        &self,
        cache_key: &str,
        owner_scope: &str,
        payload_json: &str,
    ) -> AppResult<()> {
        super::forge::save_starred_feed_cache(
            &self.state,
            cache_key.to_string(),
            owner_scope.to_string(),
            payload_json.to_string(),
        )
    }
}

#[derive(Clone)]
pub struct LaunchpadFacade {
    pub(crate) state: Arc<AppState>,
}

impl LaunchpadFacade {
    pub async fn get_launchpad_feed(
        &self,
        force_refresh: bool,
    ) -> AppResult<LaunchpadFeedResponse> {
        super::launchpad::get_launchpad_feed(&self.state, force_refresh).await
    }

    pub async fn sync_launchpad_discussions(
        &self,
        force_refresh: bool,
    ) -> AppResult<Vec<LaunchpadPulseItem>> {
        super::launchpad::sync_launchpad_discussions(&self.state, force_refresh).await
    }

    pub async fn get_launchpad_discussion(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        cursor: Option<&str>,
        force_refresh: bool,
    ) -> AppResult<LaunchpadDiscussionDetail> {
        super::launchpad::get_launchpad_discussion(
            &self.state,
            discussion_repo.to_string(),
            discussion_number,
            cursor.map(str::to_string),
            force_refresh,
        )
        .await
    }

    pub async fn add_launchpad_comment(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        discussion_id: Option<&str>,
        body: &str,
        reply_to_id: Option<&str>,
    ) -> AppResult<LaunchpadDiscussionComment> {
        super::launchpad::add_launchpad_comment(
            &self.state,
            discussion_repo.to_string(),
            discussion_number,
            discussion_id.map(str::to_string),
            body.to_string(),
            reply_to_id.map(str::to_string),
        )
        .await
    }

    pub async fn toggle_launchpad_upvote(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        subject_id: Option<&str>,
        currently_upvoted: bool,
    ) -> AppResult<LaunchpadUpvoteResult> {
        super::launchpad::toggle_launchpad_upvote(
            &self.state,
            discussion_repo.to_string(),
            discussion_number,
            subject_id.map(str::to_string),
            currently_upvoted,
        )
        .await
    }

    pub async fn toggle_launchpad_comment_upvote(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        comment_id: &str,
        currently_upvoted: bool,
    ) -> AppResult<LaunchpadUpvoteResult> {
        super::launchpad::toggle_launchpad_comment_upvote(
            &self.state,
            discussion_repo.to_string(),
            discussion_number,
            comment_id.to_string(),
            currently_upvoted,
        )
        .await
    }

    pub async fn toggle_launchpad_reaction(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        subject_id: &str,
        content: ReactionContent,
        currently_reacted: bool,
    ) -> AppResult<LaunchpadReactionResult> {
        super::launchpad::toggle_launchpad_reaction(
            &self.state,
            discussion_repo.to_string(),
            discussion_number,
            subject_id.to_string(),
            content,
            currently_reacted,
        )
        .await
    }

    pub async fn preflight_launchpad_submission(
        &self,
        repo_url: &str,
        custom_icon_url: Option<&str>,
    ) -> AppResult<LaunchpadPreflightResult> {
        super::launchpad::preflight_launchpad_submission(
            &self.state,
            repo_url.to_string(),
            custom_icon_url.map(str::to_string),
        )
        .await
    }
}

#[derive(Clone)]
pub struct OAuthFacade {
    pub(crate) state: Arc<AppState>,
}

impl OAuthFacade {
    pub async fn oauth_device_start(&self) -> AppResult<DeviceStartResult> {
        super::oauth::oauth_device_start(&self.state).await
    }

    pub async fn oauth_device_poll(&self, device_code: &str) -> AppResult<DevicePollResult> {
        super::oauth::oauth_device_poll(&self.state, device_code.to_string()).await
    }

    pub async fn get_oauth_user(&self) -> AppResult<Option<OAuthUser>> {
        super::oauth::get_oauth_user(&self.state).await
    }

    pub async fn oauth_logout(&self) -> AppResult<bool> {
        super::oauth::oauth_logout(&self.state).await
    }

    pub async fn repository_star(
        &self,
        app_id: &str,
        desired: Option<bool>,
    ) -> AppResult<super::RepositoryStar> {
        super::oauth::repository_star(&self.state, app_id.to_owned(), desired).await
    }

    pub async fn star_app(&self, app_id: &str) -> AppResult<StarRepoOutcome> {
        super::oauth::star_app(&self.state, app_id.to_string()).await
    }

    pub async fn unstar_app(&self, app_id: &str) -> AppResult<bool> {
        super::oauth::unstar_app(&self.state, app_id.to_string()).await
    }

    pub async fn fetch_starred_status(&self, app_id: &str) -> AppResult<bool> {
        super::oauth::fetch_starred_status(&self.state, app_id.to_string()).await
    }

    pub async fn check_github_following(&self, username: &str, is_org: bool) -> AppResult<bool> {
        super::oauth::check_github_following(&self.state, username.to_string(), is_org).await
    }

    pub async fn follow_github_user(&self, username: &str, is_org: bool) -> AppResult<bool> {
        super::oauth::follow_github_user(&self.state, username.to_string(), is_org).await
    }

    pub async fn unfollow_github_user(&self, username: &str, is_org: bool) -> AppResult<bool> {
        super::oauth::unfollow_github_user(&self.state, username.to_string(), is_org).await
    }
}

#[derive(Clone)]
pub struct IconsFacade {
    pub(crate) state: Arc<AppState>,
}

impl IconsFacade {
    pub async fn get_or_fetch_icon(
        &self,
        app_id: Option<&str>,
        remote_url: &str,
    ) -> AppResult<IconHit> {
        crate::icons::get_or_fetch_icon(
            self.state.as_ref(),
            app_id.map(str::to_string),
            remote_url.to_string(),
        )
        .await
    }

    pub async fn cycle_app_icon(&self, app_id: &str) -> AppResult<IconCycleResult> {
        crate::icons::cycle_app_icon(self.state.as_ref(), app_id.to_string()).await
    }

    pub async fn restore_or_fetch_icon_cycle(&self, app_id: &str) -> AppResult<IconCycleResult> {
        crate::icons::restore_or_fetch_icon_cycle(self.state.as_ref(), app_id.to_string()).await
    }
}

#[derive(Clone)]
pub struct TrendsFacade {
    pub(crate) state: Arc<AppState>,
}

impl TrendsFacade {
    pub async fn get_trend_board(
        &self,
        board: TrendBoardId,
        language: Option<&str>,
        category: Option<&str>,
        force_refresh: bool,
    ) -> AppResult<TrendBoardResponse> {
        super::trends_cache::get_trend_board(
            &self.state,
            board,
            language.map(str::to_string),
            category.map(str::to_string),
            force_refresh,
        )
        .await
    }
}

#[derive(Clone)]
pub struct SettingsFacade {
    pub(crate) state: Arc<AppState>,
}

impl SettingsFacade {
    pub fn get_runtime_config(&self) -> RuntimeConfigPayload {
        super::settings::get_runtime_config()
    }

    pub fn get_settings(&self) -> AppResult<HashMap<String, String>> {
        super::settings::get_settings(&self.state)
    }

    pub fn save_setting(&self, key: &str, value: &str) -> AppResult<bool> {
        super::settings::save_setting(&self.state, key.to_string(), value.to_string())
    }

    pub fn ui_prefs_get(&self, key: &str) -> AppResult<Option<String>> {
        super::settings::ui_prefs_get(&self.state, key)
    }

    pub fn ui_prefs_set(&self, key: &str, value: &str) -> AppResult<()> {
        super::settings::ui_prefs_set(&self.state, key, value)
    }
}

#[derive(Clone)]
pub struct NetworkFacade {
    pub(crate) state: Arc<AppState>,
}

impl NetworkFacade {
    pub fn active_mirror(&self) -> AppResult<String> {
        let manager = self.state.mirror.lock().map_err(|e| e.to_string())?;
        Ok(manager
            .active_mirror_prefix()
            .unwrap_or_else(|| "direct".to_owned()))
    }

    pub fn switch_mirror(&self, mirror_id: &str) -> AppResult<bool> {
        super::network::switch_mirror(&self.state, mirror_id.to_string())
    }

    pub async fn test_proxy(&self, proxy_url: Option<&str>) -> AppResult<ProxyTestResult> {
        super::network::test_proxy(proxy_url.map(str::to_string)).await
    }
}

#[derive(Clone)]
pub struct SystemFacade;

impl SystemFacade {
    pub fn handle_deep_link(&self, url: &str) -> AppResult<DeepLinkAction> {
        super::system::handle_deep_link(url.to_string())
    }

    pub fn get_cli_deep_link(&self) -> Option<String> {
        super::system::get_cli_deep_link()
    }

    pub fn open_url(&self, url: &str) -> AppResult<bool> {
        super::system::open_url(url.to_string())
    }
}

#[cfg(test)]
mod facade_tests {
    use crate::db::{UI_PREF_PLATFORM_FILTER, UI_PREF_TRENDS_OPTS};
    use crate::runtime::{BootstrapOptions, CoreRuntime};

    fn test_runtime() -> (tempfile::TempDir, std::sync::Arc<CoreRuntime>) {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        (dir, rt)
    }

    #[tokio::test]
    async fn ui_prefs_roundtrip_and_excluded_from_backup_export() {
        let (dir, rt) = test_runtime();
        let settings = rt.settings();

        // 1. 初始缺失返回 None；非法键/非 JSON 值拒绝。
        assert_eq!(
            settings.ui_prefs_get(UI_PREF_PLATFORM_FILTER).unwrap(),
            None
        );
        assert!(settings.ui_prefs_set("bad_key", "{}").is_err());
        assert!(settings.ui_prefs_set("ui.only_two", "{}").is_err());
        assert!(settings
            .ui_prefs_set(UI_PREF_PLATFORM_FILTER, "not-valid-json")
            .is_err());

        // 2. 写入与覆写往返正常。
        settings
            .ui_prefs_set(UI_PREF_PLATFORM_FILTER, r#"["windows","macos"]"#)
            .unwrap();
        settings
            .ui_prefs_set(UI_PREF_TRENDS_OPTS, r#"{"board":"weekly","lang":"rust"}"#)
            .unwrap();
        assert_eq!(
            settings
                .ui_prefs_get(UI_PREF_PLATFORM_FILTER)
                .unwrap()
                .as_deref(),
            Some(r#"["windows","macos"]"#)
        );
        settings
            .ui_prefs_set(UI_PREF_PLATFORM_FILTER, r#"["linux"]"#)
            .unwrap();
        assert_eq!(
            settings
                .ui_prefs_get(UI_PREF_PLATFORM_FILTER)
                .unwrap()
                .as_deref(),
            Some(r#"["linux"]"#)
        );

        // 3. 写入普通设置与收藏，执行 export_backup_to，断言 ui_prefs 绝不出现在备份 JSON 中。
        settings.save_setting("theme", "dark").unwrap();
        rt.social().toggle_favorite("acme/tool").unwrap();
        let backup_path = dir.path().join("backup.json");
        let written = rt.social().export_backup_to(&backup_path).unwrap();
        assert_eq!(written, backup_path);
        let raw = std::fs::read_to_string(&backup_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["favorites"], serde_json::json!(["acme/tool"]));
        assert_eq!(parsed["settings"]["theme"], "dark");
        assert!(
            !raw.contains(UI_PREF_PLATFORM_FILTER)
                && !raw.contains(UI_PREF_TRENDS_OPTS)
                && !raw.contains("ui_prefs")
                && !raw.contains(r#"["linux"]"#),
            "ui_prefs must never appear in exported backup JSON: {raw}"
        );
    }

    #[tokio::test]
    async fn core_runtime_exposes_all_domain_accessors() {
        let (_dir, rt) = test_runtime();
        let _ = rt.catalog();
        let _ = rt.detail();
        let _ = rt.custom();
        let _ = rt.installer().downloads_snapshot();
        let _ = rt.updates().get_cached_updates().unwrap();
        let _ = rt.scanner().list_custom_scan_dirs().unwrap();
        let _ = rt.social().get_favorites().unwrap();
        let _ = rt.forge();
        let _ = rt.launchpad();
        let _ = rt.oauth();
        let _ = rt.icons();
        let _ = rt.trends();
        let _ = rt.settings().get_runtime_config();
        let _ = rt.network().switch_mirror("direct").unwrap();
        let _ = rt.system().get_cli_deep_link();
    }
}
