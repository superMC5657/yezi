use serde::{Deserialize, Serialize};

use super::license_gate::{validate_embedded_license_gate, DEFAULT_LICENSE_ALLOWLIST};

/// 编译期锁定策略配置：声明哪些配置段或字段路径在编译期锁死（忽略外部 `config.toml` 覆写）。
/// 本段自身恒取编译期嵌入值，外部 `config.toml` 不可修改。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompileLocksConfig {
    #[serde(default = "default_compile_locks")]
    pub locked: Vec<String>,
}

fn default_compile_locks() -> Vec<String> {
    vec![
        "app".to_string(),
        "license_gate".to_string(),
        "launchpad".to_string(),
        "trends".to_string(),
        "site".to_string(),
        "updater".to_string(),
    ]
}

impl Default for CompileLocksConfig {
    fn default() -> Self {
        Self {
            locked: default_compile_locks(),
        }
    }
}

/// 应用唯一标识与发布通道配置（默认在 `[compile_locks]` 锁定）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_app_identifier")]
    pub identifier: String,
    #[serde(default = "default_app_channel")]
    pub channel: String,
}

fn default_app_identifier() -> String {
    "com.yezi.app".to_string()
}

fn default_app_channel() -> String {
    "stable".to_string()
}

impl AppConfig {
    /// 规范化通道名（仅接受 `"stable"` / `"preview"`，忽略首尾空白与大小写）。
    pub fn parse_channel(raw: &str) -> Option<&'static str> {
        let lower = raw.trim().to_ascii_lowercase();
        match lower.as_str() {
            "stable" => Some("stable"),
            "preview" => Some("preview"),
            _ => None,
        }
    }

    /// 是否处于预览通道（数据目录带 `.preview` 后缀且不注册 `yezi://` 协议）。
    pub fn is_preview(&self) -> bool {
        self.channel.trim().eq_ignore_ascii_case("preview")
    }

    /// 是否处于正式通道（与稳定版共用数据目录并允许注册 `yezi://` 协议）。
    pub fn is_stable(&self) -> bool {
        self.channel.trim().eq_ignore_ascii_case("stable")
    }

    /// 返回按通道区分后的数据目录标识（`preview` 为 `<identifier>.preview`）。
    pub fn effective_identifier(&self) -> String {
        let base = self.identifier.trim();
        let id = if base.is_empty() {
            "com.yezi.app"
        } else {
            base
        };
        if self.is_preview() {
            format!("{id}.preview")
        } else {
            id.to_string()
        }
    }

    /// 按显式通道名派生副本（仅接受 `"stable"` / `"preview"`；未知值安全回退为 `"preview"`，
    /// 避免误用正式版数据目录或抢占 `yezi://` 协议）。
    pub fn with_channel(&self, channel: &str) -> Self {
        let resolved = Self::parse_channel(channel).unwrap_or("preview");
        Self {
            identifier: self.identifier.clone(),
            channel: resolved.to_string(),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            identifier: default_app_identifier(),
            channel: default_app_channel(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub compile_locks: CompileLocksConfig,
    #[serde(default)]
    pub app: AppConfig,
    #[serde(default)]
    pub runtime: RuntimeConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub network: NetworkConfig,
    #[serde(default)]
    pub limits: LimitsConfig,
    #[serde(default)]
    pub oauth: OauthConfig,
    #[serde(default)]
    pub catalog: CatalogConfig,
    #[serde(default)]
    pub license_gate: LicenseGateConfig,
    #[serde(default)]
    pub launchpad: LaunchpadConfig,
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(default)]
    pub trends: TrendsConfig,
    #[serde(default)]
    pub site: SiteConfig,
    #[serde(default)]
    pub updater: UpdaterConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RuntimeConfig {
    #[serde(default = "default_strict_errors")]
    pub strict_errors: bool,
}

fn default_strict_errors() -> bool {
    cfg!(debug_assertions)
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            strict_errors: default_strict_errors(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CacheConfig {
    #[serde(default = "default_detail_ttl_minutes")]
    pub detail_ttl_minutes: i64,
    #[serde(default = "default_asset_max_mb")]
    pub asset_max_mb: u64,
    #[serde(default = "default_asset_max_files")]
    pub asset_max_files: usize,
}

fn default_detail_ttl_minutes() -> i64 {
    60
}

fn default_asset_max_mb() -> u64 {
    500
}

fn default_asset_max_files() -> usize {
    2000
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            detail_ttl_minutes: default_detail_ttl_minutes(),
            asset_max_mb: default_asset_max_mb(),
            asset_max_files: default_asset_max_files(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkConfig {
    #[serde(default = "default_connect_timeout_seconds")]
    pub connect_timeout_seconds: u64,
    #[serde(default = "default_download_timeout_seconds")]
    pub download_timeout_seconds: u64,
    #[serde(default = "default_chunk_timeout_seconds")]
    pub chunk_timeout_seconds: u64,
    #[serde(default = "default_api_timeout_seconds")]
    pub api_timeout_seconds: u64,
    #[serde(default = "default_ping_timeout_ms")]
    pub ping_timeout_ms: u64,
    #[serde(default = "default_mirror_url")]
    pub default_mirror_url: String,
}

fn default_connect_timeout_seconds() -> u64 {
    15
}
fn default_download_timeout_seconds() -> u64 {
    300
}
fn default_chunk_timeout_seconds() -> u64 {
    30
}
fn default_api_timeout_seconds() -> u64 {
    12
}
fn default_ping_timeout_ms() -> u64 {
    4000
}
fn default_mirror_url() -> String {
    "https://gh-proxy.com".to_string()
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            connect_timeout_seconds: default_connect_timeout_seconds(),
            download_timeout_seconds: default_download_timeout_seconds(),
            chunk_timeout_seconds: default_chunk_timeout_seconds(),
            api_timeout_seconds: default_api_timeout_seconds(),
            ping_timeout_ms: default_ping_timeout_ms(),
            default_mirror_url: default_mirror_url(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitsConfig {
    #[serde(default = "default_search_history_limit")]
    pub search_history_limit: usize,
    #[serde(default = "default_view_history_limit")]
    pub view_history_limit: usize,
    #[serde(default = "default_online_search_page_size")]
    pub online_search_page_size: usize,
    /// 有效安装包资产最小体积门禁（KB，默认 500KB，按 1024 字节换算）。
    #[serde(default = "default_installer_min_size_kb")]
    pub installer_min_size_kb: u64,
    /// 统一图标补探配置（搜索与趋势共用收敛，与趋势 `buffered(5)` 对齐）。
    #[serde(default)]
    pub icon_fetch: IconFetchConfig,
}

/// 统一图标补探配置（`limits.icon_fetch`）。
/// 默认：`pool=5 / total_timeout_secs=15`。
/// 快慢超时经 `network.api_timeout_seconds` 统一配置；整批总量按页伸缩。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IconFetchConfig {
    #[serde(default = "default_icon_fetch_pool")]
    pub pool: usize,
    #[serde(default = "default_icon_fetch_total_timeout_secs")]
    pub total_timeout_secs: u64,
}

fn default_icon_fetch_pool() -> usize {
    5
}
fn default_icon_fetch_total_timeout_secs() -> u64 {
    15
}

impl Default for IconFetchConfig {
    fn default() -> Self {
        Self {
            pool: default_icon_fetch_pool(),
            total_timeout_secs: default_icon_fetch_total_timeout_secs(),
        }
    }
}

fn default_search_history_limit() -> usize {
    20
}
fn default_view_history_limit() -> usize {
    1000
}
fn default_online_search_page_size() -> usize {
    20
}
fn default_installer_min_size_kb() -> u64 {
    500
}

/// 在线搜索分页钳制边界：前后端统一钳制 1-50。
pub const ONLINE_SEARCH_PER_PAGE_MIN: usize = 1;
pub const ONLINE_SEARCH_PER_PAGE_MAX: usize = 50;

impl LimitsConfig {
    /// 在线搜索 `per_page` 归一化：None=默认 `online_search_page_size`，其余钳制 1-50。
    pub fn clamp_online_search_per_page(&self, per_page: Option<u32>) -> usize {
        match per_page {
            None => self.online_search_page_size.max(ONLINE_SEARCH_PER_PAGE_MIN),
            Some(n) => (n as usize).clamp(ONLINE_SEARCH_PER_PAGE_MIN, ONLINE_SEARCH_PER_PAGE_MAX),
        }
    }

    /// 在线搜索 `page` 归一化：None/0=第 1 页，其余保持原值（下限 1）。
    pub fn normalize_online_search_page(page: Option<u32>) -> u32 {
        match page {
            None | Some(0) => 1,
            Some(n) => n,
        }
    }

    /// 有效安装包资产最小体积门禁（字节，按 `1 KB = 1024 B` 换算）。
    pub fn installer_min_size_bytes(&self) -> u64 {
        self.installer_min_size_kb.saturating_mul(1024)
    }
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            search_history_limit: default_search_history_limit(),
            view_history_limit: default_view_history_limit(),
            online_search_page_size: default_online_search_page_size(),
            installer_min_size_kb: default_installer_min_size_kb(),
            icon_fetch: IconFetchConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OauthConfig {
    #[serde(default = "default_oauth_client_id")]
    pub default_client_id: String,
}

fn default_oauth_client_id() -> String {
    // 与嵌入 config.toml [oauth] default_client_id 同值，供外部文件缺段时回退。
    "Ov23lik0b7fDGMLTiOYH".to_string()
}

impl Default for OauthConfig {
    fn default() -> Self {
        Self {
            default_client_id: default_oauth_client_id(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogConfig {
    #[serde(default = "default_local_path")]
    pub local_path: String,
    #[serde(default = "default_source_url")]
    pub default_source_url: String,
    #[serde(default = "default_catalog_submit_issue_url")]
    pub submit_issue_url: String,
}

fn default_local_path() -> String {
    "catalog.json".to_string()
}

fn default_source_url() -> String {
    "https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json".to_string()
}

fn default_catalog_submit_issue_url() -> String {
    "https://github.com/superMC5657/yezi-catalog/issues/new".to_string()
}

impl Default for CatalogConfig {
    fn default() -> Self {
        Self {
            local_path: default_local_path(),
            default_source_url: default_source_url(),
            submit_issue_url: default_catalog_submit_issue_url(),
        }
    }
}

/// 广场（Launchpad）独立静态清单与投稿入口（默认在 `[compile_locks]` 锁定）：与 `[catalog]` 物理隔离，
/// 清单只进 `launchpad_feed_cache`，永不写入 `catalog_apps` / `custom_apps`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaunchpadConfig {
    #[serde(default = "default_launchpad_source_url")]
    pub default_source_url: String,
    #[serde(default = "default_launchpad_discussions_repo")]
    pub discussions_repo: String,
    #[serde(default = "default_launchpad_submit_issue_url")]
    pub submit_issue_url: String,
    #[serde(default = "default_launchpad_submit_web_url")]
    pub submit_web_url: String,
}

fn default_launchpad_source_url() -> String {
    "https://raw.githubusercontent.com/superMC5657/yezi-launchpad/main/launchpad.json".to_string()
}

fn default_launchpad_discussions_repo() -> String {
    "superMC5657/yezi-launchpad".to_string()
}

fn default_launchpad_submit_issue_url() -> String {
    "https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml"
        .to_string()
}

fn default_launchpad_submit_web_url() -> String {
    "https://yezi-web.pages.dev/launchpad/submit".to_string()
}

impl Default for LaunchpadConfig {
    fn default() -> Self {
        Self {
            default_source_url: default_launchpad_source_url(),
            discussions_repo: default_launchpad_discussions_repo(),
            submit_issue_url: default_launchpad_submit_issue_url(),
            submit_web_url: default_launchpad_submit_web_url(),
        }
    }
}

/// 本地日志滚动与留存配额（支持外部 `config.toml` 覆写，零值或非法值回退编译期默认）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoggingConfig {
    #[serde(default = "default_logging_keep_days")]
    pub keep_days: u64,
    #[serde(default = "default_logging_max_total_mb")]
    pub max_total_mb: u64,
    #[serde(default = "default_logging_max_single_file_mb")]
    pub max_single_file_mb: u64,
    #[serde(default = "default_logging_rotation_keep_count")]
    pub rotation_keep_count: usize,
}

fn default_logging_keep_days() -> u64 {
    14
}
fn default_logging_max_total_mb() -> u64 {
    25
}
fn default_logging_max_single_file_mb() -> u64 {
    5
}
fn default_logging_rotation_keep_count() -> usize {
    5
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            keep_days: default_logging_keep_days(),
            max_total_mb: default_logging_max_total_mb(),
            max_single_file_mb: default_logging_max_single_file_mb(),
            rotation_keep_count: default_logging_rotation_keep_count(),
        }
    }
}

/// 趋势榜聚合源配置（默认在 `[compile_locks]` 锁定，同步约束 SSRF 白名单与代理豁免）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendsConfig {
    #[serde(default = "default_trends_doforce_url")]
    pub doforce_url: String,
}

fn default_trends_doforce_url() -> String {
    "https://trend.doforce.dpdns.org/repo".to_string()
}

impl Default for TrendsConfig {
    fn default() -> Self {
        Self {
            doforce_url: default_trends_doforce_url(),
        }
    }
}

/// 官网与主仓库坐标配置（默认在 `[compile_locks]` 锁定，防外部配置篡改跳转与更新回退目标）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SiteConfig {
    #[serde(default = "default_site_web_base_url")]
    pub web_base_url: String,
    #[serde(default = "default_site_app_repo")]
    pub app_repo: String,
}

fn default_site_web_base_url() -> String {
    "https://yezi-web.pages.dev".to_string()
}

fn default_site_app_repo() -> String {
    "superMC5657/yezi".to_string()
}

impl Default for SiteConfig {
    fn default() -> Self {
        Self {
            web_base_url: default_site_web_base_url(),
            app_repo: default_site_app_repo(),
        }
    }
}

/// 客户端纯 Rust 自更新配置（默认在 `[compile_locks]` 锁定，防外部配置替换验签公钥或更新源）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdaterConfig {
    #[serde(default = "default_updater_pubkey")]
    pub pubkey: String,
    #[serde(default = "default_updater_endpoints_stable")]
    pub endpoints_stable: Vec<String>,
    #[serde(default = "default_updater_endpoints_preview")]
    pub endpoints_preview: Vec<String>,
}

fn default_updater_pubkey() -> String {
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDUyRUJERDNDQTE5RTU0RkMKUldUOFZKNmhQTjNyVWt3WjJxRnJleU9HbjlURHR6bDJ5WlpVY0RLamxveGYvRDF0NHBjQmRna1gK".to_string()
}

fn default_updater_endpoints_stable() -> Vec<String> {
    vec![
        "https://gh-proxy.com/https://github.com/superMC5657/yezi/releases/latest/download/latest-cn.json".to_string(),
        "https://github.com/superMC5657/yezi/releases/latest/download/latest.json".to_string(),
    ]
}

/// 预览清单托管在固定 tag `gpui-preview-latest`：GitHub `/releases/latest/` 永不解析 prerelease。
fn default_updater_endpoints_preview() -> Vec<String> {
    vec![
        "https://gh-proxy.com/https://github.com/superMC5657/yezi/releases/download/gpui-preview-latest/latest-preview-cn.json".to_string(),
        "https://github.com/superMC5657/yezi/releases/download/gpui-preview-latest/latest-preview.json".to_string(),
    ]
}

impl UpdaterConfig {
    /// 按 `[app].channel` 选择对应通道的更新清单端点列表。
    pub fn endpoints_for_channel(&self, app: &AppConfig) -> &[String] {
        self.endpoints_for_channel_name(&app.channel)
    }

    /// 按通道名（`"preview"` / `"stable"`）选择对应的更新清单端点列表。
    pub fn endpoints_for_channel_name(&self, channel: &str) -> &[String] {
        if channel.trim().eq_ignore_ascii_case("preview") {
            &self.endpoints_preview
        } else {
            &self.endpoints_stable
        }
    }
}

impl Default for UpdaterConfig {
    fn default() -> Self {
        Self {
            pubkey: default_updater_pubkey(),
            endpoints_stable: default_updater_endpoints_stable(),
            endpoints_preview: default_updater_endpoints_preview(),
        }
    }
}

/// 开源协议门禁配置（默认在 `[compile_locks]` 锁定；解锁后经防呆校验回退编译期基线）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LicenseGateConfig {
    #[serde(default = "default_license_gate_enabled")]
    pub enabled: bool,
    #[serde(default = "default_license_gate_allowed")]
    pub allowed: Vec<String>,
}

fn default_license_gate_enabled() -> bool {
    true
}

fn default_license_gate_allowed() -> Vec<String> {
    DEFAULT_LICENSE_ALLOWLIST
        .iter()
        .map(|s| s.to_string())
        .collect()
}

impl Default for LicenseGateConfig {
    fn default() -> Self {
        Self {
            enabled: default_license_gate_enabled(),
            allowed: default_license_gate_allowed(),
        }
    }
}

/// 编译期内置收录清单 JSON（供配置回退与 DB 迁移离线校正共用）。
pub fn embedded_catalog_json() -> &'static str {
    include_str!("../../../../catalog.json")
}

impl CatalogConfig {
    /// 解析 catalog.json 的真实有效路径：依据 `config.toml [catalog] local_path`。
    /// 路径存在即返回；不存在即返回 None，由调用方回退编译期内置清单。
    pub fn resolve_local_path(&self) -> Option<std::path::PathBuf> {
        let configured = std::path::Path::new(&self.local_path);
        if configured.is_file() {
            return Some(configured.to_path_buf());
        }
        #[cfg(any(test, feature = "test-isolated-config"))]
        if configured.is_relative() {
            let candidate = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(configured);
            if candidate.is_file() {
                return Some(candidate);
            }
        }

        None
    }

    /// 外部 `config.toml` 载入时把相对 `local_path` 锚定到该文件所在目录（绝对路径，不依赖进程 CWD）。
    /// 编译期嵌入默认值按 CWD 相对语义解析。
    pub(super) fn rebase_local_path(&mut self, config_dir: &std::path::Path) {
        let configured = std::path::Path::new(&self.local_path);
        if configured.is_relative() {
            self.local_path = config_dir.join(configured).to_string_lossy().into_owned();
        }
    }

    /// 读取本地收录清单内容：优先使用配置的 local_path 文件；
    /// 文件缺失或为空时使用编译期内置清单。
    pub fn load_catalog_json(&self) -> String {
        if let Some(path) = self.resolve_local_path() {
            if let Ok(content) = std::fs::read_to_string(&path) {
                if !content.trim().is_empty() {
                    return content;
                }
            }
        }
        embedded_catalog_json().to_string()
    }

    /// 读取并反序列化本地收录清单应用列表（使用配置的 local_path）
    pub fn load_catalog_items<T: serde::de::DeserializeOwned>(&self) -> Option<Vec<T>> {
        let json = self.load_catalog_json();
        serde_json::from_str(&json).ok()
    }
}

impl Default for ProjectConfig {
    fn default() -> Self {
        let cfg: Self = toml::from_str(super::EMBEDDED_CONFIG).unwrap_or_else(|e| {
            super::push_startup_warning(format!("embedded config.toml parse failed: {}", e));
            Self {
                compile_locks: CompileLocksConfig::default(),
                app: AppConfig::default(),
                runtime: RuntimeConfig::default(),
                cache: CacheConfig::default(),
                network: NetworkConfig::default(),
                limits: LimitsConfig::default(),
                oauth: OauthConfig::default(),
                catalog: CatalogConfig::default(),
                license_gate: LicenseGateConfig::default(),
                launchpad: LaunchpadConfig::default(),
                logging: LoggingConfig::default(),
                trends: TrendsConfig::default(),
                site: SiteConfig::default(),
                updater: UpdaterConfig::default(),
            }
        });
        if let Err(msg) = validate_embedded_license_gate(&cfg.license_gate) {
            panic!("{}", msg);
        }
        cfg
    }
}
