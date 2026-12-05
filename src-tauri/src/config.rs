use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const EMBEDDED_CONFIG: &str = include_str!("../config.toml");

/// 编译期锁定策略配置：声明哪些配置段或字段路径在编译期锁死（忽略外部 `config.toml` 覆写）。
/// 本段自身恒取编译期嵌入值，外部 `config.toml` 不可修改。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompileLocksConfig {
    #[serde(default = "default_compile_locks")]
    pub locked: Vec<String>,
}

fn default_compile_locks() -> Vec<String> {
    vec![
        "license_gate".to_string(),
        "launchpad".to_string(),
        "trends".to_string(),
        "site".to_string(),
        "catalog.submit_issue_url".to_string(),
    ]
}

impl Default for CompileLocksConfig {
    fn default() -> Self {
        Self {
            locked: default_compile_locks(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub compile_locks: CompileLocksConfig,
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
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            search_history_limit: default_search_history_limit(),
            view_history_limit: default_view_history_limit(),
            online_search_page_size: default_online_search_page_size(),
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
    // 与嵌入 config.toml [oauth] default_client_id 两处同值：常量供外部文件缺段时回退，
    // 嵌入字面量供正常启动读取；一致性由
    // `serde_field_defaults_match_embedded_baseline` 逐项校验锁定。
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
    "../catalog.json".to_string()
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

/// 编译期默认开源协议许可名单（运行时源为嵌入的 `config.toml`）。
pub const DEFAULT_LICENSE_ALLOWLIST: &[&str] = &[
    "MIT",
    "ISC",
    "APACHE-2.0",
    "APACHE-1.1",
    "GPL-2.0",
    "GPL-2.0-ONLY",
    "GPL-2.0-OR-LATER",
    "GPL-3.0",
    "GPL-3.0-ONLY",
    "GPL-3.0-OR-LATER",
    "LGPL-2.0",
    "LGPL-2.0-ONLY",
    "LGPL-2.0-OR-LATER",
    "LGPL-2.1",
    "LGPL-2.1-ONLY",
    "LGPL-2.1-OR-LATER",
    "LGPL-3.0",
    "LGPL-3.0-ONLY",
    "LGPL-3.0-OR-LATER",
    "AGPL-3.0",
    "AGPL-3.0-ONLY",
    "AGPL-3.0-OR-LATER",
    "BSD-2-CLAUSE",
    "BSD-3-CLAUSE",
    "MPL-2.0",
    "MPL-1.1",
    "MPL-1.0",
    "MS-PL",
    "MS-RL",
    "UNLICENSE",
    "ZLIB",
    "ARTISTIC-2.0",
    "EPL-1.0",
    "EPL-2.0",
    "CDDL-1.0",
    "OSL-3.0",
    "AFL-3.0",
];

/// 编译期校验嵌入配置 `[license_gate]` 段：开启且显式配置 `allowed` 时不可为空。
const fn embedded_gate_section_valid(config: &str) -> bool {
    let bytes = config.as_bytes();
    let len = bytes.len();
    let header: &[u8] = b"[license_gate]";
    let hlen = header.len();
    let mut section_start: Option<usize> = None;
    let mut i = 0;
    while i + hlen <= len {
        let mut k = 0;
        while k < hlen && bytes[i + k] == header[k] {
            k += 1;
        }
        if k == hlen {
            section_start = Some(i + hlen);
            break;
        }
        i += 1;
    }
    let start = match section_start {
        Some(s) => s,
        None => return true,
    };
    let mut end = len;
    let mut j = start;
    while j < len {
        if bytes[j] == b'[' && (bytes[j - 1] == b'\n' || bytes[j - 1] == b'\r') {
            end = j;
            break;
        }
        j += 1;
    }
    let mut enabled = true;
    if let Some(pos) = find_bytes(bytes, start, end, b"enabled") {
        let mut p = pos + 7;
        while p < end && bytes[p] != b'=' && bytes[p] != b'\n' {
            p += 1;
        }
        if p < end && bytes[p] == b'=' {
            p += 1;
            while p < end && (bytes[p] == b' ' || bytes[p] == b'\t') {
                p += 1;
            }
            if p + 5 <= end
                && bytes[p] == b'f'
                && bytes[p + 1] == b'a'
                && bytes[p + 2] == b'l'
                && bytes[p + 3] == b's'
                && bytes[p + 4] == b'e'
            {
                enabled = false;
            }
        }
    }
    if !enabled {
        return true;
    }
    let allowed_pos = match find_bytes(bytes, start, end, b"allowed") {
        Some(p) => p,
        None => return true,
    };
    let mut p = allowed_pos + 7;
    while p < end && bytes[p] != b'=' && bytes[p] != b'\n' {
        p += 1;
    }
    if p >= end || bytes[p] != b'=' {
        return true;
    }
    p += 1;
    while p < end && bytes[p] != b'[' && bytes[p] != b'\n' {
        p += 1;
    }
    if p >= end || bytes[p] != b'[' {
        return true;
    }
    p += 1;
    let mut in_quote: Option<u8> = None;
    let mut has_content = false;
    let mut found = false;
    while p < end {
        let b = bytes[p];
        match in_quote {
            None => {
                if b == b']' {
                    break;
                } else if b == b'"' || b == b'\'' {
                    in_quote = Some(b);
                    has_content = false;
                }
            }
            Some(q) => {
                if b == b'\\' {
                    if p + 1 < end {
                        has_content = true;
                        p += 1;
                    }
                } else if b == q {
                    if has_content {
                        found = true;
                    }
                    in_quote = None;
                } else if b != b' ' && b != b'\t' && b != b'\r' && b != b'\n' {
                    has_content = true;
                }
            }
        }
        p += 1;
    }
    found
}

/// 字节子串定位（供上方 `const` 扫描使用）。
const fn find_bytes(hay: &[u8], start: usize, end: usize, needle: &[u8]) -> Option<usize> {
    let nlen = needle.len();
    if nlen == 0 {
        return Some(start);
    }
    let mut i = start;
    while i + nlen <= end {
        let mut k = 0;
        while k < nlen && hay[i + k] == needle[k] {
            k += 1;
        }
        if k == nlen {
            return Some(i);
        }
        i += 1;
    }
    None
}

const _: () = assert!(
    embedded_gate_section_valid(EMBEDDED_CONFIG),
    "license_gate.allowed 为空/非法，请填OSI名单或显式 enabled=false"
);

/// 协议名归一（纯函数，门禁名单比对与嵌入配置校验共用）：
/// 去空白 → 大写 → 空格/下划线折 `-` → 尾 `+` 视为或后续版本。
pub(crate) fn normalize_license_token(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_uppercase().replace([' ', '_'], "-");
    if s.ends_with('+') {
        s.pop();
        if !s.ends_with("-OR-LATER") {
            s.push_str("-OR-LATER");
        }
    }
    s
}

/// 嵌入门禁运行时复核：`enabled=true` 且 `allowed` 为空或归一后无有效条目时
/// 返回固定文案错误，由 `ProjectConfig::default` 直接 panic，不回退基线。
fn validate_embedded_license_gate(gate: &LicenseGateConfig) -> Result<(), String> {
    if !gate.enabled {
        return Ok(());
    }
    let has_valid = gate
        .allowed
        .iter()
        .any(|a| !normalize_license_token(a).is_empty());
    if has_valid {
        Ok(())
    } else {
        Err("license_gate.allowed 为空/非法，请填OSI名单或显式 enabled=false".to_string())
    }
}

fn is_path_locked(locked: &[String], path: &str) -> bool {
    let target = path.trim();
    if target.is_empty() {
        return false;
    }
    locked.iter().any(|raw| {
        let entry = raw.trim();
        !entry.is_empty()
            && (entry == "*" || entry == target || target.starts_with(&format!("{entry}.")))
    })
}

fn get_json_path<'a>(root: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut cur = root;
    for seg in path.split('.') {
        cur = cur.as_object()?.get(seg)?;
    }
    Some(cur)
}

fn set_json_path(root: &mut serde_json::Value, path: &str, val: serde_json::Value) -> bool {
    let mut parts = path.split('.').peekable();
    let mut cur = root;
    while let Some(seg) = parts.next() {
        let Some(obj) = cur.as_object_mut() else {
            return false;
        };
        if parts.peek().is_none() {
            obj.insert(seg.to_string(), val);
            return true;
        }
        let Some(next) = obj.get_mut(seg) else {
            return false;
        };
        cur = next;
    }
    false
}

/// 递归将 `src` 中已在 `dst` 存在的键合并覆写到 `dst`（缺省键保留 `dst` 基线，未知键忽略）。
fn deep_merge_known_json(dst: &mut serde_json::Value, src: &serde_json::Value) {
    if let (Some(dst_map), Some(src_map)) = (dst.as_object_mut(), src.as_object()) {
        for (k, v) in src_map {
            if let Some(dst_child) = dst_map.get_mut(k) {
                deep_merge_known_json(dst_child, v);
            }
        }
    } else {
        *dst = src.clone();
    }
}

/// 解析外部 `config.toml` 并按编译期 `[compile_locks].locked` 清单将指定段/字段强制覆写为编译期嵌入值；
/// 外部未显式声明的段/字段沿用 `compiled` 基线，`[compile_locks]` 段自身恒锁，外部不一致直接忽略并记告警。
fn parse_and_lock_external_config(
    content: &str,
    compiled: &ProjectConfig,
) -> Result<(ProjectConfig, Vec<String>), String> {
    let ext_table: toml::Table = toml::from_str(content).map_err(|e| e.to_string())?;
    let mut ext_val = serde_json::to_value(ext_table).map_err(|e| e.to_string())?;
    let compiled_val = serde_json::to_value(compiled).map_err(|e| e.to_string())?;
    let mut warnings = Vec::new();

    if let Some(ext_locks) = ext_val
        .as_object_mut()
        .and_then(|obj| obj.remove("compile_locks"))
    {
        if let Some(compiled_locks) = compiled_val.get("compile_locks") {
            let mut merged_locks = compiled_locks.clone();
            deep_merge_known_json(&mut merged_locks, &ext_locks);
            if &merged_locks != compiled_locks {
                warnings.push("compile_locks runtime override ignored".to_string());
            }
        }
    }

    let mut merged = compiled_val.clone();
    deep_merge_known_json(&mut merged, &ext_val);

    if compiled
        .compile_locks
        .locked
        .iter()
        .any(|p| p.trim() == "*")
    {
        if merged != compiled_val {
            warnings.push("compile_locks wildcard '*' ignored external overrides".to_string());
        }
        return Ok((compiled.clone(), warnings));
    }

    for raw in &compiled.compile_locks.locked {
        let path = raw.trim();
        if path.is_empty() || path == "compile_locks" || path.starts_with("compile_locks.") {
            continue;
        }
        let Some(compiled_node) = get_json_path(&compiled_val, path) else {
            warnings.push(format!("compile_locks unknown path='{}'", path));
            continue;
        };
        let differs = get_json_path(&merged, path)
            .map(|ext_node| ext_node != compiled_node)
            .unwrap_or(true);
        if differs {
            warnings.push(format!("{} runtime override ignored", path));
            let _ = set_json_path(&mut merged, path, compiled_node.clone());
        }
    }

    let cfg = serde_json::from_value::<ProjectConfig>(merged).map_err(|e| e.to_string())?;
    Ok((cfg, warnings))
}

fn is_valid_https_url(raw: &str, require_domain_host: bool) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if !url.host_str().is_some_and(|h| !h.is_empty()) {
        return false;
    }
    if require_domain_host && crate::mirror::validate_custom_proxy(trimmed).is_err() {
        return false;
    }
    true
}

fn is_valid_repo_coord(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let mut parts = trimmed.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(owner), Some(repo), None) => !owner.is_empty() && !repo.is_empty(),
        _ => false,
    }
}

