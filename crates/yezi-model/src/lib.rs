//! YeZi Layer 0 纯类型与纯函数底座（ADR-0037）：
//! 零数据库、零网络、零 UI 依赖，供桌面端（Tauri / GPUI）与未来移动端（iOS / Android）所有下层 Crate 共用。

pub mod alternatives;
pub mod asset_kind;
pub mod catalog_models;
pub mod coord;
pub mod date_utils;
pub mod deeplink;
pub mod github_meta;
pub mod homepage;
pub mod icon_meta;
pub mod image_sniff;
pub mod launchpad_models;
pub mod license;
pub mod models;
pub mod path_utils;
pub mod runtime_policy;
pub mod scan_dirs;
pub mod version;

pub use asset_kind::AssetKind;
pub use catalog_models::{
    is_placeholder_description, is_placeholder_license, is_placeholder_version, AppRepoCoordinates,
    CatalogItem, GitHubAssetResponse, GitHubLicense, GitHubReleaseResponse, GitHubRepoResponse,
    GitHubUserResponse,
};
pub use coord::{
    app_id_lookup_keys, canonical_app_id, canonical_app_id_from_parts, canonical_lookup_id,
    repo_lookup_keys, ForgeType, RepoRef, RepositoryUrlParser, UniversalRepoCoord,
};
pub use license::{normalize_license_token, LicenseGateConfig, DEFAULT_LICENSE_ALLOWLIST};
pub use version::{is_node_pm_install_method, is_version_newer};

/// 集中统一秒级 Unix 时间戳。
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 集中统一毫秒级 Unix 时间戳。
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 计算数据的 SHA-256 哈希并返回小写十六进制字符串。
pub fn sha256_digest_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// 校验实际 SHA-256 哈希值与期望哈希值是否匹配（大小写不敏感且去除首尾空白）。
pub fn verify_sha256_str(actual_hex: &str, expected_hex: &str) -> bool {
    let exp = expected_hex.trim();
    let act = actual_hex.trim();
    !exp.is_empty() && !act.is_empty() && act.eq_ignore_ascii_case(exp)
}

/// 校验 GitHub 用户名格式：1–39 个 ASCII 字母/数字/连字符，首尾非 `-`，不含 `--`。
pub fn is_valid_github_username(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > 39 {
        return false;
    }
    if raw.starts_with('-') || raw.ends_with('-') || raw.contains("--") {
        return false;
    }
    raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// 去除首尾空白并校验 GitHub 开发者账号。
pub fn validate_github_username(raw: &str) -> Result<&str, String> {
    let dev = raw.trim();
    if dev.is_empty() {
        return Err("开发者账号不能为空".to_string());
    }
    if !is_valid_github_username(dev) {
        return Err("无效的开发者账号名称".to_string());
    }
    Ok(dev)
}

/// 收录库平台清洗：去空白、剔除空串与 `other`，保持收录库原序；清洗后为空返回 `None`。
pub fn clean_catalog_platforms(catalog_platforms: &[String]) -> Option<Vec<String>> {
    let clean: Vec<String> = catalog_platforms
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("other"))
        .collect();
    (!clean.is_empty()).then_some(clean)
}

/// 详情/轻量通道平台决议 SSOT（收录库优先，空 `[]` 时回退 Release 推导）。
pub fn resolve_platforms_catalog_first(
    deduced: Vec<String>,
    catalog_platforms: Option<&[String]>,
) -> Vec<String> {
    catalog_platforms
        .and_then(clean_catalog_platforms)
        .unwrap_or(deduced)
}

/// 从带序戳的有界映射表中驱逐序戳最小（最早写入或最久未用）的一条记录。
pub fn evict_oldest_by_order<K, V, O>(map: &mut std::collections::HashMap<K, (V, O)>)
where
    K: Eq + std::hash::Hash + Clone,
    O: Ord + Copy,
{
    let oldest = map
        .iter()
        .min_by_key(|(_, (_, order))| *order)
        .map(|(k, _)| k.clone());
    if let Some(k) = oldest {
        map.remove(&k);
    }
}
