use super::catalog_service::{MergedOrigin, CATALOG_SOURCE_LOCAL, CATALOG_SOURCE_REMOTE};
use super::models::{CatalogItem, GitHubRepoResponse, GitHubUserResponse};
use super::CatalogService;
use crate::models::{DeveloperProfile, DeveloperRepoItem};
use crate::repositories::EtagWrite;
use reqwest::header::HeaderMap;
use std::collections::HashSet;

pub(crate) use super::http::EtagGetOutcome;

/// 调用方传入的单端点条件请求缓存（`etag` 与对应可恢复载荷）。
#[derive(Debug, Default, Clone)]
pub struct CachedEtagPayload {
    pub etag: Option<String>,
    pub payload: Option<String>,
}

/// ETag 感知的开发者画像拉取结果。
#[derive(Debug, Clone)]
pub struct DeveloperProfileFetch {
    pub profile: DeveloperProfile,
    /// `200` 响应的 ETag 写入记录：调用方经 `save_etag` 落库。
    pub etag_writes: Vec<EtagWrite>,
    /// `304` 且以缓存载荷恢复的端点：调用方经 `touch_etag` 刷新检查时间。
    pub touched: Vec<String>,
}

enum EtagJsonSource {
    Fresh,
    Cached,
}

/// 解析 `EtagGetOutcome` 并记录 `etag_writes`（200 带 ETag）或 `touched`（304 命中缓存）。
fn resolve_etag_json<T: serde::de::DeserializeOwned>(
    outcome: EtagGetOutcome,
    endpoint: &str,
    cached_payload: Option<String>,
    now: i64,
    etag_writes: &mut Vec<EtagWrite>,
    touched: &mut Vec<String>,
) -> Result<Option<T>, (EtagJsonSource, serde_json::Error)> {
    match outcome {
        EtagGetOutcome::Fresh { text, etag } => {
            let parsed: T = serde_json::from_str(&text).map_err(|e| (EtagJsonSource::Fresh, e))?;
            if let Some(et) = etag {
                etag_writes.push(EtagWrite {
                    url: endpoint.to_string(),
                    etag: et,
                    payload: text,
                    timestamp: now,
                });
            }
            Ok(Some(parsed))
        }
        EtagGetOutcome::NotModified => match cached_payload {
            Some(payload) => {
                let parsed: T =
                    serde_json::from_str(&payload).map_err(|e| (EtagJsonSource::Cached, e))?;
                touched.push(endpoint.to_string());
                Ok(Some(parsed))
            }
            None => Ok(None),
        },
        EtagGetOutcome::Failed | EtagGetOutcome::Unauthorized => Ok(None),
    }
}