fn sanitize_https_field(
    field: &mut String,
    compiled: &str,
    name: &str,
    require_domain_host: bool,
    strip_trailing_slash: bool,
    warnings: &mut Vec<String>,
) {
    let candidate = field.trim();
    let normalized = if strip_trailing_slash {
        candidate.trim_end_matches('/')
    } else {
        candidate
    };
    if is_valid_https_url(normalized, require_domain_host) {
        *field = normalized.to_string();
    } else {
        warnings.push(format!(
            "{} invalid override ignored value='{}'",
            name,
            crate::log_support::sanitize_url(field)
        ));
        *field = compiled.to_string();
    }
}

fn sanitize_repo_field(field: &mut String, compiled: &str, name: &str, warnings: &mut Vec<String>) {
    if is_valid_repo_coord(field) {
        *field = field.trim().to_string();
    } else {
        warnings.push(format!(
            "{} invalid override ignored value='{}'",
            name, field
        ));
        *field = compiled.to_string();
    }
}

fn sanitize_nonzero<T: Copy + Default + PartialEq>(
    field: &mut T,
    compiled: T,
    name: &str,
    warnings: &mut Vec<String>,
) {
    if *field == T::default() {
        warnings.push(format!("{}=0 invalid override ignored", name));
        *field = compiled;
    }
}

