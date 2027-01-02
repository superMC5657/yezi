use futures_util::future::BoxFuture;

use super::coord::ForgeType;
use crate::models::ReleaseAsset;
use serde::{Deserialize, Serialize};
use yezi_model::FetchFailure;

/// 保留托管源标识和名称的来源。用于展示的单一字符串不能参与多许可协调。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LicenseMetadata {
    pub ids: Vec<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeRepoInfo {
    pub name: String,
    pub description: Option<String>,
    pub stars: u64,
    pub forks: u64,
    pub language: Option<String>,
    pub default_branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_metadata: Option<LicenseMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_avatar_url: Option<String>,
}

impl ForgeRepoInfo {
    /// 各 forge `*_count` 可选计数的统一收敛点：`None` 归零、
    /// `default_branch` 缺省为 `main`、空 `homepage` 归一为 `None`。
    pub fn from_counts(
        name: String,
        description: Option<String>,
        stars: Option<u64>,
        forks: Option<u64>,
        language: Option<String>,
        default_branch: Option<String>,
        homepage: Option<String>,
    ) -> Self {
        Self {
            name,
            description,
            stars: stars.unwrap_or(0),
            forks: forks.unwrap_or(0),
            language,
            default_branch: default_branch.unwrap_or_else(|| "main".to_string()),
            homepage: homepage.filter(|h| !h.trim().is_empty()),
            license: None,
            license_metadata: None,
            owner_avatar_url: None,
        }
    }

    pub(crate) fn with_license_metadata(mut self, ids: Vec<String>, name: Option<String>) -> Self {
        self.license_metadata = Some(LicenseMetadata { ids, name });
        self
    }

    /// 补充源仓库开源协议（保留原始 SPDX 标识供门禁核验）与作者头像直链。
    pub fn with_license_and_avatar(
        mut self,
        license: Option<String>,
        owner_avatar_url: Option<String>,
    ) -> Self {
        self.license = license
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.owner_avatar_url = owner_avatar_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self
    }
}

/// 从 Forge 仓库 JSON 的 `license` 字段（字符串或含 `spdx_id`/`key`/`name` 的对象）提取协议名。
pub(crate) fn extract_license_value(val: Option<&serde_json::Value>) -> Option<String> {
    let raw = match val? {
        serde_json::Value::String(s) => s.as_str(),
        serde_json::Value::Object(map) => {
            let field = |k: &str| {
                map.get(k)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !yezi_model::is_placeholder_license(s))
            };
            field("spdx_id")
                .or_else(|| field("key"))
                .or_else(|| field("name"))?
        }
        _ => return None,
    };
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// 将各 Forge 原始 `(name, url, size)` 列表映射为未分类的 [`ReleaseAsset`] 列表；
/// 平台/架构/类型上下文消歧与宿主打分统一由上层消费方经 `yezi-assets` 执行。
pub(crate) fn parse_assets(
    items: impl IntoIterator<Item = (String, String, u64)>,
) -> Vec<ReleaseAsset> {
    items
        .into_iter()
        .map(|(name, download_url, size_bytes)| ReleaseAsset {
            upstream_id: None,
            name,
            download_url,
            size_bytes,
            sha256: None,
            os: String::new(),
            arch: String::new(),
            kind: String::new(),
            recommended: false,
            actions: None,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeReleaseInfo {
    pub tag_name: String,
    pub name: Option<String>,
    pub body: Option<String>,
    pub published_at: Option<String>,
    pub assets: Vec<ReleaseAsset>,
}

/// 请求没有得到响应。
pub(super) fn request_failure(error: crate::executor::HttpError) -> FetchFailure {
    FetchFailure::new(error.failure_kind(), error.to_string())
}

/// 托管源拒绝了请求。只有响应头能确认配额用尽时才算限流。
pub(super) fn refused(resp: &crate::executor::HttpResponse, message: String) -> FetchFailure {
    use yezi_model::FetchErrorKind::*;
    let limited = crate::executor::quota_refused(resp.status().as_u16(), resp.headers());
    FetchFailure::new(if limited { RateLimited } else { Unavailable }, message)
}

/// Forge provider 抽象，使用 boxed future 保持 trait 对象安全。
pub trait ForgeProvider: Send + Sync {
    fn forge_type(&self) -> ForgeType;

    fn fetch_license_files<'a>(
        &'a self,
        coord: &'a super::UniversalRepoCoord,
        token: Option<&'a str>,
        scope: super::LicenseScope<'a>,
    ) -> BoxFuture<'a, Result<super::LicenseFiles, super::LicenseReadError>>;

    fn fetch_repo<'a>(
        &'a self,
        host: &'a str,
        owner: &'a str,
        repo: &'a str,
        token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeRepoInfo, FetchFailure>>;

    fn fetch_latest_release<'a>(
        &'a self,
        host: &'a str,
        owner: &'a str,
        repo: &'a str,
        token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeReleaseInfo, FetchFailure>>;
}
