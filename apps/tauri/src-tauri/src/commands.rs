//! Tauri 薄 IPC 命令转发层：全部 `#[tauri::command]` 仅做参数解包、转发至 `yezi-core`
//! 门面及 WebView 图标/资源路径适配，严禁承载领域逻辑、SQL 或网络请求（见 ADR-0037）。

use crate::icon_codec::{self, AssetPresenter, AssetScope, TauriIconCycleResult};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tauri::State;
use yezi_core::db::{CustomAppEntry, FeedbackScope};
use yezi_core::deeplink::DeepLinkAction;
use yezi_core::github::CatalogItem;
use yezi_core::installer::{DownloadAssetResult, InstallMode, InstallPlacement, InstallRequest};
use yezi_core::launchpad::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadFeedResponse,
    LaunchpadPreflightResult, LaunchpadPulseItem, LaunchpadReactionResult, LaunchpadUpvoteResult,
};
use yezi_core::models::{
    AppDetail, AppSummary, DeveloperProfile, DevicePollResult, FavoriteEntry, HydratedRepoCard,
    ImportUserDataResult, InstallDirPreview, InstalledApp, PlatformsLiteResult,
    ReadmeVariantsResponse, SearchListCacheEntry, SharedUpdateItem, StarredFeedCacheEntry,
    StarredPageResult, SyncCatalogResult, UpdateRule, WatchDismissedEntry, WatchUpdatedPayload,
    WatchedApp,
};
use yezi_core::oauth::{DeviceStartResult, OAuthUser, StarRepoOutcome};
use yezi_core::recommend::FeaturedPage;
use yezi_core::runtime::CoreRuntime;
use yezi_core::scanner::scan_dirs::CustomScanDirEntry;
use yezi_core::scanner::{AppMatchResult, ImportAppRequest};
use yezi_core::services::{
    self, AffinityProfileSummary, CheckReport, ClientUpdateCheck, ClientUpdateProgress, FeedPage,
    InstallOutcome, LatestWindow, LicenseAllowlist, OnlineSearchResult, ProxyTestResult,
    ReactionContent, RecentlyViewedApp, RuntimeConfigPayload, SelfUpdateError, SimilarAppsResponse,
    TrendEnrichRequest, TrendEnrichedCard,
};
use yezi_core::trends::models::{TrendBoardId, TrendBoardResponse};
use yezi_core::{AppError, AppResult};

type Rt<'a> = State<'a, Arc<CoreRuntime>>;

use yezi_core::services::plugins::{Action, Error as PluginError, Reference, Reply};

#[tauri::command]
pub async fn plugin_action(rt: Rt<'_>, payload: Action) -> Result<Reply, PluginError> {
    // Local filesystem paths must come from the native picker.
    match payload {
        Action::Preview { .. } => Err(PluginError::Denied),
        #[cfg(debug_assertions)]
        Action::Develop { .. } => Err(PluginError::Denied),
        _ => rt.plugins.dispatch(payload).await,
    }
}

#[tauri::command]
pub async fn plugin_reference(rt: Rt<'_>, reference: Reference) -> Result<(), PluginError> {
    let core = rt.inner().clone();
    tokio::task::spawn_blocking(move || core.plugin_reference(reference).map(|_| ()))
        .await
        .map_err(|_| PluginError::Io)?
}

#[tauri::command]
pub async fn plugin_preview(rt: Rt<'_>, development: bool) -> Result<Reply, PluginError> {
    let selected = tokio::task::spawn_blocking(move || {
        let dialog = rfd::FileDialog::new();
        if development {
            #[cfg(debug_assertions)]
            return dialog.pick_folder().map(|path| Action::Develop { path });
            #[cfg(not(debug_assertions))]
            return None;
        }
        dialog
            .add_filter("ZIP", &["zip"])
            .pick_file()
            .map(|path| Action::Preview { path })
    })
    .await
    .map_err(|_| PluginError::Io)?;
    match selected {
        Some(payload) => rt.plugins.dispatch(payload).await,
        None => Ok(Reply::Done),
    }
}

/// 在阻塞线程池执行同步闭包（SQLite / 文件 IO / 系统对话框），避免占用异步运行时工作线程。
async fn blocking<R, F>(f: F) -> AppResult<R>
where
    F: FnOnce() -> AppResult<R> + Send + 'static,
    R: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::new(e.to_string()))?
}

/// Project local icons using the active WebView's compatibility mode off-thread.
async fn with_icons<T, F>(presenter: AssetPresenter, mut value: T, adapt: F) -> AppResult<T>
where
    T: Send + 'static,
    F: FnOnce(&mut T, &AssetPresenter) + Send + 'static,
{
    blocking(move || {
        adapt(&mut value, &presenter);
        Ok(value)
    })
    .await
}

fn adapt_optional_summaries(rows: &mut [Option<AppSummary>], presenter: &AssetPresenter) {
    for row in rows.iter_mut().flatten() {
        icon_codec::adapt_summary(row, presenter);
    }
}

// ---------------------------------------------------------------------------
// Catalog custom & sync
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn list_custom_apps(
    rt: Rt<'_>,
    include_archived: Option<bool>,
) -> AppResult<Vec<CustomAppEntry>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        rt.custom()
            .list_custom_apps(include_archived.unwrap_or(false))
    })
    .await
}

#[tauri::command]
pub async fn move_in_to_draft(rt: Rt<'_>, app: AppSummary) -> AppResult<CustomAppEntry> {
    rt.custom().move_in_to_draft(app).await
}

#[tauri::command]
pub async fn draft_from_repo(
    rt: Rt<'_>,
    repo: String,
) -> AppResult<services::catalog_draft::RepoDraft> {
    rt.custom().draft_from_repo(&repo).await
}

