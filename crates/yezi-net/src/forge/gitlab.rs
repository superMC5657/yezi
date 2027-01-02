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

pub struct GitLabProvider;

fn project_url(host: &str, owner: &str, repo: &str) -> String {
    format!(
        "https://{host}/api/v4/projects/{}%2F{}",
        urlencoding::encode(owner),
        urlencoding::encode(repo)
    )
}

impl ForgeProvider for GitLabProvider {
    fn forge_type(&self) -> ForgeType {
        ForgeType::GitLab
    }

    fn fetch_license_files<'a>(
        &'a self,
        coord: &'a super::UniversalRepoCoord,
        token: Option<&'a str>,
        scope: super::LicenseScope<'a>,
    ) -> BoxFuture<'a, Result<super::LicenseFiles, super::LicenseReadError>> {
        let project = project_url(&coord.host, &coord.owner, &coord.repo);
        Box::pin(super::license_files::read(
            super::license_files::Api::GitLab,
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
            let headers = api_headers(JSON_ACCEPT_VALUE, token, AuthScheme::Bearer);

            let url = format!("{}?license=true", project_url(host, owner, repo));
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
                    format!("GitLab API 响应失败: HTTP {}", resp.status()),
                ));
            }

            #[derive(Deserialize)]
            struct GitLabNamespace {
                avatar_url: Option<String>,
            }

            #[derive(Deserialize)]
            struct GitLabRepoPayload {
                name: String,
                description: Option<String>,
                star_count: Option<u64>,
                forks_count: Option<u64>,
                default_branch: Option<String>,
                #[serde(default)]
                license: Option<serde_json::Value>,
                #[serde(default)]
                avatar_url: Option<String>,
                #[serde(default)]
                namespace: Option<GitLabNamespace>,
            }

            let payload: GitLabRepoPayload = resp.json().map_err(|e| e.to_string())?;
            let license =
                extract_license_value(payload.license.as_ref()).map(|s| s.to_ascii_uppercase());
            let raw = payload.license.as_ref();
            let key = raw
                .and_then(|v| v.get("key"))
                .filter(|v| !v.is_null())
                .map(|v| v.as_str().ok_or("invalid license key"))
                .transpose()?;
            let title = raw.and_then(|v| v.get("name")?.as_str()).map(str::to_owned);
            let avatar = payload
                .namespace
                .and_then(|n| n.avatar_url)
                .filter(|s| !s.trim().is_empty())
                .or(payload.avatar_url);

            Ok(ForgeRepoInfo::from_counts(
                payload.name,
                payload.description,
                payload.star_count,
                payload.forks_count,
                None,
                Some(payload.default_branch.unwrap_or_else(|| "HEAD".into())),
                None,
            )
            .with_license_and_avatar(license, avatar)
            .with_license_metadata(
                key.into_iter().map(str::to_ascii_uppercase).collect(),
                title,
            ))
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
            let headers = api_headers(JSON_ACCEPT_VALUE, token, AuthScheme::Bearer);

            #[derive(Deserialize)]
            struct GitLabAssetLink {
                name: String,
                url: String,
                direct_asset_url: Option<String>,
            }

            #[derive(Deserialize)]
            struct GitLabReleaseAssets {
                links: Option<Vec<GitLabAssetLink>>,
            }

            #[derive(Deserialize)]
            struct GitLabReleasePayload {
                tag_name: String,
                name: Option<String>,
                description: Option<String>,
                released_at: Option<String>,
                assets: Option<GitLabReleaseAssets>,
            }

            let project = project_url(host, owner, repo);
            let latest_url = format!("{project}/releases/permalink/latest");
            let spec = HttpRequestSpec {
                observe_host_quota: Some(host),
                ..HttpRequestSpec::api_get()
            };
            let resp = HttpExecutor::get(spec, &latest_url, &headers)
                .await
                .result
                .map_err(request_failure)?;

            let release: GitLabReleasePayload = if resp.status().is_success() {
                resp.json().map_err(|e| e.to_string())?
            } else {
                // 回退到 /releases 列表首项
                let list_url = format!("{project}/releases?per_page=1");
                let list_resp = HttpExecutor::get(spec, &list_url, &headers)
                    .await
                    .result
                    .map_err(request_failure)?;
                if !list_resp.status().is_success() {
                    return Err(refused(
                        &list_resp,
                        format!("获取 GitLab Release 失败: HTTP {}", list_resp.status()),
                    ));
                }
                let list: Vec<GitLabReleasePayload> =
                    list_resp.json().map_err(|e| e.to_string())?;
                list.into_iter()
                    .next()
                    .ok_or_else(|| "该 GitLab 项目未找到任何 Release".to_string())?
            };

            let links = release.assets.and_then(|a| a.links).unwrap_or_default();
            let assets = parse_assets(links.into_iter().map(|l| {
                let dl_url = l.direct_asset_url.unwrap_or(l.url);
                (l.name, dl_url, 0)
            }));

            Ok(ForgeReleaseInfo {
                tag_name: release.tag_name,
                name: release.name,
                body: release.description,
                published_at: release.released_at,
                assets,
            })
        })
    }
}
