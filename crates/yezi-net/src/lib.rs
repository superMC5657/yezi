//! YeZi Layer 1 跨平台网络、配置、日志、代理、镜像、Forge HTTP 与事件/信号基础设施（ADR-0037）：
//! 零数据库（`rusqlite`）、零 UI 依赖，供桌面端与未来移动端（iOS / Android）共用。

pub mod app_dirs;
pub mod client_registry;
pub mod config;
pub mod context;
pub mod events;
pub mod executor;
pub mod forge;
pub mod log_support;
pub mod minisign_util;
pub mod mirror;
pub mod proxy;
pub mod signals;
pub mod singleflight;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod z_log;

pub use app_dirs::{
    resolve_default_app_data_dir, resolve_platform_app_data_dir,
    resolve_platform_app_data_dir_for_os, RuntimePaths,
};
pub use signals::{
    check_auth_expired, check_auth_expired_with, extract_rate_limit_headers, notify_auth_expired,
    notify_rate_limit, notify_rate_limit_with, probe_and_announce_rate_limit,
    probe_and_announce_rate_limit_with, shared_http_client, RuntimeSignals,
};

pub use yezi_model::{
    evict_oldest_by_order, models, now_ms, now_secs, sha256_digest_hex, verify_sha256_str,
};

pub mod lifecycle;