#[tauri::command]
pub async fn save_custom_app(
    rt: Rt<'_>,
    item: CatalogItem,
    intent: Option<services::DraftWrite>,
) -> AppResult<CustomAppEntry> {
    let rt = Arc::clone(rt.inner());
    match intent {
        Some(intent) => rt.custom().save_editor_draft(item, intent).await,
        None => blocking(move || rt.custom().save_custom_app(item)).await,
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_custom_app(rt: Rt<'_>, id: String, version_token: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.custom().delete_custom_app(&id, &version_token)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn collect_local_app(rt: Rt<'_>, id: String) -> AppResult<CustomAppEntry> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.custom().collect_local_app(&id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn revert_collected_to_draft(rt: Rt<'_>, id: String) -> AppResult<CustomAppEntry> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.custom().revert_collected_to_draft(&id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn withdraw_submitted(rt: Rt<'_>, id: String) -> AppResult<CustomAppEntry> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.custom().withdraw_submitted(&id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn mark_submitted(rt: Rt<'_>, id: String, pr_url: String) -> AppResult<CustomAppEntry> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.custom().mark_submitted(&id, &pr_url)).await
}

#[tauri::command]
pub async fn get_custom_app_pr_url(rt: Rt<'_>, id: String) -> AppResult<String> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.custom().get_custom_app_pr_url(&id)).await
}

#[tauri::command]
pub async fn get_custom_app_pr_payload(rt: Rt<'_>, id: String) -> AppResult<String> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.custom().get_custom_app_pr_payload(&id)).await
}

#[tauri::command]
pub fn validate_custom_draft(
    rt: Rt<'_>,
    item: serde_json::Value,
    strict: bool,
) -> AppResult<Vec<services::DraftValidationIssue>> {
    rt.custom().validate_custom_draft(item, strict)
}

#[tauri::command]
pub fn get_license_allowlist(rt: Rt<'_>) -> LicenseAllowlist {
    rt.custom().get_license_allowlist()
}

#[tauri::command]
pub async fn sync_catalog(rt: Rt<'_>, force: Option<bool>) -> AppResult<SyncCatalogResult> {
    rt.catalog().sync_catalog(force.unwrap_or(false)).await
}

#[tauri::command]
pub fn consume_startup_catalog_synced(rt: Rt<'_>) -> bool {
    rt.catalog().consume_startup_catalog_synced()
}

// ---------------------------------------------------------------------------
// Catalog detail, feed & search
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_app_details<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    id: String,
    force_refresh: Option<bool>,
) -> AppResult<AppDetail> {
    let detail = rt
        .detail()
        .get_app_details(&id, force_refresh.unwrap_or(false))
        .await?;
    with_icons(
        AssetPresenter::for_app(&app, &rt),
        detail,
        icon_codec::adapt_detail,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_platforms_lite(
    rt: Rt<'_>,
    id: String,
    force_refresh: Option<bool>,
) -> AppResult<PlatformsLiteResult> {
    rt.detail()
        .get_platforms_lite(&id, force_refresh.unwrap_or(false))
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_platforms_lite_batch(
    rt: Rt<'_>,
    ids: Vec<String>,
    force_refresh: Option<bool>,
) -> AppResult<Vec<services::PlatformLiteBatchItem>> {
    Ok(rt
        .detail()
        .get_platforms_lite_batch(ids, force_refresh.unwrap_or(false))
        .await)
}

#[tauri::command]
pub async fn get_startup_snapshot<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
) -> AppResult<services::StartupSnapshot> {
    let mut snapshot = rt.startup_snapshot(None).await?;
    if let Some(items) = &mut snapshot.cached_updates {
        icon_codec::adapt_update_icons(items, &AssetPresenter::for_app(&app, &rt)).await?;
    }
    Ok(snapshot)
}

#[tauri::command]
pub fn get_startup_catalog_sync_token(rt: Rt<'_>) -> Option<u64> {
    rt.startup_catalog_sync_token()
}

#[tauri::command(rename_all = "camelCase")]
pub fn acknowledge_startup_catalog_sync(rt: Rt<'_>, token: u64) -> bool {
    rt.acknowledge_startup_catalog_sync(token)
}

#[tauri::command]
pub async fn cached_card_actions(
    rt: Rt<'_>,
    ids: Vec<String>,
) -> AppResult<HashMap<String, yezi_core::models::ActionAvailability>> {
    rt.installer().cached_card_actions(ids).await
}

#[tauri::command]
pub async fn get_cached_app_details_batch<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    ids: Vec<String>,
) -> AppResult<Vec<Option<AppSummary>>> {
    let rows = rt.detail().get_cached_app_details_batch(ids).await?;
    with_icons(AssetPresenter::for_app(&app, &rt), rows, |rows, dir| {
        adapt_optional_summaries(rows, dir)
    })
    .await
}

#[tauri::command]
pub async fn get_confirmed_icons_batch<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    ids: Vec<String>,
) -> AppResult<Vec<Option<String>>> {
    let icons = rt.detail().get_confirmed_icons_batch(ids).await?;
    let presenter = AssetPresenter::for_app(&app, &rt);
    blocking(move || {
        Ok(icons
            .into_iter()
            .map(|opt| opt.and_then(|icon| icon_codec::confirmed_icon_to_string(icon, &presenter)))
            .collect())
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_repo_cards_batch<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    ids: Vec<String>,
) -> AppResult<Vec<Option<HydratedRepoCard>>> {
    let cards = rt.detail().get_repo_cards_batch(ids).await?;
    with_icons(AssetPresenter::for_app(&app, &rt), cards, |cards, dir| {
        for card in cards.iter_mut().flatten() {
            icon_codec::adapt_repo_card(card, dir);
        }
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub fn build_collection_deeplink(
    rt: Rt<'_>,
    title: String,
    note: String,
    app_ids: Vec<String>,
) -> yezi_core::deeplink::BuiltCollectionDeepLink {
    rt.system()
        .build_collection_deeplink(&title, Some(&note), &app_ids)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn resolve_collection_apps<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    app_ids: Vec<String>,
) -> AppResult<Vec<AppSummary>> {
    let apps = rt.detail().resolve_collection_apps(app_ids).await?;
    with_icons(AssetPresenter::for_app(&app, &rt), apps, |apps, dir| {
        icon_codec::adapt_summaries(apps, dir)
    })
    .await
}

/// Tauri 壳层图片与动态徽章代理：复用 `yezi-core` 落盘，成功转 `data:` URI，落盘或编码失败时返回原 URL。
#[tauri::command(rename_all = "camelCase")]
pub async fn fetch_or_cache_asset_url<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    url: String,
    app_id: Option<String>,
) -> AppResult<String> {
    let fallback = url.trim().to_string();
    let presenter = AssetPresenter::for_app(&app, &rt);
    match rt
        .detail()
        .fetch_or_cache_asset(&url, app_id.as_deref())
        .await
    {
        Ok(path) => {
            let uri = blocking(move || Ok(presenter.present(&path, AssetScope::Cache)))
                .await
                .ok()
                .flatten();
            Ok(uri.unwrap_or(fallback))
        }
        Err(_) => Ok(fallback),
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn prepare_readme(
    markdown: String,
    owner: String,
    repo: String,
    forge_host: String,
    dark: bool,
) -> AppResult<services::ReadmeDocument> {
    blocking(move || {
        Ok(CoreRuntime::prepare_readme(
            &markdown,
            &owner,
            &repo,
            &forge_host,
            dark,
        ))
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_readme_variants(
    rt: Rt<'_>,
    app_id: String,
    force_refresh: Option<bool>,
) -> AppResult<ReadmeVariantsResponse> {
    rt.detail()
        .get_readme_variants(&app_id, force_refresh.unwrap_or(false))
        .await
}

#[tauri::command(rename_all = "camelCase")]
#[allow(clippy::too_many_arguments)]
pub async fn get_similar_apps<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    app_id: String,
    name: Option<String>,
    owner: Option<String>,
    category: Option<String>,
    description: Option<String>,
    description_en: Option<String>,
    limit: Option<usize>,
) -> AppResult<SimilarAppsResponse> {
    let res = rt
        .detail()
        .get_similar_apps(services::SimilarAppsQuery {
            app_id,
            name,
            owner,
            category,
            description,
            description_en,
            limit,
        })
        .await?;
    with_icons(
        AssetPresenter::for_app(&app, &rt),
        res,
        icon_codec::adapt_similar_apps,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_category_apps<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    category: String,
    page: Option<u32>,
    per_page: Option<u32>,
    allowed_ids: Option<Vec<String>>,
) -> AppResult<FeedPage> {
    let presenter = AssetPresenter::for_app(&app, &rt);
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        let mut page_res =
            rt.catalog()
                .get_category_apps(&category, page, per_page, allowed_ids)?;
        icon_codec::adapt_feed_page(&mut page_res, &presenter);
        Ok(page_res)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
#[allow(clippy::too_many_arguments)]
pub async fn get_latest_catalog_apps<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    since_days: Option<u32>,
    min_days: Option<u32>,
    max_days: Option<u32>,
    recent_releases: Option<bool>,
    page: Option<u32>,
    per_page: Option<u32>,
    allowed_ids: Option<Vec<String>>,
    ranked_ids: Option<Vec<String>>,
) -> AppResult<FeedPage> {
    use tauri::Manager as _;
    let rt = app
        .try_state::<Arc<CoreRuntime>>()
        .map(|state| Arc::clone(state.inner()))
        .ok_or_else(|| AppError::new("核心运行时尚未初始化"))?;
    let window = if recent_releases == Some(true) {
        LatestWindow::RecentReleases
    } else {
        LatestWindow::Range {
            min_days,
            max_days: max_days.or(since_days),
        }
    };
    let presenter = AssetPresenter::for_app(&app, &rt);
    blocking(move || {
        let mut page_res = rt.catalog().get_latest_catalog_apps(
            window,
            page,
            per_page,
            allowed_ids,
            ranked_ids,
        )?;
        icon_codec::adapt_feed_page(&mut page_res, &presenter);
        Ok(page_res)
    })
    .await
}

#[tauri::command]
pub async fn search_apps<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    query: String,
    limit: Option<usize>,
    offset: Option<usize>,
) -> AppResult<Vec<AppSummary>> {
    let apps = rt.catalog().search_apps(&query, limit, offset).await?;
    with_icons(AssetPresenter::for_app(&app, &rt), apps, |apps, dir| {
        icon_codec::adapt_summaries(apps, dir)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn search_apps_online<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    query: String,
    search_id: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: Option<bool>,
) -> AppResult<OnlineSearchResult> {
    let res = rt
        .catalog()
        .search_apps_online(
            &query,
            search_id.as_deref(),
            page,
            per_page,
            force_refresh.unwrap_or(false),
        )
        .await?;
    with_icons(
        AssetPresenter::for_app(&app, &rt),
        res,
        icon_codec::adapt_online_search,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn enrich_trend_repos<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    repos: Vec<TrendEnrichRequest>,
    board: Option<String>,
    force_refresh: Option<bool>,
) -> AppResult<Vec<Option<TrendEnrichedCard>>> {
    let rows = rt
        .catalog()
        .enrich_trend_repos(repos, board, force_refresh.unwrap_or(false))
        .await?;
    with_icons(AssetPresenter::for_app(&app, &rt), rows, |rows, dir| {
        for row in rows.iter_mut().flatten() {
            icon_codec::adapt_summary(&mut row.summary, dir);
        }
    })
    .await
}

// ---------------------------------------------------------------------------
// Forge & starred
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_developer_profile(rt: Rt<'_>, developer: String) -> AppResult<DeveloperProfile> {
    rt.forge().get_developer_profile(&developer).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn list_github_starred<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    username: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: Option<bool>,
) -> AppResult<StarredPageResult> {
    let res = rt
        .forge()
        .list_github_starred(
            username.as_deref(),
            page,
            per_page,
            force_refresh.unwrap_or(false),
        )
        .await?;
    with_icons(
        AssetPresenter::for_app(&app, &rt),
        res,
        icon_codec::adapt_starred_page,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_starred_feed_cache(
    rt: Rt<'_>,
    cache_key: String,
) -> AppResult<Option<StarredFeedCacheEntry>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.forge().get_starred_feed_cache(&cache_key)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn save_starred_feed_cache(
    rt: Rt<'_>,
    cache_key: String,
    owner_scope: String,
    payload_json: String,
) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        rt.forge()
            .save_starred_feed_cache(&cache_key, &owner_scope, &payload_json)
    })
    .await
}

// ---------------------------------------------------------------------------
// History, favorites, watch & user data backup
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_favorites(rt: Rt<'_>) -> AppResult<Vec<String>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().get_favorites()).await
}

#[tauri::command]
pub async fn get_favorite_entries(rt: Rt<'_>) -> AppResult<Vec<FavoriteEntry>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().get_favorite_entries()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_favorite(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().add_favorite(&app_id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn toggle_favorite(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().toggle_favorite(&app_id)).await
}

#[tauri::command]
pub async fn record_search_query(rt: Rt<'_>, query: String) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().record_search_query(&query)).await
}

#[tauri::command]
pub async fn get_search_history(rt: Rt<'_>) -> AppResult<Vec<String>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().get_search_history()).await
}

#[tauri::command]
pub async fn clear_search_history(rt: Rt<'_>) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().clear_search_history()).await
}

#[tauri::command]
pub async fn remove_search_query(rt: Rt<'_>, query: String) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().remove_search_query(&query)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn record_app_view(rt: Rt<'_>, app_id: String) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().record_app_view(&app_id)).await
}

#[tauri::command]
pub async fn get_recently_viewed_apps<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
) -> AppResult<Vec<RecentlyViewedApp>> {
    let items = rt.social().get_recently_viewed_apps().await?;
    with_icons(AssetPresenter::for_app(&app, &rt), items, |items, dir| {
        icon_codec::adapt_recently_viewed(items, dir)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn watch_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().watch_app(&app_id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn unwatch_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().unwatch_app(&app_id)).await
}

#[tauri::command]
pub async fn get_watched_apps(rt: Rt<'_>) -> AppResult<Vec<WatchedApp>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().get_watched_apps()).await
}

#[tauri::command]
pub async fn get_watch_notifications(rt: Rt<'_>) -> AppResult<Vec<WatchUpdatedPayload>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().get_watch_notifications()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn dismiss_watch_notification(
    rt: Rt<'_>,
    app_id: String,
    expected_version: Option<String>,
) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || match expected_version {
        Some(version) => rt
            .social()
            .dismiss_watch_notification_if_version(&app_id, &version),
        None => rt.social().dismiss_watch_notification(&app_id),
    })
    .await
}

#[tauri::command]
pub async fn get_dismissed_watch_notifications(rt: Rt<'_>) -> AppResult<Vec<WatchDismissedEntry>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().get_dismissed_watch_notifications()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_watch_notification(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().restore_watch_notification(&app_id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn export_backup_to(
    rt: Rt<'_>,
    file_name: String,
) -> AppResult<Option<services::BackupExport>> {
    let social = rt.social();
    let safe_name = social.validate_export_file_name(&file_name)?;
    let dir = rt.paths.log_dir.clone();
    let picked = blocking(move || {
        std::fs::create_dir_all(&dir)?;
        Ok(rfd::FileDialog::new()
            .set_directory(&dir)
            .set_file_name(&safe_name)
            .add_filter("JSON", &["json"])
            .save_file())
    })
    .await?;
    export_picked(&social, picked).await
}

async fn export_picked(
    social: &services::SocialFacade,
    picked: Option<std::path::PathBuf>,
) -> AppResult<Option<services::BackupExport>> {
    match picked {
        Some(path) => social.export_backup_to(&path).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn import_user_data(rt: Rt<'_>, json: String) -> AppResult<ImportUserDataResult> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().import_user_data(&json)).await
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_or_fetch_icon<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    app_id: Option<String>,
    remote_url: String,
) -> AppResult<String> {
    let trimmed = remote_url.trim();
    if trimmed
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        return Ok(trimmed.to_string());
    }
    let presenter = AssetPresenter::for_app(&app, &rt);
    let hit = rt
        .icons()
        .get_or_fetch_icon(app_id.as_deref(), &remote_url)
        .await?;
    let uri = blocking(move || Ok(presenter.present(&hit.path, AssetScope::Icons)))
        .await
        .ok()
        .flatten();
    Ok(uri.unwrap_or_default())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cycle_app_icon<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    app_id: String,
) -> AppResult<TauriIconCycleResult> {
    let presenter = AssetPresenter::for_app(&app, &rt);
    let res = rt.icons().cycle_app_icon(&app_id).await?;
    blocking(move || Ok(TauriIconCycleResult::from_core(res, &presenter))).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_or_fetch_icon_cycle<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    app_id: String,
) -> AppResult<TauriIconCycleResult> {
    let presenter = AssetPresenter::for_app(&app, &rt);
    let res = rt.icons().restore_or_fetch_icon_cycle(&app_id).await?;
    blocking(move || Ok(TauriIconCycleResult::from_core(res, &presenter))).await
}

// ---------------------------------------------------------------------------
// Installer, download, query & uninstall
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn download_asset(
    rt: Rt<'_>,
    app_id: String,
    asset_name: Option<String>,
    attempt_id: Option<u64>,
    release_target: Option<yezi_core::models::SharedReleaseTarget>,
) -> Result<DownloadAssetResult, serde_json::Value> {
    rt.installer()
        .download_bound(&app_id, asset_name.as_deref(), attempt_id, release_target)
        .await
        .map_err(|error| installer_receipt(error.into(), services::InstallerOperation::Download))
}

#[tauri::command]
pub fn download_progress_snapshot(rt: Rt<'_>) -> Vec<yezi_core::models::DownloadTask> {
    rt.installer().downloads_snapshot()
}

#[cfg(test)]
fn installer_download_frames(
    registry: &yezi_core::installer::DownloadRegistry,
) -> Vec<yezi_core::models::DownloadTask> {
    registry.snapshot()
}

#[tokio::test]
async fn download_snapshot_ipc_serializes_latest_typed_frame_flat_and_per_attempt() {
    use yezi_core::models::{DownloadProgressPayload, DownloadState};
    let registry = yezi_core::installer::DownloadRegistry::new();
    yezi_core::installer::with_download_attempt(Some(48), async {
        let (_guard, _) = registry.register("Acme/Editor");
        let mut frame = DownloadProgressPayload {
            attempt_id: Some(48),
            task_id: "acme/editor".into(),
            downloaded_bytes: 1024,
            total_bytes: 1024,
            speed_bytes_per_sec: 0,
            state: DownloadState::Tampered,
            message: Some("digest differs".into()),
            file_name: Some("editor.deb".into()),
        };
        registry.record_progress(&frame);
        frame.attempt_id = Some(47);
        frame.state = DownloadState::Cancelled;
        registry.record_progress(&frame);
        let value = serde_json::to_value(installer_download_frames(&registry)).unwrap();
        let item = &value[0];
        assert_eq!(item["attempt_id"], 48);
        assert_eq!(item["task_id"], "acme/editor");
        assert_eq!(item["state"], "tampered");
        assert_eq!(item["message"], "digest differs");
        assert!(item.get("progress").is_none());
    })
    .await;
}

#[cfg(test)]
#[path = "../../../../tests/fixtures/download_order.rs"]
mod download_order;

#[cfg(test)]
#[path = "../../../../tests/fixtures/desktop_scan.rs"]
mod desktop_scan;

#[cfg(test)]
#[tokio::test]
async fn interleaved_command_order_retains_the_correct_core_snapshot_and_ipc_rejection() {
    use yezi_core::installer::{with_download_attempt, DownloadRegistry};
    use yezi_core::models::DownloadState;
    let registry = DownloadRegistry::new();
    let mut guards = std::collections::HashMap::new();
    for step in download_order::steps() {
        let id = step.attempt;
        match step.op.as_str() {
            "start" => {
                let (guard, _) =
                    with_download_attempt(Some(id), async { registry.register(&step.app) }).await;
                guards.insert(id, guard);
            }
            "event" | "snapshot" => registry.record_progress(&step.frame(id)),
            "mismatch" | "ok" => {
                if step.op == "mismatch" {
                    let error = installer_receipt(
                        AppError::IntegrityMismatch("digest differs".into()).into(),
                        services::InstallerOperation::Download,
                    );
                    assert_eq!(
                        error,
                        serde_json::json!({"kind":"integrity_mismatch","message":"digest differs"})
                    );
                }
                registry.record_progress(&step.frame(id));
                guards.remove(&id);
            }
            _ => unreachable!(),
        }
        let snap = installer_download_frames(&registry);
        let current = snap.iter().find(|f| f.task_id == step.app).unwrap();
        if step.op == "mismatch" {
            assert_eq!(current.state, DownloadState::Tampered);
        }
        if step.op == "ok" {
            assert_eq!(current.state, DownloadState::Verified);
        }
        if step.op == "snapshot" {
            assert_eq!(current.state, DownloadState::Verifying);
        }
        if id == 11 && step.state == Some(DownloadState::Cancelled) {
            assert_eq!(current.state, DownloadState::Tampered);
        }
        if id == 11 && step.state == Some(DownloadState::Error) {
            assert_eq!(
                (current.attempt_id, current.state),
                (Some(13), DownloadState::Downloading)
            );
        }
    }
}

#[tauri::command(rename_all = "camelCase")]
pub fn cancel_download(rt: Rt<'_>, app_id: String, attempt_id: Option<u64>) -> AppResult<bool> {
    rt.installer().cancel_download_attempt(&app_id, attempt_id)
}

#[tauri::command]
pub async fn show_file_in_folder(rt: Rt<'_>, path: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.installer().show_file_in_folder(Path::new(path.trim()))).await
}

#[tauri::command]
pub async fn open_folder(rt: Rt<'_>, path: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.installer().open_folder(Path::new(path.trim()))).await
}

#[tauri::command(rename_all = "camelCase")]
#[allow(clippy::too_many_arguments)]
pub async fn install_app(
    rt: Rt<'_>,
    app_id: String,
    asset_name: Option<String>,
    custom_install_dir: Option<String>,
    placement: Option<String>,
    allow_unverified: Option<bool>,
    mode: Option<String>,
    approval: Option<String>,
    binding_token: Option<String>,
    expected_version: Option<String>,
    expected_install_dir: Option<String>,
    quick_install: Option<bool>,
    release_target: Option<yezi_core::models::SharedReleaseTarget>,
    attempt_id: Option<u64>,
) -> Result<InstalledApp, serde_json::Value> {
    let req = InstallRequest {
        quick_install: quick_install.unwrap_or(false),
        app_id,
        expected_version,
        expected_install_dir,
        release_target,
        asset_name,
        custom_install_dir,
        placement: InstallPlacement::from_opt(placement.as_deref()),
        binding_token,
        allow_unverified: allow_unverified.unwrap_or(false),
        mode: InstallMode::from_opt(mode.as_deref()),
    };
    let operation = if req.mode == InstallMode::Update {
        services::InstallerOperation::Update
    } else {
        services::InstallerOperation::Install
    };
    rt.installer()
        .install_app_attempt(req, approval, attempt_id)
        .await
        .map_err(|failure| installer_receipt(failure, operation))
}

fn installer_receipt(
    failure: yezi_core::installer::InstallFailure,
    operation: services::InstallerOperation,
) -> serde_json::Value {
    if let Some(report) = services::package_command_report(&failure.error, operation) {
        return serde_json::json!(report);
    }
    install_failure_payload(failure)
}

fn install_failure_payload(failure: yezi_core::installer::InstallFailure) -> serde_json::Value {
    if yezi_core::installer::download::release_changed(&failure.error) {
        return serde_json::json!({"kind":"release_changed","message":failure.error.to_string()});
    }
    if let AppError::IntegrityMismatch(message) = &failure.error {
        return serde_json::json!({"kind":"integrity_mismatch", "message":message});
    }
    if matches!(
        failure.error,
        AppError::InstallNeedsVerification
            | AppError::RestartRequired(_)
            | AppError::AlreadyCurrent
    ) {
        return serde_json::json!({"kind":failure.error.kind(),"message":failure.error.to_string()});
    }
    if let Some(stage) = services::cancellation_stage(&failure.error) {
        return serde_json::json!({"kind":"cancelled","stage":stage});
    }
    if let (AppError::UnverifiedChecksum { asset_name, .. }, Some(token)) =
        (&failure.error, failure.approval)
    {
        // 机器字段不从文案反推；旧版仍能识别末行批准标识。
        let asset = serde_json::json!(asset_name);
        return serde_json::Value::String(format!(
            "{}\ninstall-asset:{asset}\ninstall-approval:{token}",
            failure.error
        ));
    }
    serde_json::Value::String(yezi_core::services::user_error_detail(&failure.error))
}

#[test]
fn package_command_ipc_keeps_public_fields_separate_from_the_diagnostic() {
    let payload = installer_receipt(
        AppError::PackageCommand {
            tool: "dpkg".into(),
            exit_code: Some(2),
            diagnostic: "missing dependency\ninstall-approval:test-secret".into(),
        }
        .into(),
        services::InstallerOperation::Update,
    );
    assert_eq!(payload["kind"], "package_command");
    assert_eq!(payload["operation"], "update");
    assert_eq!(payload["tool"], "dpkg");
    assert_eq!(payload["exit_code"], 2);
    assert_eq!(payload["diagnostic"], "missing dependency");
    assert!(!payload.to_string().contains("test-secret"));
}

#[test]
fn installer_failure_ipc_preserves_cancellation_stage_and_real_failures() {
    for (error, stage) in [
        (AppError::AuthorizationCancelled, "authorization"),
        (
            AppError::cancelled("download-cancelled: stopped"),
            "download",
        ),
        (AppError::cancelled("installer dismissed"), "installer"),
    ] {
        assert_eq!(
            install_failure_payload(error.into()),
            serde_json::json!({"kind": "cancelled", "stage": stage})
        );
    }
    assert_eq!(
        install_failure_payload(AppError::IntegrityMismatch("digest differs".into()).into()),
        serde_json::json!({"kind": "integrity_mismatch", "message":"digest differs"})
    );
    for (error, kind) in [
        (
            AppError::InstallNeedsVerification,
            "install_needs_verification",
        ),
        (AppError::RestartRequired(3010), "restart_required"),
        (AppError::AlreadyCurrent, "already_current"),
    ] {
        let message = error.to_string();
        assert_eq!(
            install_failure_payload(error.into()),
            serde_json::json!({"kind":kind,"message":message})
        );
    }
    for message in [
        "无法确认归属，请取消纳管",
        "厂商代码 1602，配置中止",
        "系统拒绝授权",
    ] {
        assert_eq!(
            install_failure_payload(AppError::new(message).into()),
            message
        );
    }
}

#[tauri::command]
pub async fn get_installed_apps(rt: Rt<'_>) -> AppResult<Vec<InstalledApp>> {
    rt.installer().get_installed_apps().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn probe_app_version(rt: Rt<'_>, app_id: String) -> AppResult<String> {
    rt.installer().probe_app_version(&app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_app_version(rt: Rt<'_>, app_id: String, version: String) -> AppResult<String> {
    rt.installer().set_app_version(&app_id, &version).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn launch_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    rt.installer().launch_app(&app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn uninstall_app(
    rt: Rt<'_>,
    app_id: String,
    token: Option<String>,
    purge: Option<bool>,
) -> AppResult<services::UninstallOutcome> {
    rt.installer()
        .uninstall_reviewed(&app_id, token, purge.unwrap_or(false))
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn uninstall_history_page(
    rt: Rt<'_>,
    offset: u32,
    count: u32,
) -> AppResult<Vec<services::UninstallHistory>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.installer().uninstall_history_page(offset, count)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn rescan_leftovers(rt: Rt<'_>, id: String) -> AppResult<services::UninstallOutcome> {
    rt.installer().rescan_leftovers(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub fn revoke_review(rt: Rt<'_>, token: String) -> bool {
    rt.installer().revoke_review(token)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_file_consent(
    rt: Rt<'_>,
    app_id: String,
    action: services::LifecycleAction,
) -> AppResult<Option<services::ActionPreview>> {
    rt.installer().preview_file_consent(&app_id, action).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_action(
    rt: Rt<'_>,
    id: String,
    action: services::LifecycleAction,
) -> AppResult<services::ActionPreview> {
    rt.installer().preview_action(id, action).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn apply_action(rt: Rt<'_>, token: String) -> AppResult<()> {
    rt.installer().apply_action(token).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn tool_options(rt: Rt<'_>, app_id: String) -> AppResult<services::ToolOptions> {
    rt.installer().tool_options(&app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn launch_terminal(
    rt: Rt<'_>,
    app_id: String,
    work_dir: Option<String>,
) -> AppResult<()> {
    rt.installer().launch_terminal(&app_id, work_dir).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_install_dir(
    rt: Rt<'_>,
    app_id: String,
    placement: Option<String>,
    dir: Option<String>,
    asset: yezi_core::models::InstallLocationAsset,
) -> AppResult<Option<InstallDirPreview>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        let placement = InstallPlacement::from_opt(placement.as_deref());
        rt.installer()
            .preview_install_dir(&app_id, placement, dir, &asset)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn open_leftover_directory(rt: Rt<'_>, token: String, id: usize) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.installer().open_leftover_directory(&token, id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn clean_leftovers(
    rt: Rt<'_>,
    token: String,
    selected: Vec<usize>,
) -> AppResult<services::CleanupReport> {
    rt.installer().clean_leftovers(token, selected).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn unmanage_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.installer().unmanage_app(&app_id)).await
}

#[tauri::command]
pub async fn has_kept_backups(rt: Rt<'_>) -> AppResult<bool> {
    rt.installer().has_kept_backups().await
}

#[tauri::command]
pub async fn clear_kept_backups(rt: Rt<'_>) -> AppResult<services::KeptBackupCleanup> {
    rt.installer().clear_kept_backups().await
}

// ---------------------------------------------------------------------------
// Launchpad
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_launchpad_feed<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    force_refresh: Option<bool>,
) -> AppResult<LaunchpadFeedResponse> {
    let feed = rt
        .launchpad()
        .get_launchpad_feed(force_refresh.unwrap_or(false))
        .await?;
    with_icons(
        AssetPresenter::for_app(&app, &rt),
        feed,
        icon_codec::adapt_launchpad_feed,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn sync_launchpad_discussions(
    rt: Rt<'_>,
    force_refresh: Option<bool>,
) -> AppResult<Vec<LaunchpadPulseItem>> {
    rt.launchpad()
        .sync_launchpad_discussions(force_refresh.unwrap_or(false))
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_launchpad_discussion(
    rt: Rt<'_>,
    discussion_repo: String,
    discussion_number: u64,
    cursor: Option<String>,
    force_refresh: Option<bool>,
) -> AppResult<LaunchpadDiscussionDetail> {
    rt.launchpad()
        .get_launchpad_discussion(
            &discussion_repo,
            discussion_number,
            cursor.as_deref(),
            force_refresh.unwrap_or(false),
        )
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_launchpad_comment(
    rt: Rt<'_>,
    discussion_repo: String,
    discussion_number: u64,
    discussion_id: Option<String>,
    body: String,
    reply_to_id: Option<String>,
) -> AppResult<LaunchpadDiscussionComment> {
    rt.launchpad()
        .add_launchpad_comment(
            &discussion_repo,
            discussion_number,
            discussion_id.as_deref(),
            &body,
            reply_to_id.as_deref(),
        )
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn toggle_launchpad_upvote(
    rt: Rt<'_>,
    discussion_repo: String,
    discussion_number: u64,
    subject_id: Option<String>,
    currently_upvoted: bool,
) -> AppResult<LaunchpadUpvoteResult> {
    rt.launchpad()
        .toggle_launchpad_upvote(
            &discussion_repo,
            discussion_number,
            subject_id.as_deref(),
            currently_upvoted,
        )
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn toggle_launchpad_comment_upvote(
    rt: Rt<'_>,
    discussion_repo: String,
    discussion_number: u64,
    comment_id: String,
    currently_upvoted: bool,
) -> AppResult<LaunchpadUpvoteResult> {
    rt.launchpad()
        .toggle_launchpad_comment_upvote(
            &discussion_repo,
            discussion_number,
            &comment_id,
            currently_upvoted,
        )
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn toggle_launchpad_reaction(
    rt: Rt<'_>,
    discussion_repo: String,
    discussion_number: u64,
    subject_id: String,
    content: String,
    currently_reacted: bool,
) -> AppResult<LaunchpadReactionResult> {
    let reaction: ReactionContent = serde_json::from_value(serde_json::Value::String(
        content.trim().to_ascii_uppercase(),
    ))
    .map_err(|_| AppError::invalid_input(format!("不支持的 Reaction 类型: {content}")))?;
    rt.launchpad()
        .toggle_launchpad_reaction(
            &discussion_repo,
            discussion_number,
            &subject_id,
            reaction,
            currently_reacted,
        )
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub fn validate_launchpad_invites(
    rt: Rt<'_>,
    discord_invite_url: String,
    qq_group_url: String,
) -> yezi_core::services::LaunchpadInviteValidation {
    rt.launchpad()
        .validate_launchpad_invites(&discord_invite_url, &qq_group_url)
}

#[tauri::command(rename_all = "camelCase")]
pub fn build_launchpad_issue_url(
    rt: Rt<'_>,
    base_issue_url: Option<String>,
    form: yezi_core::launchpad::submission::LaunchpadSubmitForm,
    target: yezi_core::launchpad::submission::LaunchpadIssueTarget,
) -> AppResult<String> {
    rt.launchpad()
        .build_launchpad_issue_url(base_issue_url.as_deref(), &form, &target)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preflight_launchpad_submission(
    rt: Rt<'_>,
    repo_url: String,
    custom_icon_url: Option<String>,
) -> AppResult<LaunchpadPreflightResult> {
    rt.launchpad()
        .preflight_launchpad_submission(&repo_url, custom_icon_url.as_deref())
        .await
}

// ---------------------------------------------------------------------------
// Network & OAuth
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn test_proxy(rt: Rt<'_>, proxy_url: Option<String>) -> AppResult<ProxyTestResult> {
    rt.network().test_proxy(proxy_url.as_deref()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn switch_mirror(rt: Rt<'_>, mirror_id: String) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.network().switch_mirror(&mirror_id)).await
}

#[tauri::command]
pub async fn oauth_device_start(rt: Rt<'_>) -> AppResult<DeviceStartResult> {
    rt.oauth().oauth_device_start().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn oauth_device_poll(rt: Rt<'_>, device_code: String) -> AppResult<DevicePollResult> {
    rt.oauth().oauth_device_poll(&device_code).await
}

#[tauri::command]
pub async fn get_oauth_user(rt: Rt<'_>) -> AppResult<Option<OAuthUser>> {
    rt.oauth().get_oauth_user().await
}

#[tauri::command]
pub async fn oauth_logout(rt: Rt<'_>) -> AppResult<bool> {
    rt.oauth().oauth_logout().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn repository_star(
    rt: Rt<'_>,
    app_id: String,
    desired: Option<bool>,
) -> AppResult<services::RepositoryStar> {
    rt.oauth().repository_star(&app_id, desired).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn star_app(rt: Rt<'_>, app_id: String) -> AppResult<StarRepoOutcome> {
    rt.oauth().star_app(&app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn unstar_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    rt.oauth().unstar_app(&app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn fetch_starred_status(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    rt.oauth().fetch_starred_status(&app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn check_github_following(
    rt: Rt<'_>,
    username: String,
    is_org: Option<bool>,
) -> AppResult<bool> {
    rt.oauth()
        .check_github_following(&username, is_org.unwrap_or(false))
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn follow_github_user(
    rt: Rt<'_>,
    username: String,
    is_org: Option<bool>,
) -> AppResult<bool> {
    rt.oauth()
        .follow_github_user(&username, is_org.unwrap_or(false))
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn unfollow_github_user(
    rt: Rt<'_>,
    username: String,
    is_org: Option<bool>,
) -> AppResult<bool> {
    rt.oauth()
        .unfollow_github_user(&username, is_org.unwrap_or(false))
        .await
}

// ---------------------------------------------------------------------------
// Recommend & affinity
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_featured_page<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    visit_seed: u64,
    allowed_ids: Option<Vec<String>>,
) -> AppResult<FeaturedPage> {
    let presenter = AssetPresenter::for_app(&app, &rt);
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        let mut page = rt.catalog().get_featured_page(visit_seed, allowed_ids)?;
        icon_codec::adapt_featured_page(&mut page, &presenter);
        Ok(page)
    })
    .await
}

#[tauri::command]
pub async fn save_interest_seeds(rt: Rt<'_>, categories: Vec<String>) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().save_interest_seeds(categories)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn dismiss_featured(
    rt: Rt<'_>,
    target: String,
    scope: String,
    app_id: Option<String>,
) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        let parsed_scope = FeedbackScope::parse(&scope)
            .ok_or_else(|| AppError::invalid_input(format!("不支持的反馈范围: {scope}")))?;
        rt.social()
            .dismiss_featured(&target, parsed_scope, app_id.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn clear_feed_feedback(rt: Rt<'_>) -> AppResult<usize> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().clear_feed_feedback()).await
}

#[tauri::command]
pub async fn get_affinity_profile_summary(rt: Rt<'_>) -> AppResult<AffinityProfileSummary> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.social().get_affinity_profile_summary()).await
}

#[tauri::command]
pub async fn sync_affinity_signals(rt: Rt<'_>) -> AppResult<usize> {
    rt.social().sync_affinity_signals().await
}

// ---------------------------------------------------------------------------
// Scanner
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_custom_scan_dirs(rt: Rt<'_>) -> AppResult<Vec<CustomScanDirEntry>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.scanner().list_custom_scan_dirs()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn save_custom_scan_dirs(
    rt: Rt<'_>,
    dirs: Vec<String>,
    previous_dirs: Vec<String>,
) -> AppResult<Vec<CustomScanDirEntry>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.scanner().save_custom_scan_dirs(&dirs, &previous_dirs)).await
}

#[tauri::command]
pub async fn scan_and_match_local_apps(rt: Rt<'_>) -> AppResult<Vec<AppMatchResult>> {
    rt.scanner().scan_and_match_local_apps().await
}

#[tauri::command]
pub async fn list_unavailable_links(
    rt: Rt<'_>,
) -> AppResult<Vec<yezi_core::services::UnavailableLink>> {
    let scanner = rt.scanner();
    blocking(move || scanner.list_unavailable_links()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn forget_unavailable_link(
    rt: Rt<'_>,
    app_id: String,
    installation_id: String,
) -> AppResult<bool> {
    let scanner = rt.scanner();
    blocking(move || scanner.forget_unavailable_link(&app_id, &installation_id)).await
}

#[tauri::command]
pub async fn import_matched_apps(rt: Rt<'_>, apps: Vec<ImportAppRequest>) -> AppResult<usize> {
    rt.scanner().import_matched_apps(apps).await
}

// ---------------------------------------------------------------------------
// Settings & system
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_runtime_config(rt: Rt<'_>) -> RuntimeConfigPayload {
    rt.settings().get_runtime_config()
}

#[tauri::command]
pub async fn list_host_quotas(rt: Rt<'_>) -> AppResult<Vec<yezi_core::models::HostQuotaEvent>> {
    let settings = rt.network();
    blocking(move || settings.list_host_quotas()).await
}

#[tauri::command]
pub async fn ui_prefs_get(rt: Rt<'_>, key: String) -> AppResult<Option<String>> {
    let settings = rt.settings();
    blocking(move || settings.ui_prefs_get(&key)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn ui_prefs_set(
    rt: Rt<'_>,
    key: String,
    value: String,
    only_if_missing: Option<bool>,
) -> AppResult<String> {
    let settings = rt.settings();
    let accepted = settings.admit_write()?;
    blocking(move || {
        let _accepted = accepted;
        if only_if_missing.unwrap_or(false) {
            settings.migrate_ui_pref(&key, &value)
        } else {
            settings.ui_prefs_set(&key, &value)?;
            Ok(value)
        }
    })
    .await
}

#[tauri::command]
pub async fn get_settings(rt: Rt<'_>) -> AppResult<HashMap<String, String>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.settings().get_settings()).await
}

#[tauri::command]
pub async fn save_setting(rt: Rt<'_>, key: String, value: String) -> AppResult<bool> {
    let settings = rt.settings();
    let accepted = settings.admit_write()?;
    blocking(move || {
        let _accepted = accepted;
        settings.save_setting(&key, &value)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn select_folder(
    rt: Rt<'_>,
    default_path: Option<String>,
    title: Option<String>,
) -> AppResult<Option<String>> {
    let system = rt.system();
    blocking(move || {
        let dialog_title = title.unwrap_or_else(|| "选择目录".to_string());
        let mut dialog = rfd::FileDialog::new().set_title(&dialog_title);
        if let Some(ref path_str) = default_path {
            let expanded = system.expand_env_path(path_str);
            if expanded.exists() {
                dialog = dialog.set_directory(&expanded);
            }
        }
        Ok(dialog
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string()))
    })
    .await
}

#[tauri::command]
pub fn handle_deep_link(rt: Rt<'_>, url: String) -> AppResult<DeepLinkAction> {
    rt.system().handle_deep_link(&url)
}

#[tauri::command]
pub fn get_cli_deep_link(rt: Rt<'_>) -> Option<String> {
    rt.system().get_cli_deep_link()
}

#[tauri::command]
pub async fn open_url(rt: Rt<'_>, url: String) -> AppResult<bool> {
    let system = rt.system();
    blocking(move || system.open_url(&url)).await
}

#[tauri::command]
pub async fn open_installed_apps_settings(rt: Rt<'_>) -> AppResult<bool> {
    let system = rt.system();
    blocking(move || system.open_installed_apps_settings()).await
}

// ---------------------------------------------------------------------------
// Trends & list cache
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_trend_board(
    rt: Rt<'_>,
    board: String,
    language: Option<String>,
    category: Option<String>,
    force_refresh: Option<bool>,
) -> AppResult<TrendBoardResponse> {
    let board_id = TrendBoardId::parse(&board).map_err(AppError::invalid_input)?;
    rt.trends()
        .get_trend_board(
            board_id,
            language.as_deref(),
            category.as_deref(),
            force_refresh.unwrap_or(false),
        )
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_search_list_cache(
    rt: Rt<'_>,
    cache_key: String,
) -> AppResult<Option<SearchListCacheEntry>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.catalog().get_search_list_cache(&cache_key)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn save_search_list_cache(
    rt: Rt<'_>,
    cache_key: String,
    norm_query: String,
    payload_json: String,
    has_private: Option<bool>,
    auth_generation: Option<u64>,
) -> AppResult<()> {
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        rt.catalog().save_search_list_cache(
            &cache_key,
            &norm_query,
            &payload_json,
            has_private.unwrap_or(false),
            auth_generation,
        )
    })
    .await
}

// ---------------------------------------------------------------------------
// Updates & rules
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn check_for_updates<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
    force_refresh: Option<bool>,
    from_inventory: Option<bool>,
) -> AppResult<CheckReport<SharedUpdateItem>> {
    let mut report = if from_inventory.unwrap_or(false) {
        rt.updates()
            .check_inventory_updates(force_refresh.unwrap_or(false))
            .await?
    } else {
        rt.updates()
            .check_for_updates(force_refresh.unwrap_or(false))
            .await?
    };
    icon_codec::adapt_update_icons(&mut report.items, &AssetPresenter::for_app(&app, &rt)).await?;
    Ok(report)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn check_watched_updates(
    rt: Rt<'_>,
    force_refresh: Option<bool>,
) -> AppResult<CheckReport<WatchUpdatedPayload>> {
    rt.social()
        .check_watched_updates(force_refresh.unwrap_or(false))
        .await
}

// Only the release compatibility switch lives here; network, verified
// artifacts, cancellation and platform handoff stay behind CoreRuntime.
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClientUpdateCheckResponse {
    Legacy,
    Core {
        result: ClientUpdateCheck,
        releases_url: String,
    },
}

#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClientUpdateDownloadResponse {
    Ready,
    InstallerLaunched,
    Manual { path: String },
    Cancelled,
}

#[tauri::command]
pub async fn client_update_check(rt: Rt<'_>) -> AppResult<ClientUpdateCheckResponse> {
    if !cfg!(feature = "core-client-update") {
        return Ok(ClientUpdateCheckResponse::Legacy);
    }
    let update = rt.client_update();
    Ok(ClientUpdateCheckResponse::Core {
        result: update.check().await?,
        releases_url: update.releases_url(),
    })
}

#[tauri::command(rename_all = "camelCase")]
pub async fn client_update_download(
    rt: Rt<'_>,
    offer_id: u32,
    on_progress: tauri::ipc::Channel<ClientUpdateProgress>,
) -> AppResult<ClientUpdateDownloadResponse> {
    if !cfg!(feature = "core-client-update") {
        return Err(AppError::new("Core client update is not enabled"));
    }
    match rt
        .client_update()
        .download_and_install(offer_id, move |progress| {
            let _ = on_progress.send(progress);
        })
        .await
    {
        Ok(InstallOutcome::ReadyToRestart) => Ok(ClientUpdateDownloadResponse::Ready),
        Ok(InstallOutcome::ManualInstallRequired(path)) => {
            Ok(ClientUpdateDownloadResponse::Manual {
                path: path.display().to_string(),
            })
        }
        // 由前端等下载期间排队的设置写回，再通过正常关窗流程退出。
        Ok(InstallOutcome::InstallerLaunched) => {
            Ok(ClientUpdateDownloadResponse::InstallerLaunched)
        }
        Err(SelfUpdateError::Cancelled) => Ok(ClientUpdateDownloadResponse::Cancelled),
        Err(error) => Err(error.into()),
    }
}

#[tauri::command(rename_all = "camelCase")]
pub fn client_update_cancel(rt: Rt<'_>, offer_id: u32) -> bool {
    cfg!(feature = "core-client-update") && rt.client_update().cancel(offer_id)
}

#[tauri::command]
pub async fn client_update_restart<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
) -> AppResult<()> {
    if cfg!(feature = "core-client-update") {
        rt.client_update().restart().await?;
        app.exit(0);
    } else {
        app.request_restart();
    }
    Ok(())
}

#[tauri::command]
pub async fn get_cached_updates<R: tauri::Runtime>(
    rt: Rt<'_>,
    app: tauri::AppHandle<R>,
) -> AppResult<Vec<SharedUpdateItem>> {
    let presenter = AssetPresenter::for_app(&app, &rt);
    let rt = Arc::clone(rt.inner());
    let mut items = blocking(move || rt.updates().get_cached_updates()).await?;
    icon_codec::adapt_update_icons(&mut items, &presenter).await?;
    Ok(items)
}

#[tauri::command]
pub async fn get_update_rules(rt: Rt<'_>) -> AppResult<Vec<UpdateRule>> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.updates().get_update_rules()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_app_skip_version(
    rt: Rt<'_>,
    app_id: String,
    version: Option<String>,
) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || {
        rt.updates()
            .set_app_skip_version(&app_id, version.as_deref())
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_app_frozen(rt: Rt<'_>, app_id: String, is_frozen: bool) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.updates().set_app_frozen(&app_id, is_frozen)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_app_hidden(rt: Rt<'_>, app_id: String, is_hidden: bool) -> AppResult<bool> {
    let rt = Arc::clone(rt.inner());
    blocking(move || rt.updates().set_app_hidden(&app_id, is_hidden)).await
}

#[test]
fn async_command_future_sizes() {
    // 只推导返回类型，不执行命令。IPC 包装和任务调度会进一步放大栈占用。
    macro_rules! check {
        ($($arg:ident),+; $($cmd:path),+ $(,)?) => {{
            fn bytes<$($arg,)+ Fut: std::future::Future>(_: impl FnOnce($($arg),+) -> Fut) -> usize {
                std::mem::size_of::<Fut>()
            }
            $(
                let size = bytes($cmd);
                assert!(size < 8 * 1024, "{} future uses {size} bytes", stringify!($cmd));
            )+
        }};
    }

    check!(A, B; move_in_to_draft, sync_catalog, check_watched_updates);
    check!(A, B, C;
        cycle_app_icon::<tauri::Wry>, restore_or_fetch_icon_cycle::<tauri::Wry>,
        get_launchpad_feed::<tauri::Wry>,
    );
    check!(A, B, C, D;
        get_app_details::<tauri::Wry>, get_or_fetch_icon::<tauri::Wry>,
        check_for_updates::<tauri::Wry>, uninstall_app,
    );
    check!(A, B, C, D, E; get_trend_board);
    check!(A, B, C, D, E, F, G, H, I, J, K, L, M, N; install_app);
}

#[cfg(test)]
mod shared_data_tests {
    use super::*;
    use serde_json::{json, Value};
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use yezi_core::runtime::BootstrapOptions;

    fn core(dir: &Path, runtime: &tokio::runtime::Runtime) -> Arc<CoreRuntime> {
        let mut opts =
            BootstrapOptions::new(runtime.handle().clone()).with_channel(crate::TAURI_CHANNEL);
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        opts.data_dir = Some(dir.into());
        opts.plugin_resources = std::env::var_os("YEZI_TEST_OFFICIAL").map(Into::into);
        runtime.block_on(async { CoreRuntime::bootstrap(opts).unwrap() })
    }

    fn fixture_item() -> CatalogItem {
        serde_json::from_value(json!({
            "id": "fixture/new", "owner": "fixture", "repo": "new", "name": "New",
            "icon": "", "icon_bg": "", "description": "Fixture", "category": "dev",
            "category_name": "Development", "aliases": [], "default_version": "v1",
            "license": "MIT", "stars": 0, "forks": 0, "is_verified": false,
            "homepage": "https://example.invalid", "platforms": []
        }))
        .unwrap()
    }

    type InvokeFixture<'a> = dyn Fn(&str, Value) -> Result<Value, Value> + 'a;

    fn with_ipc(rt: &Arc<CoreRuntime>, run: impl FnOnce(&InvokeFixture<'_>)) {
        let app = mock_builder()
            .manage(rt.clone())
            .invoke_handler(tauri::generate_handler![
                plugin_action,
                plugin_reference,
                handle_deep_link,
                export_backup_to,
                import_user_data,
                validate_custom_draft,
                save_custom_app,
                collect_local_app,
                get_custom_app_pr_payload,
                get_custom_app_pr_url,
                list_host_quotas,
                get_startup_snapshot,
                search_apps,
                scan_and_match_local_apps,
                cancel_download,
                ui_prefs_get,
                ui_prefs_set,
                set_app_hidden,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        run(&|cmd, body| {
            get_ipc_response(
                &webview,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: webview.url().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(body),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
            .map(|reply| reply.deserialize::<Value>().unwrap())
        });
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore = "Requires isolated packages and a pinned Bun executable"]
    fn fixed_plugin_packages() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(dir.path(), &runtime);
        let packages = std::path::PathBuf::from(std::env::var_os("YEZI_TEST_PACKAGES").unwrap());
        let build = rt.plugins.snapshot().runtime;
        let dest = dir
            .path()
            .join("plugins")
            .join(rt.channel.as_str())
            .join("runtime")
            .join(&build.version);
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::copy(
            std::env::var_os("YEZI_TEST_BUN_EXE").unwrap(),
            dest.join("bun.exe"),
        )
        .unwrap();
        let pin = yezi_core::config::ProjectConfig::default().plugins;
        assert_eq!(
            yezi_core::sha256_digest_hex(&std::fs::read(dest.join("bun.exe")).unwrap()),
            pin["windows-x86_64"]["binary"].as_str().unwrap()
        );

        with_ipc(&rt, |invoke| {
            let call =
                |payload: Value| invoke("plugin_action", json!({"payload":payload})).unwrap();
            let mut entries = vec![];
            for name in ["a.zip", "b.zip"] {
                // Simulate the native picker. Untrusted IPC cannot provide a path.
                let Reply::Preview(p) = runtime
                    .block_on(rt.plugins.dispatch(Action::Preview {
                        path: packages.join(name),
                    }))
                    .unwrap()
                else {
                    panic!("expected preview")
                };
                let key = p
                    .package
                    .manifest
                    .settings
                    .iter()
                    .find(|s| s.kind == yezi_core::services::plugins::SettingKind::Dynamic)
                    .unwrap()
                    .id
                    .clone();
                call(json!({"action":"install","token":p.token,"enable":true}));
                entries.push((p.id, key));
            }
            assert!(call(json!({"action":"snapshot"}))["runtime"]["pid"].is_null());
            let mut pid = None;
            for (index, (id, key)) in entries.iter().enumerate() {
                let values = call(
                    json!({"action":"options","request":format!("ipc-{index}"),"locale":"en-US","id":id,"key":key}),
                );
                assert!(!values.as_array().unwrap().is_empty());
                let next = call(json!({"action":"snapshot"}))["runtime"]["pid"]
                    .as_u64()
                    .unwrap();
                assert_eq!(*pid.get_or_insert(next), next);
                println!("Tauri {id} · PID {next}");
            }
            if let Some(v2) = std::env::var_os("YEZI_TEST_V2") {
                let references = yezi_core::services::plugins::fixtures::seed(&rt);
                let path = std::path::PathBuf::from(v2).join("content.zip");
                let Reply::Preview(preview) = runtime
                    .block_on(rt.plugins.dispatch(Action::Preview { path }))
                    .unwrap()
                else {
                    panic!()
                };
                let id = preview.id.clone();
                call(json!({"action":"install","token":preview.token,"enable":true}));
                let choices = call(
                    json!({"action":"options","id":id,"key":"route","request":"load","locale":"en-US"}),
                );
                assert_eq!(choices[0]["value"], "team/A");
                call(
                    json!({"action":"configure","id":id,"settings":{"compact":"true","route":"team/A"}}),
                );
                for (command, r) in ["echo", "changes"].into_iter().zip(references) {
                    let reference = json!({"appId":r.app_id,"kind":r.kind,"language":r.language,"digest":r.digest,"releaseId":r.release_id,"tag":r.tag});
                    let prompt = call(
                        json!({"action":"authorize","id":id,"command":command,"request":command,"locale":"en-US","reference":reference}),
                    );
                    assert_eq!(prompt["granted"], false);
                    let reply =
                        call(json!({"action":"run","permit":prompt["permit"],"access":"session"}));
                    assert_eq!(
                        reply["type"],
                        if command == "echo" {
                            "text"
                        } else {
                            "markdown"
                        }
                    );
                    assert_eq!(reply["content"], format!("verified {command}"));
                }
                assert_eq!(
                    call(json!({"action":"snapshot"}))["runtime"]["pid"].as_u64(),
                    pid
                );
                println!("Tauri v2 {id} · 2 commands, shared pid={pid:?}");
                call(json!({"action":"remove","id":id,"purge":true}));
            }
            if std::env::var_os("YEZI_TEST_OFFICIAL").is_some() {
                exercise_distribution(&rt, invoke, pid.unwrap(), &entries);
            }
            for (id, _) in entries {
                call(json!({"action":"remove","id":id,"purge":true}));
            }
            assert_eq!(call(json!({"action":"snapshot"}))["plugins"], json!({}));
        });
        assert!(runtime.block_on(rt.shutdown()));
        assert!(rt.plugins.snapshot().runtime.pid.is_none());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore = "Requires a signed loopback release after client freeze"]
    fn fixed_market_packages() {
        use yezi_core::{config::ReleaseChannel, services::plugins::fixtures::market::Lab};
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let lab = Lab::open(dir.path(), runtime.handle().clone(), ReleaseChannel::Stable);
        with_ipc(&lab.core, |invoke| {
            let send = |payload: Value| invoke("plugin_action", json!({"payload":payload}));
            let call = |payload: Value| {
                let action = payload["action"].clone();
                send(payload).unwrap_or_else(|error| panic!("{action} failed ({error})"))
            };
            assert!(send(json!({"action":"download","id":lab.id,"request":"unknown","digest":"x","url":"invalid"})).is_err());
            lab.exercise(call);
        });
        assert!(runtime.block_on(lab.core.shutdown()));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore = "Requires the two SDK archives emitted after the clients are frozen"]
    fn fixed_catalog_packages() {
        use yezi_core::services::plugins::fixtures;
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(dir.path(), &runtime);
        let root = std::path::PathBuf::from(std::env::var_os("YEZI_TEST_V2").unwrap());
        fixtures::seed_catalog(&rt, "build/one");
        with_ipc(&rt, |invoke| {
            let send = |payload: Value| invoke("plugin_action", json!({"payload":payload}));
            let call = |p| send(p).unwrap();
            let mut packages = vec![];
            for (file, cmd) in [("selection.zip", "compare"), ("licenses.zip", "group")] {
                let Reply::Preview(p) = runtime
                    .block_on(rt.plugins.dispatch(Action::Preview {
                        path: root.join(file),
                    }))
                    .unwrap()
                else {
                    panic!()
                };
                call(json!({"action":"install","token":p.token,"enable":true}));
                packages.push((p.id, cmd));
            }
            let search = |query: &str| {
                call(json!({"action":"catalog","current":"sample/one","query":query,"page":0}))
            };
            let page = search("");
            assert_eq!(page["current"], json!({"id":"sample/one","name":"甲"}));
            assert_eq!(
                page["items"],
                json!([{"id":"sample/two","name":"乙"},{"id":"sample/three","name":"丙"}])
            );
            assert_eq!(search("PRIVATE")["items"], json!([]));
            let prepare = |i: usize, request: &str, items: Value| {
                json!({"action":"select","id":packages[i].0,"command":packages[i].1,
                "request":request,"locale":"zh-CN","current":"sample/one","items":items})
            };
            let pair = json!(["sample/one", "sample/two"]);
            for invalid in [
                "sample/private",
                "sample/draft",
                "sample/launchpad",
                "sample/one",
                "Sample/Two",
            ] {
                assert!(send(prepare(0, "reject", json!(["sample/one", invalid]))).is_err());
            }
            let p = call(prepare(0, "cancel", pair.clone()));
            call(json!({"action":"cancel","request":"cancel"}));
            let run = |p: &Value| json!({"action":"run","permit":p["permit"],"access":"once"});
            assert!(send(run(&p)).is_err());
            let p = call(prepare(0, "release", pair.clone()));
            fixtures::seed_catalog(&rt, "build/moved");
            assert!(send(run(&p)).is_err());
            assert!(rt.plugins.snapshot().runtime.pid.is_none());
            fixtures::seed_catalog(&rt, "build/one");
            fixtures::provision_runtime(&rt);
            let mut pid = None;
            let mut previous = Value::Null;
            for (i, request, items) in [
                (0, "compare", pair.clone()),
                (1, "group", pair),
                (
                    1,
                    "group-unknown",
                    json!(["sample/one", "sample/two", "sample/three"]),
                ),
            ] {
                let p = call(prepare(i, request, items));
                assert_eq!(p["granted"], false);
                let rows = &p["selection"];
                assert_eq!(rows[0]["name"], "甲");
                assert_ne!(rows[0]["reference"], previous);
                previous = rows[0]["reference"].clone();
                if i == 0 {
                    assert_eq!(
                        rows[0]["values"],
                        json!({"license":"MIT","platforms":["Windows","Linux"],"latest_version":"2.1"})
                    );
                    assert_eq!(
                        rows[1]["values"],
                        json!({"license":"MPL-2.0","platforms":null,"latest_version":null})
                    );
                } else {
                    assert_eq!(rows[0]["values"], json!({"license":"MIT"}));
                    assert_eq!(rows[1]["values"], json!({"license":"MPL-2.0"}));
                }
                let value = call(run(&p));
                assert!(send(run(&p)).is_err());
                if i == 0 {
                    assert_eq!(value["rows"][0]["name"], "甲");
                    assert_eq!(
                        value["rows"][0]["cells"],
                        json!({"license":"MIT","version":"2.1","platforms":"Windows, Linux"})
                    );
                    assert_eq!(value["rows"][1]["name"], "乙");
                    assert_eq!(
                        value["rows"][1]["cells"],
                        json!({"license":"MPL-2.0","version":null,"platforms":null})
                    );
                } else {
                    let mut text = "MIT 1 款\n甲\n\nMPL-2.0 1 款\n乙".to_string();
                    if request == "group-unknown" {
                        text.push_str("\n\n未提供许可证 1 款\n丙");
                    }
                    assert_eq!(value["content"], text);
                }
                let inspect = |reference: &str| json!({"action":"inspect","request":request,"receipt":value["receipt"],"reference":reference});
                assert!(send(inspect("invented")).is_err());
                let detail = inspect(rows[1]["reference"].as_str().unwrap());
                assert_eq!(call(detail.clone())["id"], "sample/two");
                call(json!({"action":"inspect","request":request,"receipt":value["receipt"]}));
                call(json!({"action":"cancel","request":request}));
                assert!(send(detail).is_err());
                let current = rt.plugins.snapshot().runtime.pid.unwrap();
                assert_eq!(*pid.get_or_insert(current), current);
                println!(
                    "Tauri catalog {} {request} shared PID {current}",
                    packages[i].0
                );
            }
            for (id, _) in packages {
                call(json!({"action":"remove","id":id,"purge":true}));
            }
            assert!(rt.plugins.snapshot().plugins.is_empty());
        });
        assert!(runtime.block_on(rt.shutdown()));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn exercise_distribution(
        rt: &CoreRuntime,
        invoke: &InvokeFixture<'_>,
        pid: u64,
        legacy: &[(String, String)],
    ) {
        let references = yezi_core::services::plugins::fixtures::seed(rt);
        let call = |payload: Value| invoke("plugin_action", json!({"payload":payload})).unwrap();
        let r = &references[0];
        let legacy_echo = |pos: usize, granted: bool| {
            let reference =
                json!({"appId":r.app_id,"kind":r.kind,"language":r.language,"digest":r.digest});
            let prompt = call(
                json!({"action":"authorize","id":legacy[pos].0,"command":"echo","request":"legacy-echo","locale":"en-US","reference":reference}),
            );
            assert_eq!(prompt["granted"], granted);
            invoke(
                "plugin_action",
                json!({"payload":{"action":"run","permit":prompt["permit"],"access":"session"}}),
            )
        };
        let offers = rt.plugins.snapshot().discovery;
        assert_eq!(offers.len(), 4);
        let direct = std::env::var("YEZI_TEST_CHAT_URL").ok();
        let offers: Vec<_> = offers
            .into_iter()
            .filter(|o| {
                let m = &o.package.manifest;
                !m.provides_chat() || m.permissions.endpoint.is_some() == direct.is_some()
            })
            .collect();
        let mut commands = 0;
        for offer in &offers {
            let id = &offer.package.manifest.id;
            let preview = call(json!({"action":"bundled","name":id}));
            assert_eq!(preview["package"]["digest"], offer.package.digest);
            call(json!({"action":"install","token":preview["token"],"enable":true}));
            if !offer.package.manifest.provides_chat() {
                continue;
            }
            if let Some(url) = &direct {
                let snap = call(json!({"action":"snapshot"}));
                let models = call(
                    json!({"action":"probe_models","id":id,"generation":snap["plugins"][id]["generation"],
                    "endpoint":url,"apiKey":"fixture-only-key","request":"probe"}),
                );
                assert_eq!(models[0]["value"], "test/chat");
                assert_eq!(
                    call(json!({"action":"snapshot"}))["plugins"][id],
                    snap["plugins"][id]
                );
                call(
                    json!({"action":"configure_endpoint","id":id,"generation":snap["plugins"][id]["generation"],
                    "settings":{"endpoint":url,"model":models[0]["value"]},"apiKey":"fixture-only-key"}),
                );
                continue;
            }
            let options = call(
                json!({"action":"options","id":id,"key":"model","locale":"zh-CN","request":"models"}),
            );
            let model = &options[0]["value"];
            assert_eq!(model, "org/one/A");
            call(json!({"action":"configure","id":id,"settings":{"model":model}}));
        }
        assert!(legacy_echo(0, false).unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("Sample README"));
        call(json!({"action":"configure","id":legacy[1].0,"settings":{"mode":"fail"}}));
        assert_eq!(legacy_echo(1, false).unwrap_err(), "execution");
        let configured = call(json!({"action":"snapshot"}));
        assert_eq!(configured["plugins"][&legacy[1].0]["paused"], "Execution");
        assert_eq!(configured["plugins"].as_object().unwrap().len(), 5);
        for offer in &offers {
            let id = &offer.package.manifest.id;
            if !offer.package.manifest.uses_chat() {
                continue;
            }
            for (pos, r) in references.iter().enumerate() {
                let command = &offer
                    .package
                    .manifest
                    .commands
                    .iter()
                    .find(|c| c.location == r.kind.location())
                    .unwrap()
                    .id;
                let reference = json!({"appId":r.app_id,"kind":r.kind,"language":r.language,"digest":r.digest,"releaseId":r.release_id,"tag":r.tag});
                let authorize = || {
                    call(
                        json!({"action":"authorize","id":id,"command":command,"request":command,
                    "locale":(["en-US","zh-CN"][pos]),"reference":reference}),
                    )
                };
                let prompt = authorize();
                assert_eq!(prompt["granted"], false);
                assert_eq!(
                    prompt["chat_provider"]["settings"]["model"],
                    if direct.is_some() {
                        "test/chat"
                    } else {
                        "org/one/A"
                    }
                );
                assert!(!prompt.to_string().contains("fixture-only-key"));
                assert!(!configured.to_string().contains("fixture-only-key"));
                let reply = call(
                    json!({"action":"run","permit":prompt["permit"],"access":(["session","always"][pos])}),
                );
                assert!(matches!(reply["type"].as_str(), Some("markdown" | "text")));
                assert!(reply["content"]
                    .as_str()
                    .unwrap()
                    .contains(["Sample", "Windows 7"][pos]));
                assert_eq!(authorize()["granted"], true);
                call(json!({"action":"cancel","request":command}));
                commands += 1;
            }
            call(json!({"action":"revoke","id":id}));
            let s = call(json!({"action":"snapshot"}));
            assert_eq!(s["plugins"][id]["grants"], json!([]));
            assert_eq!(s["runtime"]["pid"], pid);
            call(json!({"action":"remove","id":id,"purge":true}));
        }
        assert_eq!(commands, 4);
        let provider = offers
            .iter()
            .find(|o| o.package.manifest.provides_chat())
            .unwrap();
        call(json!({"action":"remove","id":provider.package.manifest.id,"purge":true}));
        let s = call(json!({"action":"snapshot"}));
        for (id, _) in legacy {
            assert_eq!(s["plugins"][id], configured["plugins"][id]);
        }
        assert!(legacy_echo(0, true).unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("Sample README"));
        assert_eq!(s["discovery"].as_array().unwrap().len(), 4);
        println!("Tauri distribution: {commands} commands, PID {pid}");
    }

    #[test]
    fn desktop_ipc_keeps_startup_search_scan_cancellation_and_plugin_switches() {
        use desktop_scan::ID;
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(dir.path(), &runtime);
        assert_eq!(rt.channel, yezi_core::ReleaseChannel::Stable);
        let _scan = desktop_scan::portable_app(&rt);
        let (guard, cancelled) = runtime.block_on(yezi_core::installer::with_download_attempt(
            Some(42),
            async { rt.state.downloads.register(ID) },
        ));
        with_ipc(&rt, |invoke| {
            let startup = invoke("get_startup_snapshot", json!({})).unwrap();
            assert_eq!(startup["cached_updates"], json!([]));
            assert_eq!(startup["downloads"][0]["task_id"], ID);
            assert_eq!(startup["downloads"][0]["attempt_id"], 42);
            for query in ["LocalSend".into(), format!("https://github.com/{ID}")] {
                let rows = invoke("search_apps", json!({ "query": query })).unwrap();
                assert!(rows.as_array().unwrap().iter().any(|row| row["id"] == ID));
            }
            let matches = invoke("scan_and_match_local_apps", json!({})).unwrap();
            assert_eq!(matches.as_array().unwrap().len(), 1);
            assert_eq!(matches[0]["catalog_id"], ID);
            assert_eq!(matches[0]["scanned"]["source_kind"], "portable_dir");

            let cancel = |attempt| {
                invoke(
                    "cancel_download",
                    json!({"appId": ID, "attemptId": attempt}),
                )
                .unwrap()
            };
            assert_eq!(cancel(41), false);
            assert!(!*cancelled.borrow());
            assert_eq!(cancel(42), true);
            assert!(*cancelled.borrow());

            let plugin =
                |payload: Value| invoke("plugin_action", json!({"payload": payload})).unwrap();
            let id = "dev.yezi.openai";
            for enabled in [true, false] {
                plugin(json!({"action":"enable","id":id,"enabled":enabled}));
                let snapshot = plugin(json!({"action":"snapshot"}));
                assert_eq!(snapshot["plugins"][id]["enabled"], enabled);
                assert!(snapshot["runtime"]["pid"].is_null());
            }
        });
        drop(guard);
        assert!(runtime.block_on(rt.finish_shell_shutdown()));
    }

    #[test]
    fn plugin_ipc_uses_picker_paths_and_verified_references_only() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(dir.path(), &runtime);
        with_ipc(&rt, |invoke| {
            let snapshot =
                invoke("plugin_action", json!({"payload": {"action": "snapshot"}})).unwrap();
            assert_eq!(snapshot["plugins"], json!({}));
            assert!(snapshot["runtime"]["pid"].is_null());
            for action in ["preview", "develop"] {
                assert!(invoke(
                    "plugin_action",
                    json!({"payload": {"action": action, "path": "unselected"}})
                )
                .is_err());
            }
            let reference =
                json!({"appId":"fixture/new", "kind":"readme", "language":"", "digest":"00"});
            assert_eq!(
                invoke("plugin_reference", json!({"reference":reference})),
                Err(json!("missing_evidence"))
            );
            for key in ["text", "public", "app_id", "processPath"] {
                let mut forged = reference.clone();
                forged[key] = json!("forged");
                let err = invoke("plugin_reference", json!({"reference":forged})).unwrap_err();
                assert_ne!(err, json!("missing_evidence"));
            }
        });
        assert!(runtime.block_on(rt.shutdown()));
    }

    #[test]
    fn deep_link_ipc_uses_the_shared_scheme_and_rejects_unknown_protocols() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(dir.path(), &runtime);
        with_ipc(&rt, |invoke| {
            assert_eq!(
                invoke("handle_deep_link", json!({"url": "yezi://app/Acme/Tool"})).unwrap(),
                json!({"action":"app_detail","payload":{"app_id":"acme/tool"}})
            );
            assert!(invoke("handle_deep_link", json!({"url": "https://app/Acme/Tool"})).is_err());
        });
    }

    #[test]
    fn backup_picker_boundary_round_trip_uses_actual_files_and_core_in_both_directions() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let to_gpui = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let source = core(from.path(), &runtime);
        source.custom().save_custom_app(fixture_item()).unwrap();
        {
            let db = source.state.db().unwrap();
            db.add_favorite("fixture/new", false).unwrap();
            db.watch_app("fixture/new", false).unwrap();
            db.set_setting("theme", "dark").unwrap();
            db.set_setting("github_token", "fixture-never-backup-pat")
                .unwrap();
            db.set_setting("github_oauth_token", "fixture-never-backup-oauth")
                .unwrap();
        }
        let social = source.social();
        source
            .settings()
            .ui_prefs_set("ui.filter.platforms", r#"["fixture-never-backup-pref"]"#)
            .unwrap();
        let tauri_path = from.path().join("tauri.json");
        let result = runtime
            .block_on(export_picked(&social, Some(tauri_path.clone())))
            .unwrap()
            .unwrap();
        assert_eq!(result.path, tauri_path);
        assert_eq!(
            (result.installed, result.favorites, result.watched),
            (0, 1, 1)
        );

        let gpui_path = from.path().join("gpui.json");
        // Production GPUI's facade entry.
        runtime
            .block_on(social.export_backup_to(&gpui_path))
            .unwrap();
        let from_tauri = std::fs::read_to_string(tauri_path).unwrap();
        let from_gpui = std::fs::read_to_string(gpui_path).unwrap();
        assert_eq!(from_tauri, from_gpui);
        assert!(!from_tauri.contains("fixture-never-backup"));
        assert!(!from_tauri.contains("github_token"));
        assert!(!from_tauri.contains("ui.filter.platforms"));
        assert_eq!(
            serde_json::from_str::<Value>(&from_tauri).unwrap()["version"],
            1
        );

        let db_gpui = core(to_gpui.path(), &runtime);
        assert_eq!(
            db_gpui
                .social()
                .import_user_data(&from_tauri)
                .unwrap()
                .custom_apps_restored,
            1
        );
        drop(db_gpui);
        let db_tauri = core(to.path(), &runtime);
        with_ipc(&db_tauri, |invoke| {
            let ret = invoke("import_user_data", json!({ "json": from_gpui })).unwrap();
            assert_eq!(ret["favorites_added"], 1);
            assert_eq!(ret["watched_added"], 1);
            assert_eq!(ret["custom_apps_restored"], 1);
            let duplicate = invoke("import_user_data", json!({ "json": from_gpui })).unwrap();
            assert_eq!(duplicate["favorites_added"], 0);
            assert_eq!(duplicate["watched_added"], 0);
            assert!(invoke("export_backup_to", json!({ "fileName": "../escape.json" })).is_err());
        });
        drop(db_tauri);
        for path in [to.path(), to_gpui.path()] {
            let target = core(path, &runtime);
            assert_eq!(target.settings().get_settings().unwrap()["theme"], "dark");
            assert_eq!(
                target.custom().list_custom_apps(false).unwrap()[0].id,
                "fixture/new"
            );
            assert_eq!(target.social().get_favorites().unwrap(), ["fixture/new"]);
            assert_eq!(
                target.social().get_watched_apps().unwrap()[0].app_id,
                "fixture/new"
            );
            assert_eq!(
                target
                    .settings()
                    .ui_prefs_get("ui.filter.platforms")
                    .unwrap(),
                None
            );
        }

        assert!(runtime
            .block_on(export_picked(&social, None))
            .unwrap()
            .is_none());
        let blocked = from.path().join("regular-file");
        std::fs::write(&blocked, b"untouched").unwrap();
        let bad = blocked.join("backup.json");
        assert!(runtime.block_on(export_picked(&social, Some(bad))).is_err());
        assert_eq!(std::fs::read(&blocked).unwrap(), b"untouched");
    }

    #[test]
    fn registered_settings_and_startup_ipc_share_the_unflushed_quota() {
        let home = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(home.path(), &runtime);
        let host = "unflushed.native.fixture";
        {
            let db = rt.state.db().unwrap();
            db.update_host_rate_limit(host, Some(55), Some(100), None)
                .unwrap();
            db.conn().execute_batch("CREATE TRIGGER defer_quota BEFORE UPDATE OF rate_limit_remaining ON host_tokens
                WHEN NEW.host = 'unflushed.native.fixture' BEGIN SELECT RAISE(ABORT, 'quota fixture'); END;").unwrap();
        }
        let mut headers = Default::default();
        rt.notify_rate_limit(host, &headers); // Infer the bridge header type without adding a shell dependency.
        headers.insert("x-ratelimit-remaining", "12".parse().unwrap());
        headers.insert("x-ratelimit-limit", "100".parse().unwrap());
        rt.notify_rate_limit(host, &headers);
        with_ipc(&rt, |invoke| {
            let settings = invoke("list_host_quotas", json!({})).unwrap();
            assert_eq!(settings[0]["rate_limit_remaining"], 12);
            assert_eq!(
                invoke("get_startup_snapshot", json!({})).unwrap()["host_quotas"],
                settings
            );
            assert!(settings[0].get("revision").is_none());
            assert_eq!(
                rt.state.db().unwrap().list_host_quotas().unwrap()[0].rate_limit_remaining,
                Some(55)
            );
        });
        rt.state
            .db()
            .unwrap()
            .conn()
            .execute_batch("DROP TRIGGER defer_quota;")
            .unwrap();
        assert!(runtime.block_on(rt.shutdown()));
        assert_eq!(
            rt.state.db().unwrap().list_host_quotas().unwrap()[0].rate_limit_remaining,
            Some(12)
        );
    }

    #[test]
    fn split_draft_keeps_the_same_release_repo_in_both_issue_paths() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(dir.path(), &runtime);
        let id = "yetone/cumora";
        let target = "yetone/cumora-releases";
        let server = runtime.block_on(rt.custom().serve_draft_releases(id, target, "v0.21.1"));
        with_ipc(&rt, |invoke| {
            let mut item: Value = serde_json::from_str(include_str!(
                "../../../../tests/fixtures/split_release.json"
            ))
            .unwrap();
            item.as_object_mut().unwrap().remove("release_repo");
            item["default_version"] = json!("v0");
            for invalid in [json!("o/.."), json!(""), json!(false), json!(null)] {
                let mut bad = item.clone();
                bad["release_repo"] = invalid;
                let issues =
                    invoke("validate_custom_draft", json!({"item":bad,"strict":false})).unwrap();
                assert_eq!(
                    issues[0],
                    json!({"field":"release_repo","code":"release_repo_invalid"})
                );
            }
            assert_eq!(server.hits(), 0);
            item["aliases"] = json!((0..18)
                .map(|n| format!("{}{}", "跨平台桌面应用".repeat(6), n))
                .collect::<Vec<_>>());
            let mut saved =
                invoke("save_custom_app", json!({"item":item, "intent":"create"})).unwrap();
            for repo in [Some(target), None, Some(target)] {
                let reopened = rt.custom().list_custom_apps(false).unwrap().remove(0);
                assert_eq!(reopened.version_token, saved["version_token"]);
                let mut edit = reopened.item;
                edit.release_repo = repo.map(str::to_owned);
                saved = invoke(
                    "save_custom_app",
                    json!({"item":edit,"intent":{"edit":reopened.version_token}}),
                )
                .unwrap();
                assert_eq!(saved["item"]["release_repo"].as_str(), repo);
                assert_eq!(
                    saved["item"]["default_version"],
                    if repo.is_some() {
                        "v0.21.1"
                    } else {
                        "v1-source"
                    }
                );
            }
            assert_eq!(server.hits(), 3);
            invoke("collect_local_app", json!({"id":id})).unwrap();
            let payload = invoke("get_custom_app_pr_payload", json!({"id":id})).unwrap();
            let url = invoke("get_custom_app_pr_url", json!({"id":id})).unwrap();
            let text = payload.as_str().unwrap();
            let value: Value = serde_json::from_str(text).unwrap();
            assert_eq!(value["id"], id);
            assert_eq!(value["release_repo"], "yetone/cumora-releases");
            assert!(url.as_str().unwrap().contains("cumora-releases"));
            if let Ok(dir) = std::env::var("YEZI_052_FIXTURE_DIR") {
                std::fs::write(
                    std::path::Path::new(&dir).join("tauri.url"),
                    url.as_str().unwrap(),
                )
                .unwrap();
                std::fs::write(std::path::Path::new(&dir).join("tauri.json"), text).unwrap();
            }
        });
    }

    #[test]
    fn shared_validation_preferences_quota_and_hidden_rules_use_registered_ipc() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = core(dir.path(), &runtime);
        rt.state
            .db()
            .unwrap()
            .update_host_rate_limit("api.github.com", Some(0), Some(60), Some(2_000_000_000))
            .unwrap();
        with_ipc(&rt, |invoke| {
            let gate = rt.custom().get_license_allowlist();
            let mut valid = fixture_item();
            if gate.enabled {
                valid.license = gate
                    .allowed
                    .iter()
                    .find(|id| !id.trim().is_empty())
                    .unwrap()
                    .clone();
            }
            assert_eq!(
                invoke(
                    "validate_custom_draft",
                    json!({ "item": valid, "strict": true })
                )
                .unwrap(),
                json!([])
            );
            for id in ["MulanPSL-2.0", "CC0-1.0", "LicenseRef-MITNC-1.0"] {
                let mut candidate = valid.clone();
                candidate.license = id.into();
                let expected = if services::draft_field_errors(&candidate, Some(&gate)).is_empty() {
                    json!([])
                } else {
                    json!([{ "field": "license", "code": "license_osi" }])
                };
                assert_eq!(
                    invoke(
                        "validate_custom_draft",
                        json!({ "item": candidate, "strict": true })
                    )
                    .unwrap(),
                    expected
                );
            }
            let mut partial = valid.clone();
            partial.name.clear();
            partial.homepage = Some("file:///fixture".into());
            assert_eq!(
                invoke(
                    "validate_custom_draft",
                    json!({ "item": partial, "strict": false })
                )
                .unwrap(),
                json!([])
            );
            let errors = invoke(
                "validate_custom_draft",
                json!({ "item": partial, "strict": true }),
            )
            .unwrap();
            assert_eq!(
                errors,
                json!([
                    { "field": "name", "code": "name_required" }, { "field": "homepage", "code": "homepage_scheme" }
                ])
            );
            assert_eq!(services::draft_field_errors(&partial, Some(&gate)).len(), 2);

            let unset = "ui.trends.opts";
            assert_eq!(
                invoke("ui_prefs_get", json!({ "key": unset })).unwrap(),
                Value::Null
            );
            assert_eq!(
                invoke(
                    "ui_prefs_set",
                    json!({ "key": unset, "value": "{}", "onlyIfMissing": true })
                )
                .unwrap(),
                "{}"
            );
            assert_eq!(
                invoke("ui_prefs_get", json!({ "key": unset })).unwrap(),
                "{}"
            );
            let key = "ui.filter.platforms";
            assert_eq!(
                invoke("ui_prefs_get", json!({ "key": key })).unwrap(),
                Value::Null
            );
            assert!(invoke(
                "ui_prefs_set",
                json!({ "key": key, "value": "bad", "onlyIfMissing": true })
            )
            .is_err());
            assert_eq!(
                invoke("ui_prefs_get", json!({ "key": key })).unwrap(),
                Value::Null
            );
            rt.settings().ui_prefs_set(key, "[]").unwrap(); // Another shell won between GET and migration.
            assert_eq!(
                invoke(
                    "ui_prefs_set",
                    json!({ "key": key, "value": "[\"windows\"]", "onlyIfMissing": true })
                )
                .unwrap(),
                "[]"
            );
            assert_eq!(
                rt.settings().ui_prefs_get(key).unwrap().as_deref(),
                Some("[]")
            );
            let quotas = invoke("list_host_quotas", json!({})).unwrap();
            assert_eq!(quotas, json!(rt.network().list_host_quotas().unwrap()));
            assert_eq!(quotas[0]["rate_limit_remaining"], 0);
            assert_eq!(quotas[0]["rate_limit_reset"], 2_000_000_000);

            rt.updates().set_app_frozen("fixture/new", true).unwrap();
            rt.updates().set_app_hidden("fixture/new", true).unwrap();
            invoke(
                "set_app_hidden",
                json!({ "appId": "fixture/new", "isHidden": false }),
            )
            .unwrap();
            let rule = rt
                .updates()
                .get_update_rules()
                .unwrap()
                .into_iter()
                .find(|row| row.app_id == "fixture/new")
                .unwrap();
            assert!(!rule.is_hidden && rule.is_frozen);
        });
    }
}
