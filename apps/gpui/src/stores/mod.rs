//! 应用全局 GPUI 状态 Store 集合。

pub mod app_event;
pub mod app_store;
pub mod catalog_store;
pub mod download_store;
pub mod icon_store;
pub mod library_store;
pub(crate) mod local_image;
pub mod navigation;
pub mod platform_filter;
pub mod repo_enrich_cache;
pub mod search_store;
pub mod selectors;
pub mod starred_store;
mod view_dependencies;
pub(crate) use view_dependencies::Resource;

#[cfg(test)]
mod tests;

pub use app_event::{AppEvent, ToastSpec};
pub use app_store::{AppCardState, AppStore, EntryChange, EntryWrite};
pub use catalog_store::{CatalogStore, RecentViewsMask};
pub use download_store::{
    DownloadStore, DownloadTaskItem, DownloadTaskMeta, DownloadTaskMode, DownloadTaskStatus,
};
pub use icon_store::{
    compare_icon_priority, is_local_image_path, is_pure_level, is_remote_http_url,
    AdmitIconHitArgs, AdmitIconHitResult, AdmitRejectReason, AssetImageCache, IconEntry,
    IconGateOverride, IconStore, ASSEMBLED_ROW_ICON_QUEUE_CAP, ASSET_CACHE_MAX_ENTRIES,
    ICON_PRELOAD_BACKOFF_SECS, ICON_STORE_MAX_ENTRIES,
};
pub use library_store::{AppSettings, LibraryStore, UpdateFrequency, WatchNotifyFrequency};
pub use navigation::{
    resolve_view_target, DraftEditorIntro, DraftEditorTarget, InstallConfirmKind,
    InstallConfirmRequest, NavigationStore, OpenModal, ViewFocus, ViewTarget, ViewType, VIEW_TYPES,
};
pub use platform_filter::{
    format_platform_labels, is_platform_loading, is_summary_platform_loading, match_platform_set,
    match_platform_set_with_loading, normalize_loading_key, parse_selected_platforms_json,
    platform_load_state, select_list_lite_targets, serialize_selected_platforms_json,
    toggle_platform_set, PlatformCounts, PlatformFilterStore, PlatformId, PlatformLiteTarget,
    PlatformLoadState, LITE_TARGET_CAP, LOADING_SETTLE_MS, PLATFORM_IDS,
    UI_PREF_PLATFORM_FILTER_KEY,
};
pub use repo_enrich_cache::{
    fill_missing_from_prev, strip_catalog_annotations, RepoEnrichCache,
    REPO_ENRICH_CACHE_MAX_ENTRIES, REPO_ENRICH_CACHE_TTL_MS,
};
pub use search_store::{
    build_search_list_db_key, classify_online_error, normalize_search_query, OnlineSearchErrorKind,
    SearchListCache, SearchListHit, SearchListIndexEnvelope, SearchPageWrite, SearchStore,
    DEFAULT_ONLINE_PER_PAGE, SEARCH_LIST_DB_MAX_BYTES, SEARCH_LIST_FRESH_MS,
    SEARCH_LIST_MAX_ENTRIES, SEARCH_LIST_TTL_MS,
};
pub use selectors::{
    annotate_is_cataloged, annotate_online_cataloged, build_apps_by_id, build_catalog_id_set,
    classify_pending_bucket, custom_entry_to_summary, has_id_alias_match, host_platform,
    infer_installed_fallback_platforms, is_collected_status, is_local_library_status,
    merge_apps_for_platform_counts, resolve_installed_platform_rows, restamp_local_marks,
    row_alias_keys, select_favorites_view_apps, select_merged_catalog_apps,
    select_pending_group_counts, select_platform_counts, select_platform_filtered_apps,
    select_platform_filtered_installed, select_platform_filtered_updates, sidebar_favorites_count,
    sidebar_pending_count, sidebar_updates_count, InstalledPlatformRow, PendingBucket,
    PendingGroupCounts, SidebarUpdatesInput,
};
pub use starred_store::{
    is_private_starred_key, self_query_key, StarredCacheEnvelope, StarredOpts, StarredPageIds,
    StarredQueryMemory, StarredRestoredQuery, StarredSessionStore, StarredTarget,
    STARRED_L2_MAX_BYTES, STARRED_L2_MAX_PERSISTED_PAGES, STARRED_L2_MAX_PERSISTED_ROWS,
    STARRED_L2_TTL_MS, STARRED_OPTS_PREF_KEY, STARRED_PER_PAGE,
};
