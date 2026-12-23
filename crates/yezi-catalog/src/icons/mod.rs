//! 统一图标深模块：探测（SimpleIcons / Git Trees / README）、图片嗅探、
//! 轮换状态机（`AppIconCycle`）与本地磁盘缓存/LRU 持久化。

mod cache;
mod confirmed;
mod cycle;
mod fetch;
pub use yezi_model::image_sniff;
mod lanes;
mod probe;
mod quota_throttle;
mod service;

#[cfg(test)]
mod cycle_db_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use cache::{
    base64_decode, cache_icon_url_shared, hash_icon_candidate_filenames, load_or_new_cycle,
    load_split_cached_path, write_icon_file, IconRef, KNOWN_ICON_EXTS,
};
pub use cache::{enforce_icon_quota_lru, prune_icon_dir, prune_icon_dir_with_inventory};
pub(crate) use cache::{find_cached_icon_by_url, read_valid_image_file, spawn_cache_selected_icon};
#[cfg(test)]
pub(crate) use confirmed::materialize_icons_inline;
pub use confirmed::{
    apply_icon_cache_heals, materialize_icons, patch_core_icons, plan_pending_icons,
    resolve_and_patch_icons, resolve_icons_offloaded, ConfirmedIconPlan, DeferredIcon,
    IconCacheHeal, IconCoord, PendingIcon, ResolvedIcons,
};
pub(crate) use confirmed::{IconCycleIndex, IconPlanBatch};
pub(crate) use cycle::is_official_icon;
pub use cycle::{
    adopt_probe_cache_file, apply_detail_icon_resolution, fill_probe_slot, first_available_level,
    hash_icon_filename, is_cycle_restore_fresh, is_fallback_for_level, is_icon_fresh,
    merge_detail_icon, next_cycle_level, owner_repo_for_new_cycle, pick_detail_icon_with_level,
    resolve_icon_coord, seal_cycle_selection, seal_empty_selection, source_for_level,
    DetailIconResolution, ProbeIconLevel, ICON_TTL_SECS,
};
pub use fetch::{
    emit_icon_ready, fetch_icons_stream, icon_key, icon_ready_payload, IconFetchCtx, IconFetchJob,
    IconReadyPayload, RepoCoord,
};
pub(crate) use fetch::{
    is_body_image_url, level_for_detail_icon, probe_l2_simple, probe_live_branch, probe_single_live,
};
pub use image_sniff::{
    detect_image_mime, infer_ext_from_url, is_valid_image, mime_to_ext, resolve_ext,
    sniff_image_mime, url_ext_allowed, url_path_ext,
};
#[cfg(test)]
pub(crate) use lanes::record_stream_hit_with;
pub(crate) use lanes::{iconless_key, is_known_iconless};
pub use lanes::{
    spawn_icon_fetch_lane, spawn_starred_icon_stream, IconEventSink, IconLane, LaneGenerations,
};
pub(crate) use probe::{remember_repo_default_branch, verify_custom_icon_d8, ProbedIcon};
pub(crate) use quota_throttle::QuotaThrottle;
#[cfg(test)]
pub(crate) use service::get_or_fetch_icon_in;
pub use service::{
    cycle_app_icon, get_or_fetch_icon, restore_or_fetch_icon_cycle, IconCycleResult, IconHit,
};
