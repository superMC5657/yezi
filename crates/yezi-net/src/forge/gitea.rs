use futures_util::future::BoxFuture;

use super::coord::ForgeType;
use super::http::{api_headers, AuthScheme, JSON_ACCEPT_VALUE};
use super::provider::{
    extract_license_value, parse_assets, refused, request_failure, ForgeProvider, ForgeReleaseInfo,
    ForgeRepoInfo,
};
use crate::executor::{HttpExecutor, HttpRequestSpec};
use serde::Deserialize;
use yezi_model::FetchFailure;

pub struct GiteaProvider {
    pub forge_type: ForgeType,
}

impl GiteaProvider {
    pub fn new(forge_type: ForgeType) -> Self {
        Self { forge_type }
    }
}

fn project_url(host: &str, owner: &str, repo: &str) -> String {
    format!(
        "https://{host}/api/v1/repos/{}/{}",
        urlencoding::encode(owner),
        urlencoding::encode(repo)
    )
}

impl ForgeProvider for GiteaProvider {
    fn forge_type(&self) -> ForgeType {
        self.forge_type
    }

    fn fetch_license_files<'a>(
        &'a self,
        coord: &'a super::UniversalRepoCoord,
        token: Option<&'a str>,
        scope: super::LicenseScope<'a>,
    ) -> BoxFuture<'a, Result<super::LicenseFiles, super::LicenseReadError>> {
        let project = project_url(&coord.host, &coord.owner, &coord.repo);
        Box::pin(super::license_files::read(
            super::license_files::Api::Gitea,
            project,
            &coord.host,
            token,
            scope,
        ))
    }

    fn fetch_repo<'a>(
        &'a self,
        host: &'a str,
        owner: &'a str,
        repo: &'a str,
        token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeRepoInfo, FetchFailure>> {
        Box::pin(async move {
            let headers = api_headers(JSON_ACCEPT_VALUE, token, AuthScheme::Token);

            // owner/repo 统一 percent-encoding，防止非 coord 来源的特殊字符污染路径。
            let url = project_url(host, owner, repo);
            let spec = HttpRequestSpec {
                observe_host_quota: Some(host),
                ..HttpRequestSpec::api_get()
            };
            let resp = HttpExecutor::get(spec, &url, &headers)
                .await
                .result
                .map_err(request_failure)?;

            if !resp.status().is_success() {
                return Err(refused(
                    &resp,
                    format!("Gitea/Codeberg API 响应失败: HTTP {}", resp.status()),
                ));
            }

            #[derive(Deserialize)]
            struct GiteaOwner {
                avatar_url: Option<String>,
            }

            #[derive(Deserialize)]
            struct GiteaRepoPayload {
                name: String,
                description: Option<String>,
                stars_count: Option<u64>,
                forks_count: Option<u64>,
                primary_language: Option<String>,
                default_branch: Option<String>,
                website: Option<String>,
                #[serde(default)]
                licenses: Option<Vec<String>>,
                #[serde(default)]
                license: Option<serde_json::Value>,
                #[serde(default)]
                owner: Option<GiteaOwner>,
            }

            let payload: GiteaRepoPayload = resp.json().map_err(|e| e.to_string())?;
            let ids = payload.licenses.unwrap_or_default();
            let title = payload
                .license
                .as_ref()
                .and_then(|v| v.get("name")?.as_str())
                .map(str::to_owned);
            let license = ids
                .iter()
                .find(|s| !s.trim().is_empty())
                .cloned()
                .or_else(|| extract_license_value(payload.license.as_ref()));

            Ok(ForgeRepoInfo::from_counts(
                payload.name,
                payload.description,
                payload.stars_count,
                payload.forks_count,
                payload.primary_language,
                payload.default_branch,
                payload.website,
            )
            .with_license_and_avatar(license, payload.owner.and_then(|o| o.avatar_url))
            .with_license_metadata(ids, title))
        })
    }

    fn fetch_latest_release<'a>(
        &'a self,
        host: &'a str,
        owner: &'a str,
        repo: &'a str,
        token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeReleaseInfo, FetchFailure>> {
        Box::pin(async move {
            let headers = api_headers(JSON_ACCEPT_VALUE, token, AuthScheme::Token);

            let url = format!("{}/releases/latest", project_url(host, owner, repo));
            let spec = HttpRequestSpec {
                observe_host_quota: Some(host),
                ..HttpRequestSpec::api_get()
            };
            let resp = HttpExecutor::get(spec, &url, &headers)
                .await
                .result
                .map_err(request_failure)?;

            if !resp.status().is_success() {
                return Err(refused(
                    &resp,
                    format!("获取 Gitea/Codeberg Release 失败: HTTP {}", resp.status()),
                ));
            }

            #[derive(Deserialize)]
            struct GiteaAsset {
                name: String,
                browser_download_url: String,
                size: u64,
            }

            #[derive(Deserialize)]
            struct GiteaRelease {
                tag_name: String,
                name: Option<String>,
                body: Option<String>,
                published_at: Option<String>,
                assets: Option<Vec<GiteaAsset>>,
            }

            let release: GiteaRelease = resp.json().map_err(|e| e.to_string())?;

            let assets = parse_assets(
                release
                    .assets
                    .unwrap_or_default()
                    .into_iter()
                    .map(|a| (a.name, a.browser_download_url, a.size)),
            );

            Ok(ForgeReleaseInfo {
                tag_name: release.tag_name,
                name: release.name,
                body: release.body,
                published_at: release.published_at,
                assets,
            })
        })
    }
}
