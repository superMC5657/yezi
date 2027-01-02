use futures_util::future::BoxFuture;

use super::coord::ForgeType;
use super::http::{api_headers, AuthScheme, GITHUB_ACCEPT_VALUE};
use super::provider::{
    parse_assets, refused, request_failure, ForgeProvider, ForgeReleaseInfo, ForgeRepoInfo,
};
use crate::executor::{HttpExecutor, HttpRequestSpec, HttpResponse};
use serde::Deserialize;
use yezi_model::FetchFailure;

pub struct GitHubProvider;

/// GitHub REST GET：D7 有限重试（含传输错误时代理快照重探）、每轮限流上报，401 触发凭据失效通知。
async fn get_github(
    url: &str,
    headers: &reqwest::header::HeaderMap,
    op: &str,
    owner: &str,
    repo: &str,
) -> Result<HttpResponse, FetchFailure> {
    let ctx = format!("op={op} repo={owner}/{repo}");
    HttpExecutor::get(
        HttpRequestSpec {
            observe_host_quota: Some("github.com"),
            check_401_ctx: Some(&ctx),
            ..HttpRequestSpec::api_get()
        },
        url,
        headers,
    )
    .await
    .result
    .map_err(request_failure)
}

impl ForgeProvider for GitHubProvider {
    fn forge_type(&self) -> ForgeType {
        ForgeType::GitHub
    }

    fn fetch_license_files<'a>(
        &'a self,
        coord: &'a super::UniversalRepoCoord,
        token: Option<&'a str>,
        scope: super::LicenseScope<'a>,
    ) -> BoxFuture<'a, Result<super::LicenseFiles, super::LicenseReadError>> {
        let project = yezi_model::github_meta::github_repo_endpoint(&coord.owner, &coord.repo);
        Box::pin(super::license_files::read(
            super::license_files::Api::GitHub,
            project,
            &coord.host,
            token,
            scope,
        ))
    }

    fn fetch_repo<'a>(
        &'a self,
        _host: &'a str,
        owner: &'a str,
        repo: &'a str,
        token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeRepoInfo, FetchFailure>> {
        Box::pin(async move {
            let headers = api_headers(GITHUB_ACCEPT_VALUE, token, AuthScheme::Bearer);

            // owner/repo 段统一 percent-encoding（对齐 gitlab.rs）：解析出口已校验，
            // 此处兜底非 coord 来源的脏段（`/`→`%2F`、空格→`%20`），不致路径注入。
            let url = yezi_model::github_meta::github_repo_endpoint(owner, repo);
            let resp = get_github(&url, &headers, "forge-repo", owner, repo).await?;
            if !resp.status().is_success() {
                return Err(refused(
                    &resp,
                    format!("GitHub API 响应失败: {}", resp.status()),
                ));
            }

            #[derive(Deserialize)]
            struct GitHubOwner {
                avatar_url: Option<String>,
            }

            #[derive(Deserialize)]
            struct GitHubRepoPayload {
                name: String,
                description: Option<String>,
                stargazers_count: Option<u64>,
                forks_count: Option<u64>,
                language: Option<String>,
                default_branch: Option<String>,
                homepage: Option<String>,
                #[serde(default)]
                license: Option<yezi_model::catalog_models::GitHubLicense>,
                #[serde(default)]
                owner: Option<GitHubOwner>,
            }

            let payload: GitHubRepoPayload = resp.json().map_err(|e| e.to_string())?;

            let license = payload.license.unwrap_or_default();
            Ok(ForgeRepoInfo::from_counts(
                payload.name,
                payload.description,
                payload.stargazers_count,
                payload.forks_count,
                payload.language,
                payload.default_branch,
                payload.homepage,
            )
            .with_license_and_avatar(license.resolve(), payload.owner.and_then(|o| o.avatar_url))
            .with_license_metadata(license.spdx_id.into_iter().collect(), license.name))
        })
    }

    fn fetch_latest_release<'a>(
        &'a self,
        _host: &'a str,
        owner: &'a str,
        repo: &'a str,
        token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeReleaseInfo, FetchFailure>> {
        Box::pin(async move {
            let headers = api_headers(GITHUB_ACCEPT_VALUE, token, AuthScheme::Bearer);

            let url = yezi_model::github_meta::github_latest_release_endpoint(owner, repo);
            let resp = get_github(&url, &headers, "forge-release", owner, repo).await?;
            if !resp.status().is_success() {
                return Err(refused(
                    &resp,
                    format!("获取 GitHub Release 失败: HTTP {}", resp.status()),
                ));
            }

            #[derive(Deserialize)]
            struct GitHubAsset {
                name: String,
                browser_download_url: String,
                size: u64,
            }

            #[derive(Deserialize)]
            struct GitHubRelease {
                tag_name: String,
                name: Option<String>,
                body: Option<String>,
                published_at: Option<String>,
                assets: Vec<GitHubAsset>,
            }

            let release: GitHubRelease = resp.json().map_err(|e| e.to_string())?;

            let assets = parse_assets(
                release
                    .assets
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
