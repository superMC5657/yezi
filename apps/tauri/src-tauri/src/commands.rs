//! Tauri 薄 IPC 命令转发层：全部 `#[tauri::command]` 仅做参数解包、转发至 `yezi-core`
//! 门面及 WebView 图标/资源路径适配，严禁承载领域逻辑、SQL 或网络请求（见 ADR-0037）。

use crate::icon_codec::{self, TauriIconCycleResult};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tauri::State;
use yezi_core::db::{CustomAppEntry, FeedbackScope};
use yezi_core::deeplink::DeepLinkAction;
use yezi_core::github::CatalogItem;
use yezi_core::installer::{DownloadAssetResult, InstallMode, InstallRequest};
use yezi_core::launchpad::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadFeedResponse,
    LaunchpadPreflightResult, LaunchpadPulseItem, LaunchpadReactionResult, LaunchpadUpvoteResult,
};
use yezi_core::models::{
    AppDetail, AppSummary, DeveloperProfile, DevicePollResult, FavoriteEntry, HydratedRepoCard,
    ImportUserDataResult, InstalledApp, PlatformsLiteResult, ReadmeVariantsResponse,
    SearchListCacheEntry, StarredFeedCacheEntry, StarredPageResult, SyncCatalogResult, UpdateItem,
    UpdateRule, WatchDismissedEntry, WatchUpdatedPayload, WatchedApp,
};
use yezi_core::oauth::{DeviceStartResult, OAuthUser, StarRepoOutcome};
use yezi_core::recommend::FeaturedPage;
use yezi_core::runtime::CoreRuntime;
use yezi_core::scanner::scan_dirs::CustomScanDirEntry;
use yezi_core::scanner::{AppMatchResult, ImportAppRequest};
use yezi_core::services::{
    self, AffinityProfileSummary, FeedPage, LatestWindow, LicenseAllowlist, OnlineSearchResult,
    ProxyTestResult, ReactionContent, RecentlyViewedApp, RuntimeConfigPayload, SimilarAppsResponse,
    TrendEnrichRequest, TrendEnrichedCard,
};
use yezi_core::trends::models::{TrendBoardId, TrendBoardResponse};
use yezi_core::{AppError, AppResult};

type Rt<'a> = State<'a, Arc<CoreRuntime>>;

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

/// 在阻塞线程池内将核心返回值中位于 `icons_dir` 的本地图标路径编码为 `data:` URI
/// （canonicalize、读文件与 base64 均为同步 IO）。
async fn with_icons<T, F>(rt: &CoreRuntime, mut value: T, adapt: F) -> AppResult<T>
where
    T: Send + 'static,
    F: FnOnce(&mut T, &Path) + Send + 'static,
{
    let icons_dir = rt.state.icons_dir();
    blocking(move || {
        adapt(&mut value, &icons_dir);
        Ok(value)
    })
    .await
}

fn adapt_optional_summaries(rows: &mut [Option<AppSummary>], icons_dir: &Path) {
    for row in rows.iter_mut().flatten() {
        icon_codec::adapt_summary(row, icons_dir);
    }
}

// ---------------------------------------------------------------------------
// Catalog custom & sync
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub fn list_custom_apps(
    rt: Rt<'_>,
    include_archived: Option<bool>,
) -> AppResult<Vec<CustomAppEntry>> {
    services::list_custom_apps(&rt.state, include_archived.unwrap_or(false))
}

#[tauri::command]
pub async fn move_in_to_draft(rt: Rt<'_>, app: AppSummary) -> AppResult<CustomAppEntry> {
    rt.custom().move_in_to_draft(app).await
}

#[tauri::command]
pub fn save_custom_app(
    rt: Rt<'_>,
    item: CatalogItem,
    intent: Option<services::DraftWrite>,
) -> AppResult<CustomAppEntry> {
    match intent {
        Some(intent) => rt.custom().write_custom_draft(item, intent),
        None => services::save_custom_app(&rt.state, item),
    }
}

