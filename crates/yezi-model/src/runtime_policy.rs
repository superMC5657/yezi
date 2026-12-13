//! 跨层只读运行时策略快照（零 IO / 零网络 / 零 DB）：
//! `yezi-net` 将外部 `config.toml` 覆写合并到内置 `config/yezi.toml` 后将持久层所需标量策略同步至此，
//! 使 `yezi-db` / `yezi-recommend` 无需依赖 `yezi-net`、`reqwest` 或 `tokio`。

use crate::license::LicenseGateConfig;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};

pub const DEFAULT_DETAIL_TTL_MINUTES: i64 = 60;
pub const DEFAULT_ASSET_MAX_MB: u64 = 500;
pub const DEFAULT_ASSET_MAX_FILES: usize = 2000;
pub const DEFAULT_SEARCH_HISTORY_LIMIT: usize = 20;
pub const DEFAULT_VIEW_HISTORY_LIMIT: usize = 1000;
/// 默认安装包最小体积门禁（500 KiB，按 1024 字节换算）；运行期由配置中枢经 [`set_installer_min_size_bytes`] 覆写。
pub const DEFAULT_INSTALLER_MIN_SIZE_KB: u64 = 500;
pub const DEFAULT_INSTALLER_MIN_SIZE_BYTES: u64 = DEFAULT_INSTALLER_MIN_SIZE_KB * 1024;
pub const DEFAULT_CATALOG_SOURCE_URL: &str =
    "https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json";

static INSTALLER_MIN_SIZE_BYTES: AtomicU64 = AtomicU64::new(DEFAULT_INSTALLER_MIN_SIZE_BYTES);

/// 同步配置层解析出的安装包最小体积门禁字节数。
pub fn set_installer_min_size_bytes(bytes: u64) {
    INSTALLER_MIN_SIZE_BYTES.store(bytes, Ordering::Relaxed);
}

/// 读取当前生效的安装包最小体积门禁字节数。
pub fn installer_min_size_bytes() -> u64 {
    INSTALLER_MIN_SIZE_BYTES.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbRuntimePolicy {
    pub detail_ttl_minutes: i64,
    pub asset_max_mb: u64,
    pub asset_max_files: usize,
    pub search_history_limit: usize,
    pub view_history_limit: usize,
    pub strict_errors: bool,
    pub default_catalog_source_url: String,
    pub license_gate: LicenseGateConfig,
}

impl Default for DbRuntimePolicy {
    fn default() -> Self {
        Self {
            detail_ttl_minutes: DEFAULT_DETAIL_TTL_MINUTES,
            asset_max_mb: DEFAULT_ASSET_MAX_MB,
            asset_max_files: DEFAULT_ASSET_MAX_FILES,
            search_history_limit: DEFAULT_SEARCH_HISTORY_LIMIT,
            view_history_limit: DEFAULT_VIEW_HISTORY_LIMIT,
            strict_errors: true,
            default_catalog_source_url: DEFAULT_CATALOG_SOURCE_URL.to_string(),
            license_gate: LicenseGateConfig::default(),
        }
    }
}

static DB_RUNTIME_POLICY: OnceLock<RwLock<DbRuntimePolicy>> = OnceLock::new();

fn policy_lock() -> &'static RwLock<DbRuntimePolicy> {
    DB_RUNTIME_POLICY.get_or_init(|| RwLock::new(DbRuntimePolicy::default()))
}

/// 读取当前持久层生效策略快照（未同步前返回与内置 `config/yezi.toml` 对齐的基线默认值）。
pub fn get_db_runtime_policy() -> DbRuntimePolicy {
    policy_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|p| p.into_inner().clone())
}

/// 由 `yezi-net::config` 在合并外部配置后写入当前持久层生效策略快照。
pub fn sync_db_runtime_policy(policy: DbRuntimePolicy) {
    if let Ok(mut guard) = policy_lock().write() {
        *guard = policy;
    }
}