fn non_empty_opt(s: &str) -> Option<String> {
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn origin_flags(origin: MergedOrigin) -> (bool, String) {
    match origin {
        MergedOrigin::Remote { verified, .. } => (verified, CATALOG_SOURCE_REMOTE.to_string()),
        MergedOrigin::Local => (false, CATALOG_SOURCE_LOCAL.to_string()),
    }
}

struct CatalogRepoProjection {
    name: String,
    default_version: String,
    description: Option<String>,
    description_en: Option<String>,
    icon: Option<String>,
    icon_bg: Option<String>,
    platforms: Vec<String>,
    license: Option<String>,
    is_verified: bool,
    source: String,
}

impl CatalogRepoProjection {
    fn from_item(item: &CatalogItem, origin: MergedOrigin) -> Self {
        let (is_verified, source) = origin_flags(origin);
        Self {
            name: item.name.clone(),
            default_version: item.default_version.clone(),
            description: non_empty_opt(&item.description),
            description_en: item.description_en.as_deref().and_then(non_empty_opt),
            icon: non_empty_opt(&item.icon),
            icon_bg: non_empty_opt(&item.icon_bg),
            platforms: item.platforms.clone(),
            license: non_empty_opt(&item.license),
            is_verified,
            source,
        }
    }
}

fn catalog_item_to_repo_item(item: &CatalogItem, origin: MergedOrigin) -> DeveloperRepoItem {
    let proj = CatalogRepoProjection::from_item(item, origin);
    DeveloperRepoItem {
        id: item.id.clone(),
        name: proj.name,
        full_name: format!("{}/{}", item.owner, item.repo),
        description: proj.description,
        html_url: format!("https://github.com/{}/{}", item.owner, item.repo),
        stars: item.stars,
        forks: item.forks,
        language: None,
        has_releases: true,
        in_catalog: true,
        latest_release_tag: Some(proj.default_version),
        is_fork: false,
        is_archived: false,
        pushed_at: None,
        license: proj.license,
        icon: proj.icon,
        icon_bg: proj.icon_bg,
        description_en: proj.description_en,
        platforms: proj.platforms,
        is_verified: proj.is_verified,
        source: Some(proj.source),
    }
}

impl CatalogService {
    /// 合并目录中归属 `owner`（大小写不敏感）的条目投影为开发者仓库行（离线兜底及远端缺口补并共用）。
    pub fn collect_by_owner(&self, owner: &str) -> Vec<DeveloperRepoItem> {
        self.read_store()
            .merged()
            .filter(|(i, _)| i.owner.eq_ignore_ascii_case(owner))
            .map(|(i, origin)| catalog_item_to_repo_item(i, origin))
            .collect()
    }

    fn catalog_repo_projection(&self, full_name: &str) -> Option<CatalogRepoProjection> {
        let key = crate::forge::canonical_app_id(full_name)?;
        self.read_store()
            .get_with_origin(&key)
            .map(|(item, origin)| CatalogRepoProjection::from_item(item, origin))
    }

    /// 通用 ETag GET（委托到 `super::http::get_with_etag`）。
    pub(crate) async fn get_with_etag(
        client: &reqwest::Client,
        canonical_url: &str,
        api_base: Option<&str>,
        base_headers: &HeaderMap,
        cached_etag: Option<&str>,
    ) -> EtagGetOutcome {
        super::http::get_with_etag(client, canonical_url, api_base, base_headers, cached_etag).await
    }

    /// ETag 感知的开发者画像拉取：并发请求 `/users/{dev}` 与 `/users/{dev}/repos`，
    /// 304 从缓存载荷恢复，401 上报登录过期，失败或限流时降级本地目录兜底。
    pub async fn fetch_developer_profile_with_cache(
        &self,
        developer: &str,
        token: Option<&str>,
        user_cache: CachedEtagPayload,
        repos_cache: CachedEtagPayload,
        api_base: Option<&str>,
    ) -> Result<DeveloperProfileFetch, String> {
        struct DeveloperProfile;
        let developer = super::validate_github_username(developer)?.to_ascii_lowercase();
        let credential = crate::request_scope::CredentialKey::current(token);
        let key = (
            developer.clone(),
            credential.clone(),
            api_base.map(str::to_owned),
            user_cache.etag.clone(),
            crate::request_scope::payload_id(user_cache.payload.as_deref()),
            repos_cache.etag.clone(),
            crate::request_scope::payload_id(repos_cache.payload.as_deref()),
            self.projection_version(),
        );
        let table = self
            .context
            .flights
            .get::<DeveloperProfile, _, Result<DeveloperProfileFetch, String>>();
        let result = table
            .run(key, || {
                self.fetch_developer_profile_once(
                    &developer,
                    token,
                    user_cache,
                    repos_cache,
                    api_base,
                )
            })
            .await;
        if !credential.is_current() {
            return Err("登录会话已更改，忽略旧请求结果".into());
        }
        result.as_ref().clone()
    }

    async fn fetch_developer_profile_once(
        &self,
        developer: &str,
        token: Option<&str>,
        user_cache: CachedEtagPayload,
        repos_cache: CachedEtagPayload,
        api_base: Option<&str>,
    ) -> Result<DeveloperProfileFetch, String> {
        let dev = super::validate_github_username(developer)?;

        let client = super::http::build_api_client()?;

        let headers = super::http::bearer_headers(token);

        let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, &headers);
        let user_key = Self::dev_user_endpoint(dev);
        let repos_key = Self::dev_repos_endpoint(dev);
        let (user_outcome, repos_outcome) = tokio::join!(
            Self::get_with_etag(
                &client,
                &user_key,
                api_base,
                &headers,
                user_cache.etag.as_deref(),
            ),
            Self::get_with_etag(
                &client,
                &repos_key,
                api_base,
                &headers,
                repos_cache.etag.as_deref(),
            ),
        );
        let has_token = token.is_some_and(|t| !t.trim().is_empty());
        if has_token
            && (matches!(user_outcome, EtagGetOutcome::Unauthorized)
                || matches!(repos_outcome, EtagGetOutcome::Unauthorized))
        {
            auth_attempt.check_401(401, "developer_profile");
        }
        let now = crate::now_secs();
        let mut etag_writes: Vec<EtagWrite> = Vec::new();
        let mut touched: Vec<String> = Vec::new();

        let parsed_user: Option<GitHubUserResponse> = resolve_etag_json(
            user_outcome,
            &user_key,
            user_cache.payload,
            now,
            &mut etag_writes,
            &mut touched,
        )
        .map_err(|(src, e)| match src {
            EtagJsonSource::Fresh => format!("解析 GitHub 用户数据失败: {}", e),
            EtagJsonSource::Cached => format!("解析本地 ETag 缓存失败: {}", e),
        })?;

        let is_offline_fallback = parsed_user.is_none();
        let (
            login,
            name,
            avatar_url,
            html_url,
            bio,
            company,
            blog,
            location,
            public_repos,
            followers,
            following,
            account_type,
        ) = if let Some(u) = parsed_user {
            let account_type =
                crate::models::GitHubAccountType::from_github_type(u.user_type.as_deref());
            (
                u.login,
                u.name,
                u.avatar_url
                    .unwrap_or_else(|| format!("https://avatars.githubusercontent.com/{}", dev)),
                u.html_url
                    .unwrap_or_else(|| format!("https://github.com/{}", dev)),
                u.bio,
                u.company,
                u.blog,
                u.location,
                u.public_repos.unwrap_or(0),
                u.followers.unwrap_or(0),
                u.following.unwrap_or(0),
                account_type,
            )
        } else {
            // 离线/限流降级：仅以收录库归属计数作画像提示，不伪造粉丝数与简介
            let matched_count = self.count_remote_by_owner(dev);

            (
                dev.to_string(),
                Some(dev.to_string()),
                format!("https://avatars.githubusercontent.com/{}", dev),
                format!("https://github.com/{}", dev),
                None,
                None,
                None,
                None,
                matched_count as u64,
                0,
                0,
                crate::models::GitHubAccountType::Unknown,
            )
        };

        // 仓库列表（ETag 条件请求：304 时用缓存 payload 恢复，失败时走 catalog 兜底）
        let repo_items: Vec<GitHubRepoResponse> = resolve_etag_json(
            repos_outcome,
            &repos_key,
            repos_cache.payload,
            now,
            &mut etag_writes,
            &mut touched,
        )
        .unwrap_or(None)
        .unwrap_or_default();

        let remote_fetched_count = repo_items.len();
        let mut repos: Vec<DeveloperRepoItem> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();

        if !repo_items.is_empty() {
            for r in repo_items {
                let repo_name = r.name.unwrap_or_default();
                let full_name = r
                    .full_name
                    .unwrap_or_else(|| format!("{}/{}", dev, repo_name));
                let canonical = crate::forge::canonical_app_id(&full_name)
                    .unwrap_or_else(|| full_name.to_lowercase());
                seen_ids.insert(canonical);

                let id = full_name.clone();
                let remote_license = r.license.as_ref().and_then(|l| l.resolve());
                let is_fork = r.fork.unwrap_or(false);
                let is_archived = r.archived.unwrap_or(false);
                let pushed_at = r.pushed_at.or(r.updated_at);
                let html_url = r
                    .html_url
                    .unwrap_or_else(|| format!("https://github.com/{}/{}", dev, repo_name));

                let proj = self.catalog_repo_projection(&full_name);
                let in_catalog = proj.is_some();
                let (
                    name,
                    description,
                    description_en,
                    latest_release_tag,
                    license,
                    icon,
                    icon_bg,
                    platforms,
                    is_verified,
                    source,
                ) = match proj {
                    Some(cat) => (
                        cat.name,
                        cat.description.or(r.description),
                        cat.description_en,
                        Some(cat.default_version),
                        cat.license.or(remote_license),
                        cat.icon,
                        cat.icon_bg,
                        cat.platforms,
                        cat.is_verified,
                        Some(cat.source),
                    ),
                    None => (
                        repo_name,
                        r.description,
                        None,
                        None,
                        remote_license,
                        None,
                        None,
                        Vec::new(),
                        false,
                        None,
                    ),
                };

                repos.push(DeveloperRepoItem {
                    id,
                    name,
                    full_name,
                    description,
                    html_url,
                    stars: r.stargazers_count.unwrap_or(0),
                    forks: r.forks_count.unwrap_or(0),
                    language: r.language,
                    has_releases: in_catalog,
                    in_catalog,
                    latest_release_tag,
                    is_fork,
                    is_archived,
                    pushed_at,
                    license,
                    icon,
                    icon_bg,
                    description_en,
                    platforms,
                    is_verified,
                    source,
                });
            }
        }

        // 补充远端列表因截断/离线未包含的本地及精选已收录应用（按 canonical id 去重）
        if repos.is_empty() {
            repos = self.collect_by_owner(dev);
        } else {
            for cat_repo in self.collect_by_owner(dev) {
                let key = crate::forge::canonical_app_id(&cat_repo.id)
                    .unwrap_or_else(|| cat_repo.id.to_lowercase());
                if seen_ids.insert(key) {
                    repos.push(cat_repo);
                }
            }
        }

        // 截断标注：离线降级不标截断；在线态按 `public_repos > 远端实拉行数` 判定，
        // 确保补并本地已收录应用不会反向掩盖远端仓库截断提示。
        let (effective_public_repos, repos_truncated) = if is_offline_fallback {
            (repos.len() as u64, false)
        } else {
            let eff = if public_repos == 0 {
                repos.len() as u64
            } else {
                public_repos
            };
            (eff, eff > remote_fetched_count as u64)
        };

        Ok(DeveloperProfileFetch {
            profile: DeveloperProfile {
                login,
                name,
                avatar_url,
                html_url,
                bio,
                company,
                blog,
                location,
                public_repos: effective_public_repos,
                followers,
                following,
                repos,
                repos_truncated,
                is_offline_fallback,
                account_type,
            },
            etag_writes,
            touched,
        })
    }
}

#[cfg(test)]
#[path = "developer_profile_tests.rs"]
mod developer_profile_tests;