#[tauri::command]
pub fn delete_custom_app(rt: Rt<'_>, id: String) -> AppResult<bool> {
    services::delete_custom_app(&rt.state, id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn collect_local_app(rt: Rt<'_>, id: String) -> AppResult<CustomAppEntry> {
    services::collect_local_app(&rt.state, id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn revert_collected_to_draft(rt: Rt<'_>, id: String) -> AppResult<CustomAppEntry> {
    services::revert_collected_to_draft(&rt.state, id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn withdraw_submitted(rt: Rt<'_>, id: String) -> AppResult<CustomAppEntry> {
    services::withdraw_submitted(&rt.state, id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn mark_submitted(rt: Rt<'_>, id: String, pr_url: String) -> AppResult<CustomAppEntry> {
    services::mark_submitted(&rt.state, id, pr_url)
}

#[tauri::command]
pub fn get_custom_app_pr_url(rt: Rt<'_>, id: String) -> AppResult<String> {
    services::get_custom_app_pr_url(&rt.state, id)
}

#[tauri::command]
pub fn get_custom_app_pr_payload(rt: Rt<'_>, id: String) -> AppResult<String> {
    services::get_custom_app_pr_payload(&rt.state, id)
}

#[tauri::command]
pub fn get_license_allowlist() -> LicenseAllowlist {
    services::get_license_allowlist()
}

#[tauri::command]
pub async fn sync_catalog(rt: Rt<'_>, force: Option<bool>) -> AppResult<SyncCatalogResult> {
    services::sync_catalog(&rt.state, force.unwrap_or(false)).await
}

#[tauri::command]
pub fn consume_startup_catalog_synced(rt: Rt<'_>) -> bool {
    services::consume_startup_catalog_synced(&rt.state)
}

// ---------------------------------------------------------------------------
// Catalog detail, feed & search
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_app_details(
    rt: Rt<'_>,
    id: String,
    force_refresh: Option<bool>,
) -> AppResult<AppDetail> {
    let detail = services::get_app_details(&rt.state, id, force_refresh.unwrap_or(false)).await?;
    with_icons(&rt, detail, icon_codec::adapt_detail).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_platforms_lite(
    rt: Rt<'_>,
    id: String,
    force_refresh: Option<bool>,
) -> AppResult<PlatformsLiteResult> {
    services::get_platforms_lite(&rt.state, id, force_refresh.unwrap_or(false)).await
}

#[tauri::command]
pub async fn cached_card_actions(
    rt: Rt<'_>,
    ids: Vec<String>,
) -> AppResult<HashMap<String, yezi_core::models::ActionAvailability>> {
    rt.installer().cached_card_actions(ids).await
}

#[tauri::command]
pub async fn get_cached_app_details_batch(
    rt: Rt<'_>,
    ids: Vec<String>,
) -> AppResult<Vec<Option<AppSummary>>> {
    let rows = services::get_cached_app_details_batch(&rt.state, ids).await?;
    with_icons(&rt, rows, |rows, dir| adapt_optional_summaries(rows, dir)).await
}

#[tauri::command]
pub async fn get_confirmed_icons_batch(
    rt: Rt<'_>,
    ids: Vec<String>,
) -> AppResult<Vec<Option<String>>> {
    let icons = services::get_confirmed_icons_batch(&rt.state, ids).await?;
    let icons_dir = rt.state.icons_dir();
    blocking(move || {
        Ok(icons
            .into_iter()
            .map(|opt| opt.and_then(|icon| icon_codec::confirmed_icon_to_string(icon, &icons_dir)))
            .collect())
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_repo_cards_batch(
    rt: Rt<'_>,
    ids: Vec<String>,
) -> AppResult<Vec<Option<HydratedRepoCard>>> {
    let cards = services::get_repo_cards_batch(&rt.state, ids).await?;
    with_icons(&rt, cards, |cards, dir| {
        for card in cards.iter_mut().flatten() {
            icon_codec::adapt_repo_card(card, dir);
        }
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub fn build_collection_deeplink(
    title: String,
    note: String,
    app_ids: Vec<String>,
) -> yezi_core::deeplink::BuiltCollectionDeepLink {
    yezi_core::deeplink::build_collection_deeplink(
        &title,
        Some(&note),
        app_ids.iter().map(String::as_str),
    )
}

#[tauri::command(rename_all = "camelCase")]
pub async fn resolve_collection_apps(
    rt: Rt<'_>,
    app_ids: Vec<String>,
) -> AppResult<Vec<AppSummary>> {
    let apps = services::resolve_collection_apps(&rt.state, app_ids).await?;
    with_icons(&rt, apps, |apps, dir| {
        icon_codec::adapt_summaries(apps, dir)
    })
    .await
}

/// Tauri 壳层图片与动态徽章代理：复用 `yezi-core` 落盘，成功转 `data:` URI，落盘或编码失败时返回原 URL。
#[tauri::command(rename_all = "camelCase")]
pub async fn fetch_or_cache_asset_url(
    rt: Rt<'_>,
    url: String,
    app_id: Option<String>,
) -> AppResult<String> {
    let fallback = url.trim().to_string();
    let cache_dir = rt.state.cache_dir();
    match services::fetch_or_cache_asset(&rt.state, url, app_id).await {
        Ok(path) => {
            let uri = blocking(move || Ok(icon_codec::path_to_data_uri_in_dir(&path, &cache_dir)))
                .await
                .ok()
                .flatten();
            Ok(uri.unwrap_or(fallback))
        }
        Err(_) => Ok(fallback),
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_readme_variants(
    rt: Rt<'_>,
    app_id: String,
    force_refresh: Option<bool>,
) -> AppResult<ReadmeVariantsResponse> {
    services::get_readme_variants(&rt.state, app_id, force_refresh.unwrap_or(false)).await
}

#[tauri::command(rename_all = "camelCase")]
#[allow(clippy::too_many_arguments)]
pub async fn get_similar_apps(
    rt: Rt<'_>,
    app_id: String,
    name: Option<String>,
    owner: Option<String>,
    category: Option<String>,
    description: Option<String>,
    description_en: Option<String>,
    limit: Option<usize>,
) -> AppResult<SimilarAppsResponse> {
    let res = services::get_similar_apps(
        &rt.state,
        app_id,
        name,
        owner,
        category,
        description,
        description_en,
        limit,
    )
    .await?;
    with_icons(&rt, res, icon_codec::adapt_similar_apps).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_category_apps(
    rt: Rt<'_>,
    category: String,
    page: Option<u32>,
    per_page: Option<u32>,
    allowed_ids: Option<Vec<String>>,
) -> AppResult<FeedPage> {
    let state = Arc::clone(&rt.state);
    blocking(move || {
        let mut page_res =
            services::get_category_apps(&state, category, page, per_page, allowed_ids)?;
        icon_codec::adapt_feed_page(&mut page_res, &state.icons_dir());
        Ok(page_res)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_latest_catalog_apps(
    rt: Rt<'_>,
    since_days: Option<u32>,
    min_days: Option<u32>,
    max_days: Option<u32>,
    page: Option<u32>,
    per_page: Option<u32>,
    allowed_ids: Option<Vec<String>>,
) -> AppResult<FeedPage> {
    let window = LatestWindow::Range {
        min_days,
        max_days: max_days.or(since_days),
    };
    let state = Arc::clone(&rt.state);
    blocking(move || {
        let mut page_res =
            services::get_latest_catalog_apps(&state, window, page, per_page, allowed_ids)?;
        icon_codec::adapt_feed_page(&mut page_res, &state.icons_dir());
        Ok(page_res)
    })
    .await
}

#[tauri::command]
pub async fn search_apps(
    rt: Rt<'_>,
    query: String,
    limit: Option<usize>,
    offset: Option<usize>,
) -> AppResult<Vec<AppSummary>> {
    let apps = services::search_apps(&rt.state, query, limit, offset).await?;
    with_icons(&rt, apps, |apps, dir| {
        icon_codec::adapt_summaries(apps, dir)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn search_apps_online(
    rt: Rt<'_>,
    query: String,
    search_id: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: Option<bool>,
) -> AppResult<OnlineSearchResult> {
    let res = services::search_apps_online(
        &rt.state,
        query,
        search_id,
        page,
        per_page,
        force_refresh.unwrap_or(false),
    )
    .await?;
    with_icons(&rt, res, icon_codec::adapt_online_search).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn enrich_trend_repos(
    rt: Rt<'_>,
    repos: Vec<TrendEnrichRequest>,
    board: Option<String>,
    force_refresh: Option<bool>,
) -> AppResult<Vec<Option<TrendEnrichedCard>>> {
    let rows =
        services::enrich_trend_repos(&rt.state, repos, board, force_refresh.unwrap_or(false))
            .await?;
    with_icons(&rt, rows, |rows, dir| {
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
    services::get_developer_profile(&rt.state, developer).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn list_github_starred(
    rt: Rt<'_>,
    username: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: Option<bool>,
) -> AppResult<StarredPageResult> {
    let res = services::list_github_starred(
        &rt.state,
        username,
        page,
        per_page,
        force_refresh.unwrap_or(false),
    )
    .await?;
    with_icons(&rt, res, icon_codec::adapt_starred_page).await
}

#[tauri::command(rename_all = "camelCase")]
pub fn get_starred_feed_cache(
    rt: Rt<'_>,
    cache_key: String,
) -> AppResult<Option<StarredFeedCacheEntry>> {
    services::get_starred_feed_cache(&rt.state, cache_key)
}

#[tauri::command(rename_all = "camelCase")]
pub fn save_starred_feed_cache(
    rt: Rt<'_>,
    cache_key: String,
    owner_scope: String,
    payload_json: String,
) -> AppResult<()> {
    services::save_starred_feed_cache(&rt.state, cache_key, owner_scope, payload_json)
}

// ---------------------------------------------------------------------------
// History, favorites, watch & user data backup
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_favorites(rt: Rt<'_>) -> AppResult<Vec<String>> {
    services::get_favorites(&rt.state)
}

#[tauri::command]
pub fn get_favorite_entries(rt: Rt<'_>) -> AppResult<Vec<FavoriteEntry>> {
    services::get_favorite_entries(&rt.state)
}

#[tauri::command(rename_all = "camelCase")]
pub fn add_favorite(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    rt.inner().social().add_favorite(&app_id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn toggle_favorite(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::toggle_favorite(&rt.state, app_id)
}

#[tauri::command]
pub fn record_search_query(rt: Rt<'_>, query: String) -> AppResult<()> {
    services::record_search_query(&rt.state, query)
}

#[tauri::command]
pub fn get_search_history(rt: Rt<'_>) -> AppResult<Vec<String>> {
    services::get_search_history(&rt.state)
}

#[tauri::command]
pub fn clear_search_history(rt: Rt<'_>) -> AppResult<()> {
    services::clear_search_history(&rt.state)
}

#[tauri::command]
pub fn remove_search_query(rt: Rt<'_>, query: String) -> AppResult<()> {
    services::remove_search_query(&rt.state, query)
}

#[tauri::command(rename_all = "camelCase")]
pub fn record_app_view(rt: Rt<'_>, app_id: String) -> AppResult<()> {
    services::record_app_view(&rt.state, app_id)
}

#[tauri::command]
pub async fn get_recently_viewed_apps(rt: Rt<'_>) -> AppResult<Vec<RecentlyViewedApp>> {
    let items = services::get_recently_viewed_apps(&rt.state).await?;
    with_icons(&rt, items, |items, dir| {
        icon_codec::adapt_recently_viewed(items, dir)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub fn watch_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::watch_app(&rt.state, app_id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn unwatch_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::unwatch_app(&rt.state, app_id)
}

#[tauri::command]
pub fn get_watched_apps(rt: Rt<'_>) -> AppResult<Vec<WatchedApp>> {
    services::get_watched_apps(&rt.state)
}

#[tauri::command]
pub fn get_watch_notifications(rt: Rt<'_>) -> AppResult<Vec<WatchUpdatedPayload>> {
    services::get_watch_notifications(&rt.state)
}

#[tauri::command(rename_all = "camelCase")]
pub fn dismiss_watch_notification(
    rt: Rt<'_>,
    app_id: String,
    expected_version: Option<String>,
) -> AppResult<bool> {
    services::dismiss_watch_notification_if_version(&rt.state, app_id, expected_version.as_deref())
}

#[tauri::command]
pub fn get_dismissed_watch_notifications(rt: Rt<'_>) -> AppResult<Vec<WatchDismissedEntry>> {
    services::get_dismissed_watch_notifications(&rt.state)
}

#[tauri::command(rename_all = "camelCase")]
pub fn restore_watch_notification(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::restore_watch_notification(&rt.state, app_id)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn export_backup_file(
    rt: Rt<'_>,
    file_name: String,
    content: String,
) -> AppResult<Option<String>> {
    let safe_name = services::validate_export_file_name(&file_name)?;
    let default_dir = rt.paths.log_dir.clone();

    blocking(move || {
        std::fs::create_dir_all(&default_dir)?;
        let picked = rfd::FileDialog::new()
            .set_directory(&default_dir)
            .set_file_name(&safe_name)
            .add_filter("JSON", &["json"])
            .save_file();
        let Some(out_path) = picked else {
            return Ok(None);
        };
        let saved = services::export_backup_file(&out_path, content)?;
        Ok(Some(saved))
    })
    .await
}

#[tauri::command]
pub async fn import_user_data(rt: Rt<'_>, json: String) -> AppResult<ImportUserDataResult> {
    let state = Arc::clone(&rt.state);
    blocking(move || services::import_user_data(&state, json)).await
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_or_fetch_icon(
    rt: Rt<'_>,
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
    let icons_dir = rt.state.icons_dir();
    let hit = rt
        .state
        .scope(yezi_core::icons::get_or_fetch_icon(
            &rt.state, app_id, remote_url,
        ))
        .await?;
    let uri = blocking(move || Ok(icon_codec::path_to_data_uri_in_dir(&hit.path, &icons_dir)))
        .await
        .ok()
        .flatten();
    Ok(uri.unwrap_or_default())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cycle_app_icon(rt: Rt<'_>, app_id: String) -> AppResult<TauriIconCycleResult> {
    let icons_dir = rt.state.icons_dir();
    let res = rt
        .state
        .scope(yezi_core::icons::cycle_app_icon(&rt.state, app_id))
        .await?;
    blocking(move || Ok(TauriIconCycleResult::from_core(res, &icons_dir))).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_or_fetch_icon_cycle(
    rt: Rt<'_>,
    app_id: String,
) -> AppResult<TauriIconCycleResult> {
    let icons_dir = rt.state.icons_dir();
    let res = rt
        .state
        .scope(yezi_core::icons::restore_or_fetch_icon_cycle(
            &rt.state, app_id,
        ))
        .await?;
    blocking(move || Ok(TauriIconCycleResult::from_core(res, &icons_dir))).await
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
) -> Result<DownloadAssetResult, serde_json::Value> {
    services::download_asset_attempt(&rt.state, app_id, asset_name, attempt_id)
        .await
        .map_err(|error| installer_receipt(error.into(), services::InstallerOperation::Download))
}

#[tauri::command]
pub fn download_progress_snapshot(rt: Rt<'_>) -> Vec<yezi_core::models::DownloadTask> {
    installer_download_frames(&rt.state.downloads)
}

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
    services::cancel_download_attempt(&rt.state, app_id, attempt_id)
}

#[tauri::command]
pub fn show_file_in_folder(path: String) -> AppResult<bool> {
    services::show_file_in_folder(Path::new(path.trim()))
}

#[tauri::command]
pub fn open_folder(path: String) -> AppResult<bool> {
    services::open_folder(Path::new(path.trim()))
}

#[tauri::command(rename_all = "camelCase")]
#[allow(clippy::too_many_arguments)]
pub async fn install_app(
    rt: Rt<'_>,
    app_id: String,
    asset_name: Option<String>,
    custom_install_dir: Option<String>,
    single_file_name: Option<String>,
    allow_unverified: Option<bool>,
    mode: Option<String>,
    approval: Option<String>,
    binding_token: Option<String>,
    attempt_id: Option<u64>,
) -> Result<InstalledApp, serde_json::Value> {
    let req = InstallRequest {
        app_id,
        asset_name,
        custom_install_dir,
        single_file_name,
        binding_token,
        allow_unverified: allow_unverified.unwrap_or(false),
        mode: InstallMode::from_opt(mode.as_deref()),
    };
    let operation = if req.mode == InstallMode::Update {
        services::InstallerOperation::Update
    } else {
        services::InstallerOperation::Install
    };
    services::install_app_attempt(&rt.state, req, approval, attempt_id)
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
    if let AppError::IntegrityMismatch(message) = &failure.error {
        return serde_json::json!({"kind":"integrity_mismatch", "message":message});
    }
    if matches!(
        failure.error,
        AppError::InstallNeedsVerification | AppError::RestartRequired(_)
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
pub async fn installed_inventory_json(rt: Rt<'_>) -> AppResult<Option<String>> {
    services::installed_inventory_json(&rt.state).await
}

#[tauri::command]
pub async fn get_installed_apps(rt: Rt<'_>) -> AppResult<Vec<InstalledApp>> {
    services::get_installed_apps(&rt.state).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn probe_app_version(rt: Rt<'_>, app_id: String) -> AppResult<String> {
    services::probe_app_version(&rt.state, app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_app_version(rt: Rt<'_>, app_id: String, version: String) -> AppResult<String> {
    services::set_app_version(&rt.state, app_id, version).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn launch_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::launch_app(Arc::clone(&rt.state), app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn uninstall_app(
    rt: Rt<'_>,
    app_id: String,
    token: Option<String>,
    purge: Option<bool>,
) -> AppResult<services::UninstallOutcome> {
    services::uninstall_reviewed(&rt.state, app_id, token, purge.unwrap_or(false)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn uninstall_history_page(
    rt: Rt<'_>,
    offset: u32,
    count: u32,
) -> AppResult<Vec<services::UninstallHistory>> {
    services::uninstall_history_page(&rt.state, offset, count)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn rescan_leftovers(rt: Rt<'_>, id: String) -> AppResult<services::UninstallOutcome> {
    services::rescan_leftovers(&rt.state, id).await
}

#[tauri::command(rename_all = "camelCase")]
pub fn revoke_review(rt: Rt<'_>, token: String) -> bool {
    services::revoke_review(&rt.state, token)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_file_consent(
    rt: Rt<'_>,
    app_id: String,
    action: services::LifecycleAction,
) -> AppResult<Option<services::ActionPreview>> {
    services::preview_file_consent(&rt.state, app_id, action).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_action(
    rt: Rt<'_>,
    id: String,
    action: services::LifecycleAction,
) -> AppResult<services::ActionPreview> {
    services::preview_action(&rt.state, id, action).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn apply_action(rt: Rt<'_>, token: String) -> AppResult<()> {
    services::apply_action(&rt.state, token).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn tool_options(rt: Rt<'_>, app_id: String) -> AppResult<services::ToolOptions> {
    services::tool_options(&rt.state, app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn launch_terminal(
    rt: Rt<'_>,
    app_id: String,
    work_dir: Option<String>,
) -> AppResult<()> {
    services::launch_terminal(&rt.state, app_id, work_dir).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_single_file(dir: String, file_name: String) -> AppResult<String> {
    services::preview_single_file(dir, file_name)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn open_leftover_directory(rt: Rt<'_>, token: String, id: usize) -> AppResult<bool> {
    let state = Arc::clone(&rt.state);
    blocking(move || services::open_leftover_directory(&state, token, id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn clean_leftovers(
    rt: Rt<'_>,
    token: String,
    selected: Vec<usize>,
) -> AppResult<services::CleanupReport> {
    services::clean_leftovers(&rt.state, token, selected).await
}

#[tauri::command(rename_all = "camelCase")]
pub fn unmanage_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::unmanage_app(&rt.state, app_id)
}

// ---------------------------------------------------------------------------
// Launchpad
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_launchpad_feed(
    rt: Rt<'_>,
    force_refresh: Option<bool>,
) -> AppResult<LaunchpadFeedResponse> {
    let feed = services::get_launchpad_feed(&rt.state, force_refresh.unwrap_or(false)).await?;
    with_icons(&rt, feed, icon_codec::adapt_launchpad_feed).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn sync_launchpad_discussions(
    rt: Rt<'_>,
    force_refresh: Option<bool>,
) -> AppResult<Vec<LaunchpadPulseItem>> {
    services::sync_launchpad_discussions(&rt.state, force_refresh.unwrap_or(false)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_launchpad_discussion(
    rt: Rt<'_>,
    discussion_repo: String,
    discussion_number: u64,
    cursor: Option<String>,
    force_refresh: Option<bool>,
) -> AppResult<LaunchpadDiscussionDetail> {
    services::get_launchpad_discussion(
        &rt.state,
        discussion_repo,
        discussion_number,
        cursor,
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
    services::add_launchpad_comment(
        &rt.state,
        discussion_repo,
        discussion_number,
        discussion_id,
        body,
        reply_to_id,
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
    services::toggle_launchpad_upvote(
        &rt.state,
        discussion_repo,
        discussion_number,
        subject_id,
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
    services::toggle_launchpad_comment_upvote(
        &rt.state,
        discussion_repo,
        discussion_number,
        comment_id,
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
    services::toggle_launchpad_reaction(
        &rt.state,
        discussion_repo,
        discussion_number,
        subject_id,
        reaction,
        currently_reacted,
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub fn build_launchpad_issue_url(
    base_issue_url: Option<String>,
    form: yezi_core::launchpad::submission::LaunchpadSubmitForm,
    target: yezi_core::launchpad::submission::LaunchpadIssueTarget,
) -> AppResult<String> {
    services::build_launchpad_issue_url(base_issue_url.as_deref(), &form, &target)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preflight_launchpad_submission(
    rt: Rt<'_>,
    repo_url: String,
    custom_icon_url: Option<String>,
) -> AppResult<LaunchpadPreflightResult> {
    services::preflight_launchpad_submission(&rt.state, repo_url, custom_icon_url).await
}

// ---------------------------------------------------------------------------
// Network & OAuth
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn test_proxy(proxy_url: Option<String>) -> AppResult<ProxyTestResult> {
    services::test_proxy(proxy_url).await
}

#[tauri::command(rename_all = "camelCase")]
pub fn switch_mirror(rt: Rt<'_>, mirror_id: String) -> AppResult<bool> {
    services::switch_mirror(&rt.state, mirror_id)
}

#[tauri::command]
pub async fn oauth_device_start(rt: Rt<'_>) -> AppResult<DeviceStartResult> {
    services::oauth_device_start(&rt.state).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn oauth_device_poll(rt: Rt<'_>, device_code: String) -> AppResult<DevicePollResult> {
    services::oauth_device_poll(&rt.state, device_code).await
}

#[tauri::command]
pub async fn get_oauth_user(rt: Rt<'_>) -> AppResult<Option<OAuthUser>> {
    services::get_oauth_user(&rt.state).await
}

#[tauri::command]
pub async fn oauth_logout(rt: Rt<'_>) -> AppResult<bool> {
    services::oauth_logout(&rt.state).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn repository_star(
    rt: Rt<'_>,
    app_id: String,
    desired: Option<bool>,
) -> AppResult<services::RepositoryStar> {
    services::repository_star(&rt.state, app_id, desired).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn star_app(rt: Rt<'_>, app_id: String) -> AppResult<StarRepoOutcome> {
    services::star_app(&rt.state, app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn unstar_app(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::unstar_app(&rt.state, app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn fetch_starred_status(rt: Rt<'_>, app_id: String) -> AppResult<bool> {
    services::fetch_starred_status(&rt.state, app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn check_github_following(
    rt: Rt<'_>,
    username: String,
    is_org: Option<bool>,
) -> AppResult<bool> {
    services::check_github_following(&rt.state, username, is_org.unwrap_or(false)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn follow_github_user(
    rt: Rt<'_>,
    username: String,
    is_org: Option<bool>,
) -> AppResult<bool> {
    services::follow_github_user(&rt.state, username, is_org.unwrap_or(false)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn unfollow_github_user(
    rt: Rt<'_>,
    username: String,
    is_org: Option<bool>,
) -> AppResult<bool> {
    services::unfollow_github_user(&rt.state, username, is_org.unwrap_or(false)).await
}

// ---------------------------------------------------------------------------
// Recommend & affinity
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn get_featured_page(
    rt: Rt<'_>,
    visit_seed: u64,
    allowed_ids: Option<Vec<String>>,
) -> AppResult<FeaturedPage> {
    let state = Arc::clone(&rt.state);
    blocking(move || {
        let mut page = services::get_featured_page(&state, visit_seed, allowed_ids)?;
        icon_codec::adapt_featured_page(&mut page, &state.icons_dir());
        Ok(page)
    })
    .await
}

#[tauri::command]
pub fn save_interest_seeds(rt: Rt<'_>, categories: Vec<String>) -> AppResult<()> {
    services::save_interest_seeds(&rt.state, categories)
}

#[tauri::command(rename_all = "camelCase")]
pub fn dismiss_featured(
    rt: Rt<'_>,
    target: String,
    scope: String,
    app_id: Option<String>,
) -> AppResult<()> {
    let parsed_scope = FeedbackScope::parse(&scope)
        .ok_or_else(|| AppError::invalid_input(format!("不支持的反馈范围: {scope}")))?;
    services::dismiss_featured(&rt.state, target, parsed_scope, app_id)
}

#[tauri::command]
pub fn clear_feed_feedback(rt: Rt<'_>) -> AppResult<usize> {
    services::clear_feed_feedback(&rt.state)
}

#[tauri::command]
pub fn get_affinity_profile_summary(rt: Rt<'_>) -> AppResult<AffinityProfileSummary> {
    services::get_affinity_profile_summary(&rt.state)
}

#[tauri::command]
pub async fn sync_affinity_signals(rt: Rt<'_>) -> AppResult<usize> {
    services::sync_affinity_signals(&rt.state).await
}

// ---------------------------------------------------------------------------
// Scanner
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_custom_scan_dirs(rt: Rt<'_>) -> AppResult<Vec<CustomScanDirEntry>> {
    services::list_custom_scan_dirs(&rt.state)
}

#[tauri::command(rename_all = "camelCase")]
pub fn save_custom_scan_dirs(rt: Rt<'_>, dirs: Vec<String>) -> AppResult<Vec<CustomScanDirEntry>> {
    services::save_custom_scan_dirs(&rt.state, dirs)
}

#[tauri::command]
pub async fn scan_and_match_local_apps(rt: Rt<'_>) -> AppResult<Vec<AppMatchResult>> {
    services::scan_and_match_local_apps(Arc::clone(&rt.state)).await
}

#[tauri::command]
pub async fn import_matched_apps(rt: Rt<'_>, apps: Vec<ImportAppRequest>) -> AppResult<usize> {
    services::import_matched_apps(Arc::clone(&rt.state), apps).await
}

// ---------------------------------------------------------------------------
// Settings & system
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_runtime_config() -> RuntimeConfigPayload {
    services::get_runtime_config()
}

#[tauri::command]
pub fn get_settings(rt: Rt<'_>) -> AppResult<HashMap<String, String>> {
    services::get_settings(&rt.state)
}

#[tauri::command]
pub fn save_setting(rt: Rt<'_>, key: String, value: String) -> AppResult<bool> {
    services::save_setting(&rt.state, key, value)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn select_folder(
    default_path: Option<String>,
    title: Option<String>,
) -> AppResult<Option<String>> {
    blocking(move || {
        let dialog_title = title.unwrap_or_else(|| "选择目录".to_string());
        let mut dialog = rfd::FileDialog::new().set_title(&dialog_title);
        if let Some(ref path_str) = default_path {
            let expanded = yezi_core::installer::expand_env_path(path_str);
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
pub fn handle_deep_link(url: String) -> AppResult<DeepLinkAction> {
    services::handle_deep_link(url)
}

#[tauri::command]
pub fn get_cli_deep_link() -> Option<String> {
    services::get_cli_deep_link()
}

#[tauri::command]
pub async fn open_url(url: String) -> AppResult<bool> {
    blocking(move || services::open_url(url)).await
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
    services::get_trend_board(
        &rt.state,
        board_id,
        language,
        category,
        force_refresh.unwrap_or(false),
    )
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub fn get_search_list_cache(
    rt: Rt<'_>,
    cache_key: String,
) -> AppResult<Option<SearchListCacheEntry>> {
    services::get_search_list_cache(&rt.state, cache_key)
}

#[tauri::command(rename_all = "camelCase")]
pub fn save_search_list_cache(
    rt: Rt<'_>,
    cache_key: String,
    norm_query: String,
    payload_json: String,
    has_private: Option<bool>,
) -> AppResult<()> {
    services::save_search_list_cache(
        &rt.state,
        cache_key,
        norm_query,
        payload_json,
        has_private.unwrap_or(false),
    )
}

// ---------------------------------------------------------------------------
// Updates & rules
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "camelCase")]
pub async fn check_for_updates(
    rt: Rt<'_>,
    force_refresh: Option<bool>,
    from_inventory: Option<bool>,
) -> AppResult<Vec<UpdateItem>> {
    let items = if from_inventory.unwrap_or(false) {
        services::check_inventory_updates(&rt.state, force_refresh.unwrap_or(false)).await?
    } else {
        services::check_for_updates(&rt.state, force_refresh.unwrap_or(false)).await?
    };
    with_icons(&rt, items, |items, dir| {
        icon_codec::adapt_update_items(items, dir)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn check_watched_updates(
    rt: Rt<'_>,
    force_refresh: Option<bool>,
) -> AppResult<Vec<WatchUpdatedPayload>> {
    services::check_watched_updates(&rt.state, force_refresh.unwrap_or(true)).await
}

#[tauri::command]
pub async fn get_cached_updates(rt: Rt<'_>) -> AppResult<Vec<UpdateItem>> {
    let state = Arc::clone(&rt.state);
    blocking(move || {
        let mut items = services::get_cached_updates(&state)?;
        icon_codec::adapt_update_items(&mut items, &state.icons_dir());
        Ok(items)
    })
    .await
}

#[tauri::command]
pub fn get_update_rules(rt: Rt<'_>) -> AppResult<Vec<UpdateRule>> {
    services::get_update_rules(&rt.state)
}

#[tauri::command(rename_all = "camelCase")]
pub fn set_app_skip_version(
    rt: Rt<'_>,
    app_id: String,
    version: Option<String>,
) -> AppResult<bool> {
    services::set_app_skip_version(&rt.state, app_id, version)
}

#[tauri::command(rename_all = "camelCase")]
pub fn set_app_frozen(rt: Rt<'_>, app_id: String, is_frozen: bool) -> AppResult<bool> {
    services::set_app_frozen(&rt.state, app_id, is_frozen)
}

#[tauri::command(rename_all = "camelCase")]
pub fn set_app_hidden(rt: Rt<'_>, app_id: String, is_hidden: bool) -> AppResult<bool> {
    services::set_app_hidden(&rt.state, app_id, is_hidden)
}

#[test]
fn icon_cycle_commands_keep_small_futures() {
    // IPC 多层包装会放大 Future 的栈占用，给 Windows 默认 1 MiB 栈留出余量。
    fn check<F>(name: &str, _: impl FnOnce(Rt<'static>, String) -> F) {
        let size = std::mem::size_of::<F>();
        assert!(size < 16 * 1024, "{name} future uses {size} bytes");
    }
    check("cycle_app_icon", cycle_app_icon);
    check("restore_or_fetch_icon_cycle", restore_or_fetch_icon_cycle);
}