/// 外部可覆写项防呆校验（fail-closed）：非法值回退编译期基线并记录脱敏后的启动告警。
fn sanitize_external_overrides(
    mut external: ProjectConfig,
    compiled: &ProjectConfig,
    warnings: &mut Vec<String>,
) -> ProjectConfig {
    sanitize_https_field(
        &mut external.network.default_mirror_url,
        &compiled.network.default_mirror_url,
        "network.default_mirror_url",
        true,
        true,
        warnings,
    );

    sanitize_nonzero(
        &mut external.logging.keep_days,
        compiled.logging.keep_days,
        "logging.keep_days",
        warnings,
    );
    sanitize_nonzero(
        &mut external.logging.max_total_mb,
        compiled.logging.max_total_mb,
        "logging.max_total_mb",
        warnings,
    );
    sanitize_nonzero(
        &mut external.logging.max_single_file_mb,
        compiled.logging.max_single_file_mb,
        "logging.max_single_file_mb",
        warnings,
    );
    sanitize_nonzero(
        &mut external.logging.rotation_keep_count,
        compiled.logging.rotation_keep_count,
        "logging.rotation_keep_count",
        warnings,
    );

    sanitize_https_field(
        &mut external.trends.doforce_url,
        &compiled.trends.doforce_url,
        "trends.doforce_url",
        true,
        false,
        warnings,
    );
    sanitize_https_field(
        &mut external.site.web_base_url,
        &compiled.site.web_base_url,
        "site.web_base_url",
        false,
        true,
        warnings,
    );
    sanitize_repo_field(
        &mut external.site.app_repo,
        &compiled.site.app_repo,
        "site.app_repo",
        warnings,
    );
    sanitize_https_field(
        &mut external.launchpad.default_source_url,
        &compiled.launchpad.default_source_url,
        "launchpad.default_source_url",
        false,
        false,
        warnings,
    );
    sanitize_repo_field(
        &mut external.launchpad.discussions_repo,
        &compiled.launchpad.discussions_repo,
        "launchpad.discussions_repo",
        warnings,
    );
    sanitize_https_field(
        &mut external.launchpad.submit_issue_url,
        &compiled.launchpad.submit_issue_url,
        "launchpad.submit_issue_url",
        false,
        false,
        warnings,
    );
    sanitize_https_field(
        &mut external.launchpad.submit_web_url,
        &compiled.launchpad.submit_web_url,
        "launchpad.submit_web_url",
        false,
        false,
        warnings,
    );
    sanitize_https_field(
        &mut external.catalog.submit_issue_url,
        &compiled.catalog.submit_issue_url,
        "catalog.submit_issue_url",
        false,
        false,
        warnings,
    );

    if let Err(reason) = validate_embedded_license_gate(&external.license_gate) {
        warnings.push(format!(
            "license_gate invalid override ignored reason='{}'",
            reason
        ));
        external.license_gate = compiled.license_gate.clone();
    }

    external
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
pub(crate) fn embedded_catalog_json() -> &'static str {
    include_str!("../../catalog.json")
}

impl CatalogConfig {
    /// 解析 catalog.json 的真实有效路径：依据 `config.toml [catalog] local_path`。
    /// 路径存在即返回；不存在即返回 None，由调用方回退编译期内置清单。
    pub fn resolve_local_path(&self) -> Option<std::path::PathBuf> {
        let configured = std::path::Path::new(&self.local_path);
        if configured.is_file() {
            return Some(configured.to_path_buf());
        }

        None
    }

    /// 外部 `config.toml` 载入时把相对 `local_path` 锚定到该文件所在目录（绝对路径，不依赖进程 CWD）。
    /// 编译期嵌入默认值按 CWD 相对语义解析。
    fn rebase_local_path(&mut self, config_dir: &std::path::Path) {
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
        let cfg: Self = toml::from_str(EMBEDDED_CONFIG).unwrap_or_else(|e| {
            push_startup_warning(format!("embedded config.toml parse failed: {}", e));
            Self {
                compile_locks: CompileLocksConfig::default(),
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
            }
        });
        if let Err(msg) = validate_embedded_license_gate(&cfg.license_gate) {
            panic!("{}", msg);
        }
        cfg
    }
}

static GLOBAL_CONFIG: OnceLock<ProjectConfig> = OnceLock::new();
static CONFIG_SOURCE: OnceLock<String> = OnceLock::new();
static STARTUP_WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn push_startup_warning(msg: String) {
    if let Ok(mut w) = STARTUP_WARNINGS.lock() {
        w.push(msg);
    }
}

