//! 共享的领域门面集合（经 [`crate::runtime::CoreRuntime`] 访问）。

#[cfg(yezi_desktop)]
pub use super::client_update::{
    ClientUpdateCheck, ClientUpdateFacade, ClientUpdateOffer, ClientUpdateProgress, InstallOutcome,
    SelfUpdateError,
};
#[cfg(yezi_desktop)]
use super::DownloadAssetResult;
use crate::db::{CustomAppEntry, FeedbackScope};
use crate::github::models::CatalogItem;
use crate::icons::{IconCycleResult, IconHit};
use crate::launchpad::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadFeedResponse,
    LaunchpadPreflightResult, LaunchpadPulseItem, LaunchpadReactionResult, LaunchpadUpvoteResult,
};
use crate::models::{
    AppDetail, AppSummary, DeveloperProfile, DevicePollResult, FavoriteEntry, HydratedRepoCard,
    ReadmeVariantsResponse, SearchListCacheEntry, StarredFeedCacheEntry, StarredPageResult,
    SyncCatalogResult, WatchDismissedEntry, WatchUpdatedPayload, WatchedApp,
};
#[cfg(yezi_desktop)]
use crate::models::{
    DeepLinkAction, DownloadTask, ImportUserDataResult, InstalledApp, SharedUpdateItem, UpdateRule,
};
use crate::oauth::{DeviceStartResult, OAuthUser, StarRepoOutcome};
use crate::recommend::FeaturedPage;
#[cfg(yezi_desktop)]
use crate::scanner::scan_dirs::CustomScanDirEntry;
#[cfg(yezi_desktop)]
use crate::scanner::{AppMatchResult, ImportAppRequest};
use crate::trends::models::{TrendBoardId, TrendBoardResponse};
use crate::{AppResult, AppState, FetchFailure};
use std::collections::HashMap;
#[cfg(yezi_desktop)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

// Pin measured large service futures before passing them by value through
// task-local signals and UI dispatch, as the Rust debug stack is still bounded.
use super::{
    AffinityProfileSummary, FeedPage, LatestWindow, LicenseAllowlist, OnlineSearchResult,
    ProxyTestResult, ReactionContent, RecentlyViewedApp, RuntimeConfigPayload, SimilarAppsResponse,
    TrendEnrichRequest,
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
}

#[derive(Clone)]
pub struct CatalogFacade {
    pub(crate) state: Arc<AppState>,
}

impl CatalogFacade {
    #[cfg(feature = "test-isolated-config")]
    pub fn use_offline_catalog_fixture(&self) -> AppResult<()> {
        let db = self.state.db()?;
        Ok(self.state.catalog.clear_remote_icons_for_test(&db)?)
    }

