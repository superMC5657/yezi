//! YeZi Layer 0 纯类型、纯函数与运行时策略快照底座（ADR-0037）：
//! 零数据库、零网络、零 IO、零 UI 依赖，供桌面端（Tauri / GPUI）与未来移动端（iOS / Android）所有下层 Crate 共用。
//! 唯一的进程级可变状态是 [`runtime_policy`] 中由 `yezi-net` 配置加载写入的只读策略快照。

pub mod alternatives;
pub mod asset_kind;
pub mod catalog_models;
pub mod channel;
pub mod collections;
pub mod coord;
pub mod date_utils;
pub mod deeplink;
mod detected_os;
pub mod digest;
pub mod fetch_error;
pub mod github_meta;
pub mod homepage;
pub mod icon_meta;
pub mod image_sniff;
pub mod installed_view;
pub mod launchpad_models;
pub mod license;
pub mod models;
pub mod path_utils;
pub mod runtime_policy;
pub mod scan_dirs;
pub mod share;
pub mod version;

pub use asset_kind::AssetKind;
pub use catalog_models::{
    clean_catalog_platforms, is_placeholder_description, is_placeholder_license,
    is_placeholder_version, resolve_platforms_catalog_first, AppRepoCoordinates, CatalogItem,
    GitHubAssetResponse, GitHubLicense, GitHubReleaseResponse, GitHubRepoResponse,
    GitHubUserResponse,
};
pub use channel::ReleaseChannel;
pub use collections::evict_oldest_by_order;
pub use coord::{
    app_id_lookup_keys, canonical_app_id, canonical_app_id_from_parts, canonical_lookup_id,
    repo_lookup_keys, ForgeType, RepoRef, RepositoryUrlParser, UniversalRepoCoord,
};
pub use date_utils::{now_ms, now_secs};
pub use detected_os::DetectedOs;
pub use digest::{sha256_digest_hex, verify_sha256_str};
pub use fetch_error::{FetchErrorKind, FetchFailure};
pub use github_meta::{is_valid_github_username, validate_github_username};
pub use license::{normalize_license_token, LicenseGateConfig, DEFAULT_LICENSE_ALLOWLIST};
pub use version::{is_node_pm_install_method, is_version_newer};

#[cfg(test)]
mod domain27_shared_tests;
