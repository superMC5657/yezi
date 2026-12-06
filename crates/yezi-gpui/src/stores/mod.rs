//! 应用全局 GPUI 状态 Store 集合。

pub mod icon_store;

pub use icon_store::{
    compare_icon_priority, is_local_image_path, is_pure_level, is_remote_http_url,
    normalize_icon_id, AdmitIconHitArgs, AdmitIconHitResult, AdmitRejectReason, AssetImageCache,
    IconEntry, IconGateOverride, IconStore, ASSEMBLED_ROW_ICON_QUEUE_CAP, ASSET_CACHE_MAX_ENTRIES,
    ICON_PRELOAD_BACKOFF_SECS, ICON_STORE_MAX_ENTRIES,
};