    pub async fn search_apps(
        &self,
        query: &str,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> AppResult<Vec<AppSummary>> {
        self.state
            .scope(super::catalog_search::search_apps(
                &self.state,
                query.to_string(),
                limit,
                offset,
            ))
            .await
    }

    pub async fn search_apps_online(
        &self,
        query: &str,
        search_id: Option<&str>,
        page: Option<u32>,
        per_page: Option<u32>,
        force_refresh: bool,
    ) -> Result<OnlineSearchResult, FetchFailure> {
        self.state
            .scope(Box::pin(super::catalog_search::search_apps_online(
                &self.state,
                query.to_string(),
                search_id.map(str::to_string),
                page,
                per_page,
                force_refresh,
            )))
            .await
    }

    /// 与 [`Self::enrich_trend_repos`] 相同，另给出每个仓库没有富卡的原因。
    pub async fn enrich_trend_cards(
        &self,
        repos: Vec<TrendEnrichRequest>,
        board: Option<String>,
        force_refresh: bool,
    ) -> AppResult<Vec<super::TrendCardResult>> {
        self.state
            .scope(Box::pin(super::catalog_search::enrich_trend_cards(
                &self.state,
                repos,
                board,
                force_refresh,
            )))
            .await
    }

    pub async fn enrich_trend_repos(
        &self,
        repos: Vec<TrendEnrichRequest>,
        board: Option<String>,
        force_refresh: bool,
    ) -> AppResult<Vec<Option<super::TrendEnrichedCard>>> {
        let rows = self.enrich_trend_cards(repos, board, force_refresh).await?;
        Ok(rows.into_iter().map(Result::ok).collect())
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
        ranked_ids: Option<Vec<String>>,
    ) -> AppResult<FeedPage> {
        super::catalog_feed::get_latest_catalog_apps(
            &self.state,
            window,
            page,
            per_page,
            allowed_ids,
            ranked_ids,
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
        self.state
            .scope(Box::pin(super::catalog_sync::sync_catalog(
                &self.state,
                force,
            )))
            .await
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
        auth_generation: Option<u64>,
    ) -> AppResult<()> {
        super::trends_cache::save_search_list_cache(
            &self.state,
            cache_key.to_string(),
            norm_query.to_string(),
            payload_json.to_string(),
            has_private,
            auth_generation,
        )
    }
}

#[derive(Clone)]
pub struct DetailFacade {
    pub(crate) state: Arc<AppState>,
}

impl DetailFacade {
    /// 只读发布信息。离线读取不会触发网络、安装器或资源下载。
    pub async fn browse_detail(
        &self,
        app_id: &str,
        mode: super::BrowseMode,
    ) -> AppResult<super::BrowseDetail> {
        super::catalog_detail::browse_detail(&self.state, app_id, mode).await
    }

    /// 设备事实来自移动壳。读取失败时不使用当前进程的架构代替。
    pub async fn browse_android_detail(
        &self,
        app_id: &str,
        mode: super::BrowseMode,
        device: Option<super::AndroidDevice>,
    ) -> AppResult<super::BrowseDetail> {
        super::catalog_detail::browse_android_detail(&self.state, app_id, mode, device).await
    }

    /// 列表行可用的动作，与详情页的结论相同，按请求顺序返回。只读本机有效期内的详情，不联网。
    pub async fn cached_actions(
        &self,
        ids: Vec<String>,
        device: Option<super::AndroidDevice>,
    ) -> AppResult<Vec<Option<super::BrowseAction>>> {
        super::catalog_detail::cached_actions(self.state.clone(), ids, device).await
    }

    /// 正文和语言变体。超出 `budget` 时返回本机正文并注明超时。
    pub async fn readme(
        &self,
        app_id: &str,
        mode: super::BrowseMode,
        budget: std::time::Duration,
    ) -> AppResult<super::ReadmePage> {
        super::catalog_detail::read_readme(&self.state, app_id, mode, budget).await
    }

    pub async fn get_app_details(&self, id: &str, force_refresh: bool) -> AppResult<AppDetail> {
        super::catalog_detail::get_app_details(&self.state, id.to_string(), force_refresh).await
    }

    pub async fn get_similar_apps(
        &self,
        query: SimilarAppsQuery,
    ) -> AppResult<SimilarAppsResponse> {
        self.state
            .scope(super::catalog_detail::get_similar_apps(
                &self.state,
                query.app_id,
                query.name,
                query.owner,
                query.category,
                query.description,
                query.description_en,
                query.limit,
            ))
            .await
    }

    /// 按本机已有的项目资料查找相似项目，调用方不必回传资料。
    pub async fn similar_to(&self, app_id: &str) -> AppResult<SimilarAppsResponse> {
        let app_id = super::require_app_id(app_id)?;
        let known = self
            .get_cached_app_details_batch(vec![app_id.clone()])
            .await?
            .pop()
            .flatten();
        let mut query = SimilarAppsQuery::new(app_id);
        if let Some(AppSummary { core, .. }) = known {
            query.name = Some(core.name);
            query.owner = Some(core.owner);
            query.category = Some(core.category);
            query.description = Some(core.description);
            query.description_en = core.description_en;
        }
        self.get_similar_apps(query).await
    }

    pub async fn resolve_collection_apps(
        &self,
        app_ids: Vec<String>,
    ) -> AppResult<Vec<AppSummary>> {
        self.state
            .scope(super::catalog_detail::resolve_collection_apps(
                &self.state,
                app_ids,
            ))
            .await
    }

    pub async fn get_platforms_lite(
        &self,
        id: &str,
        force_refresh: bool,
    ) -> AppResult<crate::models::PlatformsLiteResult> {
        self.state
            .scope(Box::pin(super::catalog_detail::get_platforms_lite(
                &self.state,
                id.to_string(),
                force_refresh,
            )))
            .await
    }

    pub async fn get_platforms_lite_batch(
        &self,
        ids: Vec<String>,
        force_refresh: bool,
    ) -> Vec<super::PlatformLiteBatchItem> {
        super::catalog_detail::get_platforms_lite_batch(&self.state, ids, force_refresh).await
    }

    pub async fn get_cached_app_details_batch(
        &self,
        ids: Vec<String>,
    ) -> AppResult<Vec<Option<AppSummary>>> {
        self.state
            .scope(super::catalog_detail::get_cached_app_details_batch(
                &self.state,
                ids,
            ))
            .await
    }

    pub async fn get_confirmed_icons_batch(
        &self,
        ids: Vec<String>,
    ) -> AppResult<Vec<Option<super::catalog_detail::ConfirmedIcon>>> {
        self.state
            .scope(super::catalog_detail::get_confirmed_icons_batch(
                &self.state,
                ids,
            ))
            .await
    }

    pub async fn get_repo_cards_batch(
        &self,
        ids: Vec<String>,
    ) -> AppResult<Vec<Option<HydratedRepoCard>>> {
        self.state
            .scope(super::catalog_detail::get_repo_cards_batch(
                &self.state,
                ids,
            ))
            .await
    }

    pub async fn get_readme_variants(
        &self,
        app_id: &str,
        force_refresh: bool,
    ) -> AppResult<ReadmeVariantsResponse> {
        self.state
            .scope(Box::pin(super::catalog_detail::get_readme_variants(
                &self.state,
                app_id.to_string(),
                force_refresh,
            )))
            .await
    }

    pub async fn fetch_or_cache_asset(
        &self,
        url: &str,
        app_id: Option<&str>,
    ) -> AppResult<PathBuf> {
        self.state
            .scope(super::catalog_detail::fetch_or_cache_asset(
                &self.state,
                url.to_string(),
                app_id.map(str::to_string),
            ))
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
        self.move_in_to_draft_with(Box::pin(super::catalog_draft::move_in_to_draft(
            &self.state,
            app,
        )))
        .await
    }

    /// 按仓库地址补全信息并保存为草稿。
    pub async fn draft_from_repo(&self, repo: &str) -> AppResult<super::catalog_draft::RepoDraft> {
        self.state
            .scope(super::catalog_draft::draft_from_repo(&self.state, repo))
            .await
    }

    async fn move_in_to_draft_with(
        &self,
        enrich_and_save: impl std::future::Future<Output = AppResult<CustomAppEntry>>,
    ) -> AppResult<CustomAppEntry> {
        self.state.scope(enrich_and_save).await
    }

    pub fn list_custom_apps(&self, include_archived: bool) -> AppResult<Vec<CustomAppEntry>> {
        super::catalog_custom::list_custom_apps(&self.state, include_archived)
    }

    pub fn save_custom_app(&self, item: CatalogItem) -> AppResult<CustomAppEntry> {
        super::catalog_custom::save_custom_app(&self.state, item)
    }

    /// 只在隔离测试中提供回环 Release 服务，不读取进程环境或真实 GitHub。
    #[cfg(feature = "test-isolated-config")]
    pub async fn serve_draft_releases(
        &self,
        source: &str,
        target: &str,
        tag: &str,
    ) -> yezi_net::test_support::TestServer {
        use yezi_net::test_support::{serve, Reply};
        let source = format!("GET /repos/{source}/releases/latest ");
        let target = format!("GET /repos/{target}/releases/latest ");
        let tag = tag.to_string();
        let server = serve(move |request| {
            let version = if request.starts_with(&target) {
                tag.as_str()
            } else if request.starts_with(&source) {
                "v1-source"
            } else {
                return Reply::status("404 Not Found");
            };
            Reply::ok(serde_json::json!({"id":22, "tag_name":version, "assets":[]}).to_string())
        })
        .await;
        self.state.draft_api.set(server.base.clone()).unwrap();
        server
    }

    pub async fn save_editor_draft(
        &self,
        item: CatalogItem,
        intent: super::DraftWrite,
    ) -> AppResult<CustomAppEntry> {
        self.state
            .scope(Box::pin(super::catalog_draft::save_editor_draft(
                &self.state,
                item,
                intent,
                #[cfg(feature = "test-isolated-config")]
                self.state.draft_api.get().map(String::as_str),
                #[cfg(not(feature = "test-isolated-config"))]
                None,
            )))
            .await
    }

    pub fn write_custom_draft(
        &self,
        item: CatalogItem,
        intent: super::DraftWrite,
    ) -> AppResult<CustomAppEntry> {
        super::catalog_custom::write_custom_draft(&self.state, item, intent)
    }

    pub fn delete_custom_app(&self, id: &str, version_token: &str) -> AppResult<bool> {
        super::catalog_custom::delete_custom_app(&self.state, id, version_token)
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

    pub fn validate_custom_draft(
        &self,
        mut item: serde_json::Value,
        strict: bool,
    ) -> AppResult<Vec<super::DraftValidationIssue>> {
        // 校验入口接收未校验的字段，清单解析和写入仍严格反序列化。
        let release = item
            .as_object_mut()
            .and_then(|obj| obj.remove("release_repo"));
        let mut draft: CatalogItem = serde_json::from_value(item)
            .map_err(|e| crate::AppError::invalid_input(e.to_string()))?;
        draft.release_repo = release.map(|v| v.as_str().unwrap_or_default().to_owned());
        Ok(super::catalog_custom::validate_custom_draft(&draft, strict))
    }

    pub fn get_license_allowlist(&self) -> LicenseAllowlist {
        super::catalog_custom::get_license_allowlist()
    }
}

#[derive(Clone)]
#[cfg(yezi_desktop)]
pub struct InstallerFacade {
    pub(crate) state: Arc<AppState>,
}

#[cfg(yezi_desktop)]
impl InstallerFacade {
    pub async fn cached_card_actions(
        &self,
        ids: Vec<String>,
    ) -> AppResult<std::collections::HashMap<String, crate::models::ActionAvailability>> {
        self.state
            .scope(super::installer_query::cached_card_actions(
                self.state.clone(),
                ids,
            ))
            .await
    }

    pub async fn get_installed_apps(&self) -> AppResult<Vec<InstalledApp>> {
        self.state
            .scope(super::installer_query::get_installed_apps(&self.state))
            .await
    }

    // 安装和下载服务已设置实例信号作用域，门面不再重复包装。
    pub async fn install_app(
        &self,
        req: crate::installer::InstallRequest,
    ) -> AppResult<InstalledApp> {
        let worker = self.state.clone();
        self.state
            .durable(async move { super::installer_install::install_app(&worker, req).await })
            .await
    }

    pub async fn install_app_with_approval(
        &self,
        req: crate::installer::InstallRequest,
        approval: Option<String>,
    ) -> Result<InstalledApp, crate::installer::InstallFailure> {
        let worker = self.state.clone();
        self.state
            .durable(async move {
                super::installer_install::install_app_with_approval(&worker, req, approval).await
            })
            .await
    }

    pub async fn download_asset(
        &self,
        app_id: &str,
        asset_name: Option<&str>,
    ) -> AppResult<DownloadAssetResult> {
        self.download_bound(app_id, asset_name, None, None).await
    }

    pub async fn install_app_attempt(
        &self,
        req: crate::installer::InstallRequest,
        approval: Option<String>,
        attempt_id: Option<u64>,
    ) -> Result<InstalledApp, crate::installer::InstallFailure> {
        let worker = self.state.clone();
        self.state
            .durable(async move {
                super::installer_install::install_app_attempt(&worker, req, approval, attempt_id)
                    .await
            })
            .await
    }

    pub async fn download_asset_attempt(
        &self,
        app_id: &str,
        asset_name: Option<&str>,
        attempt_id: Option<u64>,
    ) -> AppResult<DownloadAssetResult> {
        self.download_bound(app_id, asset_name, attempt_id, None)
            .await
    }

    pub async fn download_bound(
        &self,
        app_id: &str,
        asset_name: Option<&str>,
        attempt_id: Option<u64>,
        target: Option<crate::models::SharedReleaseTarget>,
    ) -> AppResult<DownloadAssetResult> {
        let worker = self.state.clone();
        let (id, asset) = (app_id.to_owned(), asset_name.map(str::to_owned));
        self.state
            .durable(async move {
                super::installer_download::download_bound(&worker, id, asset, attempt_id, target)
                    .await
            })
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
        self.state
            .scope(Box::pin(super::uninstall_reviewed(
                &self.state,
                app_id.to_string(),
                token,
                purge,
            )))
            .await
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

    pub fn open_leftover_directory(&self, token: &str, id: usize) -> AppResult<bool> {
        super::open_leftover_directory(&self.state, token.into(), id)
    }
    pub async fn has_kept_backups(&self) -> AppResult<bool> {
        self.state.scope(super::has_kept_backups(&self.state)).await
    }
    pub async fn clear_kept_backups(&self) -> AppResult<super::KeptBackupCleanup> {
        self.state
            .scope(super::clear_kept_backups(&self.state))
            .await
    }
    pub async fn rescan_leftovers(&self, id: String) -> AppResult<super::UninstallOutcome> {
        self.state
            .scope(super::rescan_leftovers(&self.state, id))
            .await
    }
    /// 新装会落到哪个目录；`dir` 为空时用设置里的目录。不写盘。
    pub fn preview_install_dir(
        &self,
        app_id: &str,
        placement: crate::models::InstallPlacement,
        dir: Option<String>,
        asset: &crate::models::InstallLocationAsset,
    ) -> AppResult<Option<crate::models::InstallDirPreview>> {
        super::installer_install::preview_install_dir(&self.state, app_id, placement, dir, asset)
    }
    pub async fn preview_file_consent(
        &self,
        app_id: &str,
        action: super::LifecycleAction,
    ) -> AppResult<Option<super::ActionPreview>> {
        self.state
            .scope(super::preview_file_consent(
                &self.state,
                app_id.into(),
                action,
            ))
            .await
    }

    pub async fn preview_action(
        &self,
        id: String,
        action: super::LifecycleAction,
    ) -> AppResult<super::ActionPreview> {
        self.state
            .scope(super::preview_action(&self.state, id, action))
            .await
    }
    pub async fn apply_action(&self, token: String) -> AppResult<()> {
        self.state
            .scope(super::apply_action(&self.state, token))
            .await
    }
    pub async fn tool_options(&self, app_id: &str) -> AppResult<super::ToolOptions> {
        self.state
            .scope(super::tool_options(&self.state, app_id.into()))
            .await
    }
    pub async fn launch_terminal(&self, app_id: &str, work_dir: Option<String>) -> AppResult<()> {
        self.state
            .scope(super::launch_terminal(&self.state, app_id.into(), work_dir))
            .await
    }
    pub async fn clean_leftovers(
        &self,
        token: String,
        selected: Vec<usize>,
    ) -> AppResult<super::CleanupReport> {
        self.state
            .scope(super::clean_leftovers(&self.state, token, selected))
            .await
    }

    pub async fn uninstall_app(&self, app_id: &str) -> AppResult<bool> {
        let worker = self.state.clone();
        let id = app_id.to_owned();
        self.state
            .durable(async move { super::installer_uninstall::uninstall_app(&worker, id).await })
            .await
    }

    pub fn unmanage_app(&self, app_id: &str) -> AppResult<bool> {
        super::installer_uninstall::unmanage_app(&self.state, app_id.to_string())
    }

    pub async fn launch_app(&self, app_id: &str) -> AppResult<bool> {
        self.state
            .scope(super::installer_query::launch_app(
                Arc::clone(&self.state),
                app_id.to_string(),
            ))
            .await
    }

    pub async fn probe_app_version(&self, app_id: &str) -> AppResult<String> {
        self.state
            .scope(super::installer_query::probe_app_version(
                &self.state,
                app_id.to_string(),
            ))
            .await
    }

    pub async fn set_app_version(&self, app_id: &str, version: &str) -> AppResult<String> {
        self.state
            .scope(super::installer_query::set_app_version(
                &self.state,
                app_id.to_string(),
                version.to_string(),
            ))
            .await
    }

    pub fn downloads_snapshot(&self) -> Vec<DownloadTask> {
        self.state.downloads.snapshot()
    }
}

#[derive(Clone)]
#[cfg(yezi_desktop)]
pub struct UpdatesFacade {
    pub(crate) state: Arc<AppState>,
}

#[cfg(yezi_desktop)]
impl UpdatesFacade {
    pub async fn check_for_updates(
        &self,
        force_refresh: bool,
    ) -> AppResult<super::CheckReport<SharedUpdateItem>> {
        self.state
            .scope(Box::pin(super::updates_check::check_for_updates(
                &self.state,
                force_refresh,
            )))
            .await
    }

    pub async fn check_inventory_updates(
        &self,
        force_refresh: bool,
    ) -> AppResult<super::CheckReport<SharedUpdateItem>> {
        self.state
            .scope(Box::pin(super::updates_check::check_inventory_updates(
                &self.state,
                force_refresh,
            )))
            .await
    }

    pub fn get_cached_updates(&self) -> AppResult<Vec<SharedUpdateItem>> {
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
#[cfg(yezi_desktop)]
pub struct ScannerFacade {
    pub(crate) state: Arc<AppState>,
}

#[cfg(yezi_desktop)]
impl ScannerFacade {
    pub fn list_unavailable_links(&self) -> AppResult<Vec<super::UnavailableLink>> {
        super::scanner::list_unavailable_links(&self.state)
    }

    pub fn forget_unavailable_link(&self, app_id: &str, installation_id: &str) -> AppResult<bool> {
        super::scanner::forget_unavailable_link(&self.state, app_id, installation_id)
    }

    pub async fn scan_and_match_local_apps(&self) -> AppResult<Vec<AppMatchResult>> {
        self.state
            .scope(super::scanner::scan_and_match_local_apps(Arc::clone(
                &self.state,
            )))
            .await
    }

    pub async fn import_matched_apps(&self, apps: Vec<ImportAppRequest>) -> AppResult<usize> {
        self.state
            .scope(super::scanner::import_matched_apps(
                Arc::clone(&self.state),
                apps,
            ))
            .await
    }

    pub fn list_custom_scan_dirs(&self) -> AppResult<Vec<CustomScanDirEntry>> {
        super::scanner::list_custom_scan_dirs(&self.state)
    }

    pub fn save_custom_scan_dirs(
        &self,
        dirs: &[String],
        previous: &[String],
    ) -> AppResult<Vec<CustomScanDirEntry>> {
        super::scanner::save_custom_scan_dirs(&self.state, dirs, previous)
    }
}

#[derive(Clone)]
pub struct SocialFacade {
    pub(crate) state: Arc<AppState>,
}

impl SocialFacade {
    #[cfg(yezi_desktop)]
    pub fn validate_export_file_name(&self, value: &str) -> AppResult<String> {
        Ok(super::history::validate_export_file_name(value)?)
    }

    pub fn get_favorites(&self) -> AppResult<Vec<String>> {
        super::history::get_favorites(&self.state)
    }

    /// 收藏保序读取全部本地概要，不沿用分享合集的条数限制。
    pub async fn favorite_apps(&self) -> AppResult<Vec<AppSummary>> {
        let ids = self.get_favorites()?;
        self.state
            .scope(crate::repositories::card_hydrator::local_apps(
                &self.state,
                &ids,
            ))
            .await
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
        self.state
            .scope(super::history::get_recently_viewed_apps(&self.state))
            .await
    }

    /// 首页展示的最近浏览，已按清空遮罩过滤并截到展示条数。
    pub async fn recent_views(&self) -> AppResult<Vec<RecentlyViewedApp>> {
        self.state
            .scope(super::history::visible_recent_views(&self.state))
            .await
    }

    pub fn open_recent_view(&self, app_id: &str) -> AppResult<()> {
        super::history::open_recent_view(&self.state, app_id)
    }

    pub fn clear_recent_views(&self) -> AppResult<()> {
        super::history::clear_recent_views(&self.state)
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

    #[cfg(yezi_desktop)]
    pub async fn check_watched_updates(
        &self,
        force_refresh: bool,
    ) -> AppResult<super::CheckReport<WatchUpdatedPayload>> {
        self.state
            .scope(Box::pin(super::updates_check::check_watched_updates(
                &self.state,
                force_refresh,
            )))
            .await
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
        self.state
            .scope(Box::pin(super::recommend::sync_affinity_signals(
                &self.state,
            )))
            .await
    }

    #[cfg(yezi_desktop)]
    pub fn import_user_data(&self, json: &str) -> AppResult<ImportUserDataResult> {
        super::history::import_user_data(&self.state, json.to_string())
    }

    #[cfg(yezi_desktop)]
    pub async fn export_backup_to(&self, path: &Path) -> AppResult<super::BackupExport> {
        self.state
            .scope(super::history::export_backup_to(&self.state, path))
            .await
    }
}

#[derive(Clone)]
pub struct ForgeFacade {
    pub(crate) state: Arc<AppState>,
}

impl ForgeFacade {
    pub async fn get_developer_profile(&self, developer: &str) -> AppResult<DeveloperProfile> {
        self.state
            .scope(Box::pin(super::forge::get_developer_profile(
                &self.state,
                developer.to_string(),
            )))
            .await
    }

    pub async fn list_github_starred(
        &self,
        username: Option<&str>,
        page: Option<u32>,
        per_page: Option<u32>,
        force_refresh: bool,
    ) -> AppResult<StarredPageResult> {
        self.state
            .scope(Box::pin(super::forge::list_github_starred(
                &self.state,
                username.map(str::to_string),
                page,
                per_page,
                force_refresh,
            )))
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
    pub fn validate_launchpad_invites(
        &self,
        discord_invite_url: &str,
        qq_group_url: &str,
    ) -> super::launchpad::LaunchpadInviteValidation {
        super::launchpad::validate_launchpad_invites(discord_invite_url, qq_group_url)
    }

    pub fn build_launchpad_issue_url(
        &self,
        base_issue_url: Option<&str>,
        form: &crate::launchpad::submission::LaunchpadSubmitForm,
        target: &crate::launchpad::submission::LaunchpadIssueTarget,
    ) -> AppResult<String> {
        super::launchpad::build_launchpad_issue_url(base_issue_url, form, target)
    }

    pub async fn get_launchpad_feed(
        &self,
        force_refresh: bool,
    ) -> AppResult<LaunchpadFeedResponse> {
        self.state
            .scope(Box::pin(super::launchpad::get_launchpad_feed(
                &self.state,
                force_refresh,
            )))
            .await
    }

    pub async fn sync_launchpad_discussions(
        &self,
        force_refresh: bool,
    ) -> AppResult<Vec<LaunchpadPulseItem>> {
        self.state
            .scope(Box::pin(super::launchpad::sync_launchpad_discussions(
                &self.state,
                force_refresh,
            )))
            .await
    }

    pub async fn get_launchpad_discussion(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        cursor: Option<&str>,
        force_refresh: bool,
    ) -> AppResult<LaunchpadDiscussionDetail> {
        self.state
            .scope(Box::pin(super::launchpad::get_launchpad_discussion(
                &self.state,
                discussion_repo.to_string(),
                discussion_number,
                cursor.map(str::to_string),
                force_refresh,
            )))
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
        self.state
            .scope(Box::pin(super::launchpad::add_launchpad_comment(
                &self.state,
                discussion_repo.to_string(),
                discussion_number,
                discussion_id.map(str::to_string),
                body.to_string(),
                reply_to_id.map(str::to_string),
            )))
            .await
    }

    pub async fn toggle_launchpad_upvote(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        subject_id: Option<&str>,
        currently_upvoted: bool,
    ) -> AppResult<LaunchpadUpvoteResult> {
        self.state
            .scope(super::launchpad::toggle_launchpad_upvote(
                &self.state,
                discussion_repo.to_string(),
                discussion_number,
                subject_id.map(str::to_string),
                currently_upvoted,
            ))
            .await
    }

    pub async fn toggle_launchpad_comment_upvote(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        comment_id: &str,
        currently_upvoted: bool,
    ) -> AppResult<LaunchpadUpvoteResult> {
        self.state
            .scope(super::launchpad::toggle_launchpad_comment_upvote(
                &self.state,
                discussion_repo.to_string(),
                discussion_number,
                comment_id.to_string(),
                currently_upvoted,
            ))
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
        self.state
            .scope(super::launchpad::toggle_launchpad_reaction(
                &self.state,
                discussion_repo.to_string(),
                discussion_number,
                subject_id.to_string(),
                content,
                currently_reacted,
            ))
            .await
    }

    pub async fn preflight_launchpad_submission(
        &self,
        repo_url: &str,
        custom_icon_url: Option<&str>,
    ) -> AppResult<LaunchpadPreflightResult> {
        self.state
            .scope(Box::pin(super::launchpad::preflight_launchpad_submission(
                &self.state,
                repo_url.to_string(),
                custom_icon_url.map(str::to_string),
            )))
            .await
    }
}

#[derive(Clone)]
pub struct OAuthFacade {
    pub(crate) state: Arc<AppState>,
}

impl OAuthFacade {
    pub async fn oauth_device_start(&self) -> AppResult<DeviceStartResult> {
        self.state
            .scope(super::oauth::oauth_device_start(&self.state))
            .await
    }

    pub async fn oauth_device_poll(&self, device_code: &str) -> AppResult<DevicePollResult> {
        self.state
            .scope(super::oauth::oauth_device_poll(
                &self.state,
                device_code.to_string(),
            ))
            .await
    }

    pub async fn get_oauth_user(&self) -> AppResult<Option<OAuthUser>> {
        self.state
            .scope(super::oauth::get_oauth_user(&self.state))
            .await
    }

    pub async fn oauth_logout(&self) -> AppResult<bool> {
        self.state
            .scope(super::oauth::oauth_logout(&self.state))
            .await
    }

    pub async fn repository_star(
        &self,
        app_id: &str,
        desired: Option<bool>,
    ) -> AppResult<super::RepositoryStar> {
        self.state
            .scope(Box::pin(super::oauth::repository_star(
                &self.state,
                app_id.to_owned(),
                desired,
            )))
            .await
    }

    pub async fn star_app(&self, app_id: &str) -> AppResult<StarRepoOutcome> {
        self.state
            .scope(super::oauth::star_app(&self.state, app_id.to_string()))
            .await
    }

    pub async fn unstar_app(&self, app_id: &str) -> AppResult<bool> {
        self.state
            .scope(super::oauth::unstar_app(&self.state, app_id.to_string()))
            .await
    }

    pub async fn fetch_starred_status(&self, app_id: &str) -> AppResult<bool> {
        self.state
            .scope(super::oauth::fetch_starred_status(
                &self.state,
                app_id.to_string(),
            ))
            .await
    }

    pub async fn check_github_following(&self, username: &str, is_org: bool) -> AppResult<bool> {
        self.state
            .scope(super::oauth::check_github_following(
                &self.state,
                username.to_string(),
                is_org,
            ))
            .await
    }

    pub async fn follow_github_user(&self, username: &str, is_org: bool) -> AppResult<bool> {
        self.state
            .scope(super::oauth::follow_github_user(
                &self.state,
                username.to_string(),
                is_org,
            ))
            .await
    }

    pub async fn unfollow_github_user(&self, username: &str, is_org: bool) -> AppResult<bool> {
        self.state
            .scope(super::oauth::unfollow_github_user(
                &self.state,
                username.to_string(),
                is_org,
            ))
            .await
    }
}

#[derive(Clone)]
pub struct IconsFacade {
    pub(crate) state: Arc<AppState>,
}

impl IconsFacade {
    pub fn lane_generation(&self, lane: crate::icons::IconLane) -> u64 {
        self.state.catalog.context.icon_lanes.current(lane)
    }

    pub fn icons_dir(&self) -> PathBuf {
        self.state.icons_dir()
    }
    pub fn cache_dir(&self) -> PathBuf {
        self.state.cache_dir()
    }

    pub async fn get_or_fetch_icon(
        &self,
        app_id: Option<&str>,
        remote_url: &str,
    ) -> AppResult<IconHit> {
        self.get_or_fetch_icon_with(Box::pin(crate::icons::get_or_fetch_icon(
            self.state.as_ref(),
            app_id.map(str::to_string),
            remote_url.to_string(),
        )))
        .await
    }

    async fn get_or_fetch_icon_with(
        &self,
        fetch: impl std::future::Future<Output = AppResult<IconHit>>,
    ) -> AppResult<IconHit> {
        self.state.scope(fetch).await
    }

    pub async fn cycle_app_icon(&self, app_id: &str) -> AppResult<IconCycleResult> {
        self.state
            .scope(crate::icons::cycle_app_icon(
                self.state.as_ref(),
                app_id.to_string(),
            ))
            .await
    }

    /// 本机记录的图标来源，不联网。
    pub fn saved_icon_source(&self, app_id: &str) -> AppResult<Option<IconCycleResult>> {
        crate::icons::saved_icon_source(self.state.as_ref(), app_id)
    }

    pub async fn restore_or_fetch_icon_cycle(&self, app_id: &str) -> AppResult<IconCycleResult> {
        self.state
            .scope(crate::icons::restore_or_fetch_icon_cycle(
                self.state.as_ref(),
                app_id.to_string(),
            ))
            .await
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
        self.state
            .scope(super::trends_cache::get_trend_board(
                &self.state,
                board,
                language.map(str::to_string),
                category.map(str::to_string),
                force_refresh,
            ))
            .await
    }
}

impl TrendsFacade {
    pub async fn card_board(
        &self,
        board: TrendBoardId,
        language: Option<&str>,
        force_refresh: bool,
    ) -> AppResult<super::TrendCardBoard> {
        self.state
            .scope(Box::pin(super::trends_cache::trend_card_board(
                &self.state,
                board,
                language.map(str::to_string),
                force_refresh,
            )))
            .await
    }

    /// 上次选择的榜单。没有记录或无法识别时为周榜。
    pub fn last_board(&self) -> AppResult<TrendBoardId> {
        super::trends_cache::last_trend_board(&self.state)
    }

    pub fn remember_board(&self, board: TrendBoardId) -> AppResult<()> {
        super::trends_cache::remember_trend_board(&self.state, board)
    }
}

#[derive(Clone)]
pub struct SettingsFacade {
    #[cfg(yezi_desktop)]
    pub(crate) window_writes: super::window_writes::WindowWrites,
    pub(crate) state: Arc<AppState>,
}

impl SettingsFacade {
    /// Reserve a settings write before handing it to a shell's blocking pool.
    pub fn admit_write(&self) -> AppResult<crate::runtime::DurableAdmission> {
        self.state
            .signals
            .tasks()
            .admit_durable()
            .ok_or_else(|| crate::AppError::new("runtime is shutting down"))
    }

    pub fn theme_settings(&self) -> AppResult<[Option<String>; 3]> {
        let db = self.state.db()?;
        Ok(["theme", "ui_scale", "font_size"].map(|key| db.get_setting(key).ok().flatten()))
    }

    #[cfg(yezi_desktop)]
    pub fn window_size_inputs(&self) -> (Option<String>, Option<String>) {
        super::settings::load_window_size_settings(&self.state)
    }

    #[cfg(yezi_desktop)]
    pub fn save_window_size(&self, value: &str) -> AppResult<()> {
        self.window_writes.save(&self.state, value)
    }

    #[cfg(yezi_desktop)]
    pub fn flush_window_size(&self) -> AppResult<()> {
        self.window_writes.flush()
    }

    pub fn get_runtime_config(&self) -> RuntimeConfigPayload {
        super::settings::get_runtime_config()
    }

    pub fn get_settings(&self) -> AppResult<HashMap<String, String>> {
        super::settings::get_settings(&self.state)
    }

    pub fn shell_startup_settings(
        &self,
        pref_keys: &[&str],
    ) -> AppResult<super::settings::ShellStartupSettings> {
        super::settings::shell_startup_settings(&self.state, pref_keys)
    }

    pub fn save_setting(&self, key: &str, value: &str) -> AppResult<bool> {
        super::settings::save_setting(&self.state, key.to_string(), value.to_string())
    }

    pub fn save_appearance(&self, key: &str, value: &str) -> AppResult<()> {
        super::settings::validate_appearance(key, value)?;
        self.save_setting(key, value).map(|_| ())
    }

    pub fn ui_prefs_get(&self, key: &str) -> AppResult<Option<String>> {
        super::settings::ui_prefs_get(&self.state, key)
    }

    pub fn ui_prefs_set(&self, key: &str, value: &str) -> AppResult<()> {
        super::settings::ui_prefs_set(&self.state, key, value)
    }

    pub fn migrate_ui_pref(&self, key: &str, value: &str) -> AppResult<String> {
        super::settings::write_ui_pref(&self.state, key, value, true)
    }
}

#[derive(Clone)]
pub struct NetworkFacade {
    pub(crate) state: Arc<AppState>,
}

impl NetworkFacade {
    pub fn update_android_network(&self, facts: super::AndroidNetwork) -> bool {
        self.state.signals.update_android_network(facts)
    }

    pub fn android_session(&self) -> (String, super::AndroidProxyStatus) {
        let (epoch, status) = self.state.signals.android_route();
        let auth = self.state.signals.auth_generation();
        (format!("{epoch}/{auth}"), status)
    }

    pub fn list_host_quotas(&self) -> AppResult<Vec<crate::models::HostQuotaEvent>> {
        let mut failure = None;
        self.state
            .signals
            .quota_snapshot(|| {
                match self
                    .state
                    .db()
                    .map_err(crate::AppError::from)
                    .and_then(|db| db.list_host_quotas().map_err(crate::AppError::from))
                {
                    Ok(rows) => Some(rows),
                    Err(error) => {
                        failure = Some(error);
                        None
                    }
                }
            })
            .ok_or_else(|| {
                failure.unwrap_or_else(|| crate::AppError::new("配额读取期间账号状态已切换"))
            })
    }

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
        self.state
            .scope(super::network::test_proxy(proxy_url.map(str::to_string)))
            .await
    }
}

#[derive(Clone)]
#[cfg(yezi_desktop)]
pub struct SystemFacade;

#[cfg(yezi_desktop)]
impl SystemFacade {
    pub fn expand_env_path(&self, path: &str) -> PathBuf {
        crate::installer::expand_env_path(path)
    }

    pub fn build_collection_deeplink(
        &self,
        title: &str,
        note: Option<&str>,
        app_ids: &[String],
    ) -> crate::deeplink::BuiltCollectionDeepLink {
        crate::deeplink::build_collection_deeplink(title, note, app_ids.iter().map(String::as_str))
    }

    pub fn handle_deep_link(&self, url: &str) -> AppResult<DeepLinkAction> {
        super::system::handle_deep_link(url.to_string())
    }

    pub fn get_cli_deep_link(&self) -> Option<String> {
        super::system::get_cli_deep_link()
    }

    pub fn open_url(&self, url: &str) -> AppResult<bool> {
        super::system::open_url(url.to_string())
    }

    pub fn open_installed_apps_settings(&self) -> AppResult<bool> {
        super::system::open_installed_apps_settings()
    }
}

#[cfg(all(test, yezi_desktop))]
mod facade_tests {
    use crate::db::{UI_PREF_PLATFORM_FILTER, UI_PREF_TRENDS_OPTS};
    use crate::runtime::{BootstrapOptions, CoreRuntime};

    fn test_runtime() -> (tempfile::TempDir, std::sync::Arc<CoreRuntime>) {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        (dir, rt)
    }

    #[tokio::test]
    async fn facade_futures_remain_small_for_shell_dispatch() {
        let (_dir, rt) = test_runtime();
        let installer = rt.installer();
        let download = installer.download_asset_attempt("fixture/editor", None, Some(1));
        let install = installer.install_app_attempt(
            crate::installer::InstallRequest::default(),
            None,
            Some(2),
        );
        fn size_for_argument<F>(_: impl FnOnce(crate::models::AppSummary) -> F) -> usize {
            std::mem::size_of::<F>()
        }
        let custom = rt.custom();
        let detail = rt.detail();
        let trends = rt.trends();
        for (name, bytes) in [
            (
                "trends",
                std::mem::size_of_val(&trends.get_trend_board(
                    super::TrendBoardId::Daily,
                    None,
                    None,
                    false,
                )),
            ),
            ("download", std::mem::size_of_val(&download)),
            ("install", std::mem::size_of_val(&install)),
            (
                "draft",
                size_for_argument(|app| custom.move_in_to_draft(app)),
            ),
            (
                "repo draft",
                std::mem::size_of_val(&custom.draft_from_repo("fixture/editor")),
            ),
            (
                "detail",
                std::mem::size_of_val(&detail.get_app_details("fixture/editor", false)),
            ),
        ] {
            assert!(bytes < 16 * 1024, "{name} facade future uses {bytes} bytes");
        }
    }

    #[tokio::test]
    async fn icon_and_draft_signal_scopes_route_to_separate_instances() {
        use crate::events::{CoreEvent, EventRecorder};
        use std::time::Duration;

        // 不设置进程默认路由，HTTP 桩在异步服务首次挂起之后报告结果。
        let (_a, icons) = test_runtime();
        let (_b, drafts) = test_runtime();
        let mut icon_events = EventRecorder::new(&icons.events);
        let mut draft_events = EventRecorder::new(&drafts.events);
        let icon = icons.icons();
        let draft = drafts.custom();
        let (icon_error, draft_error) = tokio::join!(
            icon.get_or_fetch_icon_with(async {
                tokio::task::yield_now().await;
                assert!(crate::check_auth_expired(401, "icon fixture"));
                Err(crate::AppError::new("unauthorized"))
            }),
            draft.move_in_to_draft_with(async {
                tokio::task::yield_now().await;
                let mut headers = reqwest::header::HeaderMap::new();
                headers.insert("x-ratelimit-remaining", "7".parse().unwrap());
                headers.insert("x-ratelimit-limit", "60".parse().unwrap());
                crate::notify_rate_limit("draft.fixture", &headers);
                Err(crate::AppError::new("rate limited"))
            }),
        );
        assert_eq!(icon_error.err().unwrap().to_string(), "unauthorized");
        assert_eq!(draft_error.err().unwrap().to_string(), "rate limited");
        let timeout = Duration::from_secs(2);
        crate::quota_consistency_tests::assert_github_quota_tombstones(&mut icon_events, timeout)
            .await;
        assert!(matches!(
            icon_events.recv_timeout(timeout).await,
            Some(CoreEvent::OAuthExpired)
        ));
        assert!(matches!(draft_events.recv_timeout(timeout).await,
            Some(CoreEvent::QuotaUpdated(q)) if q.host == "draft.fixture" && q.rate_limit_remaining == Some(7)));
        assert!(icons.network().list_host_quotas().unwrap().is_empty());
        assert!(
            icon_events
                .recv_timeout(Duration::from_millis(250))
                .await
                .is_none(),
            "one live auth transition must not publish a duplicate expiry or quota clear"
        );
        assert_eq!(drafts.network().list_host_quotas().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn window_size_committed_before_close_survives_reopen() {
        let (dir, rt) = test_runtime();
        // A close callback must return while SQLite is occupied.
        let held = rt.state.db().unwrap();
        rt.settings().save_window_size("1200x800").unwrap();
        rt.settings().save_window_size("1400x900").unwrap();
        drop(held);
        rt.settings().flush_window_size().unwrap();
        drop(rt);
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_owned());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let reopened = CoreRuntime::bootstrap(opts).unwrap();
        assert_eq!(
            reopened.settings().window_size_inputs().0.as_deref(),
            Some("1400x900")
        );
    }

    #[tokio::test]
    async fn read_and_write_failures_do_not_report_a_successful_window_save() {
        let (_dir, rt) = test_runtime();
        let db = rt.state.db().unwrap();
        db.exec_write("DROP TABLE user_settings", []).unwrap();
        drop(db);
        assert_eq!(rt.settings().window_size_inputs(), (None, None));
        assert_eq!(rt.settings().theme_settings().unwrap(), [None, None, None]);
        rt.settings().save_window_size("1400x900").unwrap();
        assert!(rt.settings().flush_window_size().is_err());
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
        let written = rt.social().export_backup_to(&backup_path).await.unwrap();
        assert_eq!(written.path, backup_path);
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
