pub use yezi_model::alternatives;
pub mod asset_fetch;
pub mod catalog_service;
pub mod detail_assets;
pub mod detail_fetch;
pub mod developer_profile;
pub mod developer_starred;
#[cfg(test)]
mod developer_starred_tests;
pub mod discussions;
pub(crate) mod graphql;
pub mod http;
pub(crate) mod list_page;
pub use list_page::ListGeneration;
pub mod local_releases;
pub mod markdown;
pub mod metrics;
pub use yezi_model::catalog_models as models;
pub mod readme_document;
pub mod readme_fetch;
pub mod readme_parse;
pub mod refresh;
pub mod release_fetch;
pub mod repo_batch;
pub mod search;
pub(crate) mod update_releases;

#[cfg(test)]
mod tests;

pub use models::CatalogItem;

use std::sync::RwLock;

/// 开发者画像仓库列表单次拉取数量
pub const DEVELOPER_REPOS_PAGE_SIZE: usize = 100;
/// GitHub Starred 列表单页最大数量（GitHub 允许的最大上限，单次拉取最大化配额效益）
pub const GITHUB_STARRED_MAX_PAGE_SIZE: usize = 100;
pub use yezi_model::github_meta::{
    github_latest_release_endpoint, github_readme_endpoint, github_repo_endpoint, DEFAULT_ICON_BG,
    GITHUB_API_BASE,
};

pub struct CatalogService {
    /// 远端精选目录与本地收录 overlay（`custom_apps` 中 collected 系/`submitted` 且未归档行）
    /// 的带索引存储；同一把锁保证两侧与派生缓存（IDF、别名）一致。
    pub(crate) store: RwLock<catalog_service::CatalogStore>,
    pub context: std::sync::Arc<crate::CatalogContext>,
}

pub use yezi_model::{is_valid_github_username, validate_github_username};

impl CatalogService {
    /// 开发者画像用户端点（canonical cache key，直存 `api_etag_cache.endpoint_url`）。
    pub fn dev_user_endpoint(developer: &str) -> String {
        format!(
            "{}/users/{}",
            GITHUB_API_BASE,
            urlencoding::encode(developer.trim())
        )
    }

    /// 开发者画像仓库列表端点（canonical cache key）。
    pub fn dev_repos_endpoint(developer: &str) -> String {
        format!(
            "{}/users/{}/repos?sort=updated&per_page={}",
            GITHUB_API_BASE,
            urlencoding::encode(developer.trim()),
            DEVELOPER_REPOS_PAGE_SIZE
        )
    }

    /// canonical key → 实际请求 URL（测试覆写 `api_base` 时仅换前缀，key 不变）。
    pub(crate) fn request_url(canonical_url: &str, api_base: Option<&str>) -> String {
        match api_base {
            Some(base) if !base.trim().is_empty() => {
                let base = base.trim().trim_end_matches('/');
                if let Some(rest) = canonical_url.strip_prefix(GITHUB_API_BASE) {
                    format!("{}{}", base, rest)
                } else {
                    canonical_url.to_string()
                }
            }
            _ => canonical_url.to_string(),
        }
    }
}