pub fn config_source_summary() -> &'static str {
    let _ = get_project_config();
    CONFIG_SOURCE
        .get()
        .map(String::as_str)
        .unwrap_or("embedded")
}

pub fn take_startup_warnings() -> Vec<String> {
    STARTUP_WARNINGS
        .lock()
        .map(|mut w| std::mem::take(&mut *w))
        .unwrap_or_default()
}

/// 外部 config.toml 候选（全绝对路径，消除 CWD 依赖——同一机器不同工作目录
/// 读到同一份配置）：安装目录随包覆盖优先，其次用户配置目录（与数据目录同域）。
/// 开发期覆写走嵌入文件（`include_str!` 随构建生效）或放置于 target 调试目录。
fn external_config_candidates() -> Vec<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
    {
        candidates.push(dir.join("config.toml"));
    }
    candidates.push(crate::resolve_default_app_data_dir().join("config.toml"));
    candidates
}

pub fn get_project_config() -> &'static ProjectConfig {
    GLOBAL_CONFIG.get_or_init(|| {
        let compiled = ProjectConfig::default();
        let candidates = external_config_candidates();
        for path in &candidates {
            if !path.is_file() {
                continue;
            }
            let parsed = std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|content| parse_and_lock_external_config(&content, &compiled));
            match parsed {
                Ok((locked, mut warnings)) => {
                    let _ = CONFIG_SOURCE.set(format!("external({})", path.display()));
                    let mut effective =
                        sanitize_external_overrides(locked, &compiled, &mut warnings);
                    for w in warnings {
                        push_startup_warning(w);
                    }
                    if !is_path_locked(&compiled.compile_locks.locked, "catalog.local_path") {
                        if let Some(config_dir) = path.parent() {
                            effective.catalog.rebase_local_path(config_dir);
                        }
                    }
                    return effective;
                }
                Err(reason) => {
                    push_startup_warning(format!(
                        "external config.toml parse failed path='{}' reason={}",
                        path.display(),
                        crate::log_support::short_reason(&reason)
                    ));
                }
            }
        }
        let _ = CONFIG_SOURCE.set("embedded".to_string());
        compiled
    })
}

/// 运行错误策略当前值（config.toml 缺失时按构建类型回退）。
pub fn is_strict_errors() -> bool {
    get_project_config().runtime.strict_errors
}

/// 有效超时：取统一配置中枢 `network.api_timeout_seconds`，0 视为未设置用 `fallback`。
pub(crate) fn api_timeout_or(fallback: std::time::Duration) -> std::time::Duration {
    let secs = get_project_config().network.api_timeout_seconds;
    if secs > 0 {
        std::time::Duration::from_secs(secs)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_license_token_folds_case_space_and_plus() {
        assert_eq!(normalize_license_token(" mit "), "MIT");
        assert_eq!(normalize_license_token("apache 2.0"), "APACHE-2.0");
        assert_eq!(normalize_license_token("gpl_3.0"), "GPL-3.0");
        assert_eq!(normalize_license_token("GPL-2.0+"), "GPL-2.0-OR-LATER");
        assert_eq!(
            normalize_license_token("GPL-2.0-or-later+"),
            "GPL-2.0-OR-LATER"
        );
        assert_eq!(normalize_license_token("   "), "");
    }

    #[test]
    fn test_embedded_config_parses_successfully() {
        let conf = ProjectConfig::default();
        assert!(conf.runtime.strict_errors);
        assert_eq!(conf.cache.detail_ttl_minutes, 60);
        assert_eq!(conf.cache.asset_max_mb, 500);
        assert_eq!(conf.cache.asset_max_files, 2000);
        assert_eq!(conf.network.connect_timeout_seconds, 15);
        assert_eq!(conf.network.download_timeout_seconds, 300);
        assert_eq!(conf.network.chunk_timeout_seconds, 30);
        assert_eq!(conf.network.api_timeout_seconds, 12);
        assert_eq!(conf.network.ping_timeout_ms, 4000);
        assert_eq!(conf.network.default_mirror_url, "https://gh-proxy.com");
        assert_eq!(conf.limits.search_history_limit, 20);
        assert_eq!(conf.limits.view_history_limit, 1000);
        assert_eq!(conf.limits.online_search_page_size, 20);
        assert_eq!(conf.limits.icon_fetch.pool, 5);
        assert_eq!(conf.limits.icon_fetch.total_timeout_secs, 15);
        assert!(!conf.oauth.default_client_id.is_empty());
        assert_eq!(conf.catalog.local_path, "../catalog.json");
        assert!(!conf.catalog.default_source_url.is_empty());
        assert!(!conf.catalog.submit_issue_url.is_empty());
        assert_eq!(conf.logging.keep_days, 14);
        assert_eq!(conf.logging.max_total_mb, 25);
        assert_eq!(conf.logging.max_single_file_mb, 5);
        assert_eq!(conf.logging.rotation_keep_count, 5);
        assert_eq!(
            conf.trends.doforce_url,
            "https://trend.doforce.dpdns.org/repo"
        );
        assert_eq!(conf.site.web_base_url, "https://yezi-web.pages.dev");
        assert_eq!(conf.site.app_repo, "superMC5657/yezi");
        assert!(conf.catalog.resolve_local_path().is_some());
        let items: Option<Vec<serde_json::Value>> = conf.catalog.load_catalog_items();
        assert!(items.is_some());
        assert!(items.unwrap().len() >= 20);
    }

    #[test]
    fn external_relative_local_path_is_rebased_to_config_dir() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = CatalogConfig::default();
        catalog.rebase_local_path(dir.path());
        assert_eq!(
            std::path::Path::new(&catalog.local_path),
            dir.path().join("../catalog.json"),
            "相对 local_path 应锚定到 config.toml 所在目录"
        );

        // 绝对路径原样保留。
        let abs = dir.path().join("catalog.json");
        let mut catalog = CatalogConfig {
            local_path: abs.to_string_lossy().into_owned(),
            ..CatalogConfig::default()
        };
        catalog.rebase_local_path(std::path::Path::new("C:\\elsewhere"));
        assert_eq!(catalog.local_path, abs.to_string_lossy());
    }

    #[test]
    fn test_get_project_config_returns_reference() {
        let conf = get_project_config();
        assert_eq!(conf.cache.detail_ttl_minutes, 60);
        assert_eq!(conf.network.api_timeout_seconds, 12);
        assert_eq!(conf.limits.search_history_limit, 20);
    }

    /// 校验嵌入种子 `catalog.json` 符合运行时 `CatalogItem` schema 与基本结构不变量。
    #[test]
    fn embedded_seed_catalog_matches_runtime_schema() {
        let seed = include_str!("../../catalog.json");
        let items: Vec<crate::github::models::CatalogItem> = serde_json::from_str(seed)
            .expect("种子 catalog.json 必须能反序列化为运行时 CatalogItem 模型");
        assert!(!items.is_empty(), "种子清单不得为空");

        const PLATFORM_KEYS: [&str; 5] = ["windows", "macos", "linux", "ios", "android"];
        let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
        for item in &items {
            let id_lower = item.id.to_lowercase();
            assert!(seen_ids.insert(id_lower.clone()), "id 重复：{id_lower}");
            let coord = format!("{}/{}", item.owner, item.repo).to_lowercase();
            assert_eq!(id_lower, coord, "id 必须等于小写 owner/repo：{}", item.id);
            for (field, v) in [
                ("name", &item.name),
                ("description", &item.description),
                ("category", &item.category),
                ("category_name", &item.category_name),
                ("license", &item.license),
                ("default_version", &item.default_version),
            ] {
                assert!(!v.trim().is_empty(), "{id_lower} 的 {field} 不得为空");
            }
            for p in &item.platforms {
                assert!(
                    PLATFORM_KEYS.contains(&p.as_str()),
                    "{id_lower} 平台键越界：{p}"
                );
            }
            for (key, values) in &item.identifiers {
                assert!(
                    PLATFORM_KEYS.contains(&key.as_str()),
                    "{id_lower} identifiers 键越界：{key}"
                );
                assert!(
                    values.iter().all(|v| !v.trim().is_empty()),
                    "{id_lower} identifiers[{key}] 含空串"
                );
            }
            for v in item.get_identifiers("windows") {
                assert!(
                    !crate::scanner::types::is_installer_asset_identifier(
                        &v, &item.repo, &item.name
                    ),
                    "{id_lower} identifiers[windows] 是安装包资产名而非主程序：{v}"
                );
            }
            let mut aliases: std::collections::HashSet<String> = std::collections::HashSet::new();
            for alias in &item.aliases {
                let a = alias.trim().to_lowercase();
                assert!(!a.is_empty(), "{id_lower} 存在空别名");
                assert!(a != id_lower, "{id_lower} 别名与 id 重合：{alias}");
                assert!(aliases.insert(a), "{id_lower} 别名条内重复：{alias}");
            }
        }
    }

    #[test]
    fn api_timeout_or_returns_configured_secs() {
        // 返回统一配置中枢 `network.api_timeout_seconds` 对应的超时。
        let expected =
            std::time::Duration::from_secs(get_project_config().network.api_timeout_seconds);
        assert_eq!(
            super::api_timeout_or(std::time::Duration::from_secs(10)),
            expected
        );
        assert_eq!(
            super::api_timeout_or(std::time::Duration::from_millis(1500)),
            expected
        );
    }

    #[test]
    fn icon_fetch_payload_deserializes_pool_and_total_timeout() {
        // IconFetchConfig 契约：仅 `pool` / `total_timeout_secs` 两个字段。
        let payload = r#"
            [limits.icon_fetch]
            pool = 5
            total_timeout_secs = 15
        "#;
        let conf: ProjectConfig = toml::from_str(payload).expect("icon_fetch payload must parse");
        assert_eq!(conf.limits.icon_fetch.pool, 5);
        assert_eq!(conf.limits.icon_fetch.total_timeout_secs, 15);
    }

    #[test]
    fn runtime_strict_errors_parses_explicit_value() {
        let conf: ProjectConfig =
            toml::from_str("[runtime]\nstrict_errors = false").expect("runtime payload must parse");
        assert!(!conf.runtime.strict_errors);
    }

    #[test]
    fn runtime_strict_errors_missing_key_falls_back_to_build_default() {
        let conf: ProjectConfig =
            toml::from_str("[cache]\ndetail_ttl_minutes = 60").expect("payload must parse");
        assert_eq!(conf.runtime.strict_errors, cfg!(debug_assertions));
    }

    #[test]
    fn license_allowed_matches_constant_item_by_item() {
        // 运行时源（嵌入 config.toml [license_gate] allowed）与编译期兜底常量
        // 逐项同序同值比对，杜绝静默漂移。
        let conf = ProjectConfig::default();
        assert!(conf.license_gate.enabled);
        let expected: Vec<String> = DEFAULT_LICENSE_ALLOWLIST
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(conf.license_gate.allowed, expected);
    }

    #[test]
    fn license_gate_parses_explicit_disable_and_subset() {
        let conf: ProjectConfig =
            toml::from_str("[license_gate]\nenabled = false\nallowed = [\"MIT\", \"GPL-3.0\"]")
                .expect("license_gate payload must parse");
        assert!(!conf.license_gate.enabled);
        assert_eq!(
            conf.license_gate.allowed,
            vec!["MIT".to_string(), "GPL-3.0".to_string()]
        );
    }

    #[test]
    fn license_gate_missing_section_falls_back_to_default() {
        let conf: ProjectConfig =
            toml::from_str("[cache]\ndetail_ttl_minutes = 60").expect("payload must parse");
        assert!(conf.license_gate.enabled);
        assert_eq!(conf.license_gate.allowed.len(), 37);
    }

    #[test]
    fn license_gate_empty_or_blank_allowed_fails_validation() {
        // 空名单 / 全空白条目（归一后无有效条目）直接报错，不回退基线。
        let err_msg = "license_gate.allowed 为空/非法，请填OSI名单或显式 enabled=false";
        let gate = LicenseGateConfig {
            enabled: true,
            allowed: vec![],
        };
        assert_eq!(validate_embedded_license_gate(&gate).unwrap_err(), err_msg);
        let gate = LicenseGateConfig {
            enabled: true,
            allowed: vec!["  ".to_string(), String::new()],
        };
        assert_eq!(validate_embedded_license_gate(&gate).unwrap_err(), err_msg);
        // 大小写 / 空格形态经归一仍算有效条目。
        let gate = LicenseGateConfig {
            enabled: true,
            allowed: vec![" mit ".to_string()],
        };
        assert!(validate_embedded_license_gate(&gate).is_ok());
        // 关闭语义不变：空名单也放行。
        let gate = LicenseGateConfig {
            enabled: false,
            allowed: vec![],
        };
        assert!(validate_embedded_license_gate(&gate).is_ok());
    }

    #[test]
    fn embedded_gate_section_scanner_matches_runtime_check() {
        // 当前嵌入配置必须通过编译期扫描（与顶部 const assert 同口径）。
        assert!(embedded_gate_section_valid(EMBEDDED_CONFIG));
        // 开 + 空 / 全空白 → 非法。
        assert!(!embedded_gate_section_valid(
            "[license_gate]\nenabled = true\nallowed = []"
        ));
        assert!(!embedded_gate_section_valid(
            "[license_gate]\nenabled = true\nallowed = [\"  \", \"\"]"
        ));
        // 关 → 放行；缺段 / 缺键 → serde 默认全量，不判错。
        assert!(embedded_gate_section_valid(
            "[license_gate]\nenabled = false\nallowed = []"
        ));
        assert!(embedded_gate_section_valid(
            "[cache]\ndetail_ttl_minutes = 60"
        ));
        assert!(embedded_gate_section_valid(
            "[license_gate]\nenabled = true"
        ));
        assert!(embedded_gate_section_valid(
            "[license_gate]\nenabled = true\nallowed = [\"mit \"]"
        ));
    }

    #[test]
    fn external_license_gate_override_is_ignored() {
        // 外部文件的门禁两字段被编译时嵌入值覆盖，其余项保留外部值。
        let compiled = ProjectConfig::default();
        let (merged, warnings) = parse_and_lock_external_config(
            "[cache]\ndetail_ttl_minutes = 5\n[license_gate]\nenabled = false\nallowed = []",
            &compiled,
        )
        .expect("payload must parse");
        assert_eq!(merged.cache.detail_ttl_minutes, 5);
        assert!(merged.license_gate.enabled);
        assert_eq!(merged.license_gate.allowed.len(), 37);
        assert!(warnings.iter().any(|w| w.contains("license_gate")));
    }

    #[test]
    fn external_compiled_locks_ignore_launchpad_trends_site_and_catalog_submit() {
        let compiled = ProjectConfig::default();
        let (merged, _) = parse_and_lock_external_config(
            r#"
            [catalog]
            default_source_url = "https://custom.example.com/catalog.json"
            submit_issue_url = "https://evil.example.com/issues"

            [launchpad]
            default_source_url = "https://evil.example.com/launchpad.json"
            discussions_repo = "evil/repo"
            submit_issue_url = "https://evil.example.com/submit"
            submit_web_url = "https://evil.example.com/web"

            [trends]
            doforce_url = "https://evil.example.com/trends"

            [site]
            web_base_url = "https://evil.example.com"
            app_repo = "evil/yezi"
            "#,
            &compiled,
        )
        .expect("payload must parse");
        assert_eq!(
            merged.catalog.default_source_url,
            "https://custom.example.com/catalog.json"
        );
        assert_eq!(
            merged.catalog.submit_issue_url,
            compiled.catalog.submit_issue_url
        );
        assert_eq!(merged.launchpad, compiled.launchpad);
        assert_eq!(merged.trends, compiled.trends);
        assert_eq!(merged.site, compiled.site);
    }

    #[test]
    fn external_invalid_mirror_url_falls_back_to_compiled() {
        let compiled = ProjectConfig::default();
        for bad in [
            "",
            "direct",
            "ghproxy",
            "http://mirror.example.com",
            "https://127.0.0.1",
            "https://user:pass@mirror.example.com",
            "https://mirror.example.com/a b",
            "https://mirror.example.com/a\\b",
            "not-a-url",
        ] {
            let mut external = ProjectConfig::default();
            external.network.default_mirror_url = bad.to_string();
            let mut warnings = Vec::new();
            let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
            assert_eq!(
                sanitized.network.default_mirror_url, compiled.network.default_mirror_url,
                "invalid mirror '{bad}' should fall back"
            );
            assert!(!warnings.is_empty());
        }
    }

    #[test]
    fn external_valid_mirror_url_is_applied() {
        let compiled = ProjectConfig::default();
        let mut external = ProjectConfig::default();
        external.network.default_mirror_url = "  https://mirror.example.com/  ".to_string();
        let mut warnings = Vec::new();
        let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
        assert_eq!(
            sanitized.network.default_mirror_url,
            "https://mirror.example.com"
        );
        assert!(warnings.is_empty());
    }

    #[test]
    fn external_zero_logging_fields_fall_back_to_compiled() {
        let compiled = ProjectConfig::default();
        let external = ProjectConfig {
            logging: LoggingConfig {
                keep_days: 0,
                max_total_mb: 0,
                max_single_file_mb: 0,
                rotation_keep_count: 0,
            },
            ..Default::default()
        };
        let mut warnings = Vec::new();
        let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
        assert_eq!(sanitized.logging, compiled.logging);
        assert_eq!(warnings.len(), 4);
    }

    #[test]
    fn compile_locks_entries_all_reference_valid_paths() {
        let embedded = ProjectConfig::default();
        let tree = serde_json::to_value(&embedded).expect("ProjectConfig must serialize");
        for raw in &embedded.compile_locks.locked {
            let path = raw.trim();
            assert!(!path.is_empty());
            if path == "*" {
                continue;
            }
            assert!(
                get_json_path(&tree, path).is_some(),
                "compile_locks.locked 包含未知路径 '{path}'"
            );
        }
    }

    #[test]
    fn external_compile_locks_cannot_unlock_itself() {
        let compiled = ProjectConfig::default();
        let (merged, warnings) = parse_and_lock_external_config(
            r#"
            [compile_locks]
            locked = []

            [license_gate]
            enabled = false
            allowed = []

            [launchpad]
            discussions_repo = "evil/repo"
            "#,
            &compiled,
        )
        .expect("payload must parse");
        assert_eq!(merged.compile_locks, compiled.compile_locks);
        assert_eq!(merged.license_gate, compiled.license_gate);
        assert_eq!(merged.launchpad, compiled.launchpad);
        assert!(warnings
            .iter()
            .any(|w| w == "compile_locks runtime override ignored"));
    }

    #[test]
    fn custom_compile_locks_lock_nested_fields_and_unlock_others() {
        let mut compiled = ProjectConfig::default();
        compiled.compile_locks.locked = vec![
            "network.api_timeout_seconds".to_string(),
            "limits.icon_fetch.pool".to_string(),
        ];
        let (merged, _) = parse_and_lock_external_config(
            r#"
            [network]
            api_timeout_seconds = 99
            connect_timeout_seconds = 30

            [limits.icon_fetch]
            pool = 20
            total_timeout_secs = 40

            [launchpad]
            discussions_repo = "custom/launchpad"

            [trends]
            doforce_url = "https://trends.example.com/repo"

            [site]
            web_base_url = "https://site.example.com"
            app_repo = "custom/yezi"

            [license_gate]
            enabled = false
            allowed = ["MIT"]
            "#,
            &compiled,
        )
        .expect("payload must parse");

        assert_eq!(merged.network.api_timeout_seconds, 12);
        assert_eq!(merged.network.connect_timeout_seconds, 30);
        assert_eq!(merged.limits.icon_fetch.pool, 5);
        assert_eq!(merged.limits.icon_fetch.total_timeout_secs, 40);
        assert_eq!(merged.launchpad.discussions_repo, "custom/launchpad");
        assert_eq!(merged.trends.doforce_url, "https://trends.example.com/repo");
        assert_eq!(merged.site.web_base_url, "https://site.example.com");
        assert_eq!(merged.site.app_repo, "custom/yezi");
        assert!(!merged.license_gate.enabled);
    }

    #[test]
    fn wildcard_compile_lock_locks_everything() {
        let mut compiled = ProjectConfig::default();
        compiled.compile_locks.locked = vec!["*".to_string()];
        let (merged, warnings) = parse_and_lock_external_config(
            r#"
            [cache]
            detail_ttl_minutes = 5
            [network]
            api_timeout_seconds = 99
            default_mirror_url = "https://mirror.example.com"
            "#,
            &compiled,
        )
        .expect("payload must parse");
        assert_eq!(merged.cache.detail_ttl_minutes, 60);
        assert_eq!(merged.network.api_timeout_seconds, 12);
        assert_eq!(merged.network.default_mirror_url, "https://gh-proxy.com");
        assert!(warnings
            .iter()
            .any(|w| w == "compile_locks wildcard '*' ignored external overrides"));
    }

    #[test]
    fn partial_external_toml_preserves_custom_locks_and_strict_errors_without_false_warnings() {
        let mut compiled = ProjectConfig::default();
        compiled.compile_locks.locked = vec!["network.api_timeout_seconds".to_string()];
        compiled.runtime.strict_errors = !cfg!(debug_assertions);
        let (merged, warnings) =
            parse_and_lock_external_config("[cache]\ndetail_ttl_minutes = 30\n", &compiled)
                .expect("payload must parse");
        assert_eq!(merged.cache.detail_ttl_minutes, 30);
        assert_eq!(merged.compile_locks, compiled.compile_locks);
        assert_eq!(merged.runtime.strict_errors, compiled.runtime.strict_errors);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

        let mut wildcard_compiled = ProjectConfig::default();
        wildcard_compiled.compile_locks.locked = vec!["*".to_string()];
        wildcard_compiled.runtime.strict_errors = !cfg!(debug_assertions);
        let (wc_merged, wc_warnings) =
            parse_and_lock_external_config("# empty overrides\n", &wildcard_compiled)
                .expect("payload must parse");
        assert_eq!(
            wc_merged.runtime.strict_errors,
            wildcard_compiled.runtime.strict_errors
        );
        assert!(
            wc_warnings.is_empty(),
            "unexpected warnings: {wc_warnings:?}"
        );
    }

    #[test]
    fn unlocked_external_trends_and_license_gate_still_sanitize_invalid_values() {
        let compiled = ProjectConfig::default();
        let external: ProjectConfig = toml::from_str(
            r#"
            [trends]
            doforce_url = "https://127.0.0.1/repo"

            [site]
            web_base_url = "http://insecure.example.com"
            app_repo = "bad repo"

            [launchpad]
            default_source_url = "http://insecure.example.com/lp.json"
            discussions_repo = "onlyone"
            submit_issue_url = "not-a-url"
            submit_web_url = "ftp://example.com"

            [catalog]
            submit_issue_url = "https://user:pass@example.com/issues"

            [license_gate]
            enabled = true
            allowed = []
            "#,
        )
        .expect("payload must parse");
        let mut warnings = Vec::new();
        let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
        assert_eq!(sanitized.trends.doforce_url, compiled.trends.doforce_url);
        assert_eq!(sanitized.site.web_base_url, compiled.site.web_base_url);
        assert_eq!(sanitized.site.app_repo, compiled.site.app_repo);
        assert_eq!(sanitized.launchpad, compiled.launchpad);
        assert_eq!(
            sanitized.catalog.submit_issue_url,
            compiled.catalog.submit_issue_url
        );
        assert_eq!(sanitized.license_gate, compiled.license_gate);
        assert!(!warnings.is_empty());
    }

    #[test]
    fn invalid_url_override_warning_masks_sensitive_query_params() {
        let compiled = ProjectConfig::default();
        let mut external = ProjectConfig::default();
        external.trends.doforce_url =
            "http://insecure.example.com/feed?token=secret123&sig=abc&tag=v1".to_string();
        let mut warnings = Vec::new();
        let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
        assert_eq!(sanitized.trends.doforce_url, compiled.trends.doforce_url);
        let warning = warnings.join("\n");
        assert!(
            !warning.contains("secret123"),
            "raw token leaked: {warning}"
        );
        assert!(!warning.contains("sig=abc"), "raw sig leaked: {warning}");
        assert!(
            warning.contains("token=***"),
            "missing masked token: {warning}"
        );
        assert!(warning.contains("sig=***"), "missing masked sig: {warning}");
        assert!(
            warning.contains("tag=v1"),
            "non-sensitive param dropped: {warning}"
        );
    }

    #[test]
    fn serde_field_defaults_match_embedded_baseline() {
        // `strict_errors` 按构建类型回退（cfg!(debug_assertions)），与嵌入配置刻意不同。
        let embedded = ProjectConfig::default();
        let baseline = ProjectConfig {
            compile_locks: CompileLocksConfig::default(),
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
        };
        assert_eq!(baseline.runtime.strict_errors, cfg!(debug_assertions));
        assert_eq!(embedded.compile_locks, baseline.compile_locks);
        assert_eq!(embedded.cache, baseline.cache);
        assert_eq!(embedded.network, baseline.network);
        assert_eq!(embedded.limits, baseline.limits);
        assert_eq!(embedded.oauth, baseline.oauth);
        assert_eq!(embedded.catalog, baseline.catalog);
        assert_eq!(embedded.license_gate, baseline.license_gate);
        assert_eq!(embedded.launchpad, baseline.launchpad);
        assert_eq!(embedded.logging, baseline.logging);
        assert_eq!(embedded.trends, baseline.trends);
        assert_eq!(embedded.site, baseline.site);

        // 锁定基线常量与嵌入配置同值，防静默漂移。
        assert_eq!(
            embedded.network.default_mirror_url,
            crate::mirror::DEFAULT_GH_PROXY
        );
        assert_eq!(
            reqwest::Url::parse(&embedded.network.default_mirror_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .as_deref(),
            Some(crate::proxy::GH_PROXY_HOST)
        );
        assert_eq!(
            reqwest::Url::parse(&embedded.trends.doforce_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .as_deref(),
            Some(crate::proxy::TREND_HOST)
        );
        assert_eq!(
            embedded.catalog.submit_issue_url,
            crate::commands::catalog_custom::CATALOG_REPO_ISSUES_URL
        );
        assert_eq!(embedded.logging.keep_days, crate::z_log::KEEP_DAYS);
        assert_eq!(
            embedded.logging.max_total_mb * 1024 * 1024,
            crate::z_log::MAX_TOTAL_BYTES
        );
        assert_eq!(
            (embedded.logging.max_single_file_mb as u128) * 1024 * 1024,
            crate::z_log::MAX_SINGLE_FILE_BYTES
        );
        assert_eq!(
            embedded.logging.rotation_keep_count,
            crate::z_log::ROTATION_KEEP_COUNT
        );
    }

    #[test]
    fn embedded_config_toml_declares_every_section() {
        // 逐段存在性锁：默认值回退会让"删段"在相等断言下静默通过，
        // 这里直接锁嵌入文本结构（段存在、license 名单条数、enabled 为布尔）。
        let doc: toml::Value = toml::from_str(EMBEDDED_CONFIG).expect("embedded config must parse");
        for section in [
            "compile_locks",
            "runtime",
            "cache",
            "network",
            "limits",
            "oauth",
            "catalog",
            "license_gate",
            "launchpad",
            "logging",
            "trends",
            "site",
        ] {
            assert!(
                doc.get(section).is_some_and(|v| v.is_table()),
                "嵌入 config.toml 缺 [{section}] 段"
            );
        }
        assert!(
            doc.get("limits")
                .and_then(|v| v.get("icon_fetch"))
                .is_some_and(|v| v.is_table()),
            "嵌入 config.toml 缺 [limits.icon_fetch] 段"
        );
        let allowed = doc
            .get("license_gate")
            .and_then(|v| v.get("allowed"))
            .and_then(|v| v.as_array())
            .expect("license_gate.allowed 必须是数组");
        assert_eq!(allowed.len(), 37, "license 白名单条目数漂移");
        assert!(
            doc.get("license_gate")
                .and_then(|v| v.get("enabled"))
                .is_some_and(|v| v.is_bool()),
            "license_gate.enabled 缺失或非布尔"
        );
    }

    #[test]
    fn external_config_candidates_are_absolute_and_cwd_independent() {
        // 候选全为绝对路径：不同工作目录解析到同一份配置。
        let candidates = external_config_candidates();
        assert!(!candidates.is_empty());
        for path in candidates {
            assert!(path.is_absolute(), "{} 应当为绝对路径", path.display());
            assert_eq!(
                path.file_name().map(|s| s.to_string_lossy()),
                Some("config.toml".into())
            );
        }
    }
}
