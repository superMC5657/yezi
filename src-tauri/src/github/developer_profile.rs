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
#[derive(Debug)]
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

    pub async fn fetch_developer_profile(
        &self,
        developer: &str,
        token: Option<&str>,
    ) -> Result<DeveloperProfile, String> {
        // 无缓存上下文的入口：etag 为 None 即普通 GET。
        // 持有 DB 的调用方使用 fetch_developer_profile_with_cache，并经
        // db.get_etag/save_etag 持久化（见 `commands::forge::get_developer_profile`）。
        Ok(self
            .fetch_developer_profile_with_cache(
                developer,
                token,
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                None,
            )
            .await?
            .profile)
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
        let dev = super::validate_github_username(developer)?;

        let client = super::http::build_api_client()?;

        let headers = super::http::bearer_headers(token);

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
            crate::check_auth_expired(401, "developer_profile");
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
mod developer_profile_tests {
    use super::CachedEtagPayload;
    use crate::github::developer_starred::test_support::*;
    use std::collections::HashMap;
    #[tokio::test]
    async fn test_profile_fetch_sends_if_none_match() {
        let mut routes = HashMap::new();
        routes.insert(
            "/users/someone".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"user-etag-1\"".to_string()),
                body: user_json("someone"),
                honor_inm: None,
            },
        );
        routes.insert(
            "/users/someone/repos?sort=updated&per_page=100".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"repos-etag-1\"".to_string()),
                body: repos_json(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let user_cache = CachedEtagPayload {
            etag: Some("\"cached-user-etag\"".to_string()),
            payload: None,
        };
        let repos_cache = CachedEtagPayload {
            etag: Some("\"cached-repos-etag\"".to_string()),
            payload: None,
        };
        let fetched = svc
            .fetch_developer_profile_with_cache(
                "someone",
                None,
                user_cache,
                repos_cache,
                Some(&srv.base),
            )
            .await
            .unwrap();
        assert_eq!(fetched.profile.login, "someone");
        // 必须在两个接口上均发送 If-None-Match 请求头（ETag 条件请求路径）。
        let seen = srv.seen_inm.lock().unwrap();
        assert_eq!(
            seen.get("/users/someone").cloned().flatten().as_deref(),
            Some("\"cached-user-etag\"")
        );
        assert_eq!(
            seen.get("/users/someone/repos?sort=updated&per_page=100")
                .cloned()
                .flatten()
                .as_deref(),
            Some("\"cached-repos-etag\"")
        );
        // 200 响应必须返回全新的 ETag 写入记录，供调用方通过 save_etag 进行持久化。
        let etag_of = |suffix: &str| {
            fetched
                .etag_writes
                .iter()
                .find(|w| w.url.ends_with(suffix))
                .map(|w| w.etag.clone())
        };
        assert_eq!(
            etag_of("/users/someone").as_deref(),
            Some("\"user-etag-1\"")
        );
        assert_eq!(
            etag_of("/repos?sort=updated&per_page=100").as_deref(),
            Some("\"repos-etag-1\"")
        );
        assert!(fetched.touched.is_empty());
    }

    #[tokio::test]
    async fn test_profile_fetch_honors_304_from_cache() {
        let mut routes = HashMap::new();
        routes.insert(
            "/users/someone".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"user-etag-2\"".to_string()),
                body: user_json("WRONG"),
                honor_inm: Some("\"user-etag-1\"".to_string()),
            },
        );
        routes.insert(
            "/users/someone/repos?sort=updated&per_page=100".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"repos-etag-2\"".to_string()),
                body: "[]".to_string(),
                honor_inm: Some("\"repos-etag-1\"".to_string()),
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let user_cache = CachedEtagPayload {
            etag: Some("\"user-etag-1\"".to_string()),
            payload: Some(user_json("someone")),
        };
        let repos_cache = CachedEtagPayload {
            etag: Some("\"repos-etag-1\"".to_string()),
            payload: Some(repos_json()),
        };
        let fetched = svc
            .fetch_developer_profile_with_cache(
                "someone",
                None,
                user_cache,
                repos_cache,
                Some(&srv.base),
            )
            .await
            .unwrap();
        // 响应 304 时：沿用缓存载荷，无需持久化新的缓存条目，两个端点均需刷新检查时间。
        let profile = &fetched.profile;
        assert_eq!(profile.login, "someone");
        assert!(fetched.etag_writes.is_empty());
        assert_eq!(fetched.touched.len(), 2);
        assert!(profile.repos.iter().any(|r| r.full_name == "someone/r1"));
    }

    #[tokio::test]
    async fn test_profile_marks_repos_truncated_against_public_repos() {
        // 截断标注：public_repos > 实际行数即 repos_truncated=true（单页 30 条
        // 无翻页，前端据此明示截断）；计数一致（或 user 端点缺席归一为行数）不误标。
        let repos_body = repos_json();
        let user = |public_repos: u64| {
            serde_json::json!({
                "login": "someone",
                "name": "someone",
                "html_url": "https://github.com/someone",
                "public_repos": public_repos,
                "followers": 0u64,
                "following": 0u64
            })
            .to_string()
        };

        let mut routes = HashMap::new();
        routes.insert(
            "/users/someone".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: user(5),
                honor_inm: None,
            },
        );
        routes.insert(
            "/users/someone/repos?sort=updated&per_page=100".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: repos_body.clone(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let profile = svc
            .fetch_developer_profile_with_cache(
                "someone",
                None,
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                Some(&srv.base),
            )
            .await
            .unwrap()
            .profile;
        assert_eq!(profile.repos.len(), 1);
        assert!(profile.repos_truncated, "public_repos=5 > 1 行必须标注截断");
        assert_eq!(profile.public_repos, 5);

        let mut routes = HashMap::new();
        routes.insert(
            "/users/someone".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: user(1),
                honor_inm: None,
            },
        );
        routes.insert(
            "/users/someone/repos?sort=updated&per_page=100".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: repos_body,
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let profile = svc
            .fetch_developer_profile_with_cache(
                "someone",
                None,
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                Some(&srv.base),
            )
            .await
            .unwrap()
            .profile;
        assert!(!profile.repos_truncated, "计数一致不误标");
        assert_eq!(profile.public_repos, 1);
    }

    #[tokio::test]
    async fn test_profile_fetch_rejects_invalid_developer_handles_without_network() {
        let routes = HashMap::new();
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let over_39 = "a".repeat(40);
        for bad in [
            "",
            "   ",
            "../user/emails",
            "..%2Fuser%2Femails",
            "foo/bar",
            "foo\\bar",
            "..",
            ".",
            "foo?per_page=1#",
            "foo#bar",
            "foo%20bar",
            "foo bar",
            "-foo",
            "foo-",
            "foo--bar",
            over_39.as_str(),
        ] {
            let err = svc
                .fetch_developer_profile_with_cache(
                    bad,
                    Some("gho_secret_token"),
                    CachedEtagPayload::default(),
                    CachedEtagPayload::default(),
                    Some(&srv.base),
                )
                .await
                .expect_err(&format!("invalid handle {bad:?} must be rejected"));
            assert!(!err.is_empty());
        }
        assert!(
            srv.seen_inm.lock().unwrap().is_empty(),
            "rejected developer handles must never trigger HTTP requests"
        );
        // 合法账号通过校验函数
        for ok in ["a", "foo-bar", "foo123", &"a".repeat(39)] {
            assert_eq!(crate::github::validate_github_username(ok).unwrap(), ok);
        }
    }

    fn sample_catalog_item(
        id: &str,
        owner: &str,
        repo: &str,
        name: &str,
        verified: bool,
    ) -> crate::github::models::CatalogItem {
        crate::github::models::CatalogItem {
            id: id.to_string(),
            name: name.to_string(),
            owner: owner.to_string(),
            repo: repo.to_string(),
            icon: "https://example.com/icon.png".to_string(),
            icon_bg: "#112233".to_string(),
            description: "中文描述".to_string(),
            description_en: Some("English desc".to_string()),
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            aliases: vec![],
            alternatives: vec![],
            default_version: "v1.2.3".to_string(),
            added_at: None,
            license: "MIT".to_string(),
            stars: 42,
            forks: 7,
            is_verified: verified,
            homepage: None,
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: vec!["windows".to_string(), "linux".to_string()],
            identifiers: std::collections::HashMap::new(),
        }
    }

    #[tokio::test]
    async fn test_profile_enriches_catalog_metadata_and_merges_missing_cataloged_items() {
        let mut routes = HashMap::new();
        routes.insert(
            "/users/someone".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({
                    "login": "someone",
                    "name": "Someone",
                    "html_url": "https://github.com/someone",
                    "public_repos": 5u64,
                    "followers": 9u64,
                    "following": 1u64
                })
                .to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/users/someone/repos?sort=updated&per_page=100".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!([
                    {
                        "name": "r1",
                        "full_name": "someone/r1",
                        "html_url": "https://github.com/someone/r1",
                        "description": "remote desc",
                        "stargazers_count": 50u64,
                        "forks_count": 3u64,
                        "language": "Rust",
                        "fork": false,
                        "archived": false,
                        "pushed_at": "2026-12-01T10:00:00Z"
                    },
                    {
                        "name": "forked",
                        "full_name": "someone/forked",
                        "html_url": "https://github.com/someone/forked",
                        "description": "fork desc",
                        "stargazers_count": 1u64,
                        "forks_count": 0u64,
                        "language": "Go",
                        "fork": true,
                        "archived": true,
                        "pushed_at": "2026-11-01T10:00:00Z",
                        "license": { "key": "apache-2.0", "spdx_id": "Apache-2.0" }
                    }
                ])
                .to_string(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;

        let remote_item = sample_catalog_item("someone/r1", "someone", "r1", "App R1", true);
        let omitted_local = sample_catalog_item(
            "someone/localapp",
            "someone",
            "localapp",
            "Local App",
            false,
        );
        let svc = crate::github::CatalogService::with_items(vec![remote_item]);
        svc.set_collected_items(vec![omitted_local]);

        let profile = svc
            .fetch_developer_profile_with_cache(
                "someone",
                None,
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                Some(&srv.base),
            )
            .await
            .unwrap()
            .profile;

        assert!(!profile.is_offline_fallback);
        // 远端 2 条 < public_repos 5，即使补并本地 1 条后也必须保持截断提示准确。
        assert!(profile.repos_truncated);
        assert_eq!(profile.repos.len(), 3);

        let r1 = profile.repos.iter().find(|r| r.id == "someone/r1").unwrap();
        assert!(r1.in_catalog);
        assert_eq!(r1.name, "App R1");
        assert_eq!(r1.description.as_deref(), Some("中文描述"));
        assert_eq!(r1.description_en.as_deref(), Some("English desc"));
        assert_eq!(r1.icon.as_deref(), Some("https://example.com/icon.png"));
        assert_eq!(r1.icon_bg.as_deref(), Some("#112233"));
        assert_eq!(r1.platforms, vec!["windows", "linux"]);
        assert_eq!(r1.license.as_deref(), Some("MIT"));
        assert!(r1.is_verified);
        assert_eq!(r1.source.as_deref(), Some("remote"));
        assert_eq!(r1.pushed_at.as_deref(), Some("2026-12-01T10:00:00Z"));
        assert!(!r1.is_fork);
        assert!(!r1.is_archived);

        let forked = profile
            .repos
            .iter()
            .find(|r| r.id == "someone/forked")
            .unwrap();
        assert!(!forked.in_catalog);
        assert!(forked.is_fork);
        assert!(forked.is_archived);
        assert_eq!(forked.license.as_deref(), Some("Apache-2.0"));
        assert_eq!(forked.pushed_at.as_deref(), Some("2026-11-01T10:00:00Z"));

        let merged_local = profile
            .repos
            .iter()
            .find(|r| r.id == "someone/localapp")
            .unwrap();
        assert!(merged_local.in_catalog);
        assert!(!merged_local.is_verified);
        assert_eq!(merged_local.source.as_deref(), Some("local"));
        assert_eq!(merged_local.platforms, vec!["windows", "linux"]);
    }

    #[tokio::test]
    async fn test_profile_offline_fallback_does_not_fabricate_followers_or_bio() {
        let srv = spawn_mock(HashMap::new()).await;
        let item = sample_catalog_item("someone/app1", "someone", "app1", "App One", true);
        let svc = crate::github::CatalogService::with_items(vec![item]);

        let profile = svc
            .fetch_developer_profile_with_cache(
                "someone",
                None,
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                Some(&srv.base),
            )
            .await
            .unwrap()
            .profile;

        assert!(profile.is_offline_fallback);
        assert_eq!(
            profile.account_type,
            crate::models::GitHubAccountType::Unknown
        );
        assert_eq!(profile.followers, 0);
        assert!(profile.bio.is_none());
        assert!(!profile.repos_truncated);
        assert_eq!(profile.public_repos, 1);
        assert_eq!(profile.repos.len(), 1);
        assert_eq!(profile.repos[0].source.as_deref(), Some("remote"));
    }

    #[tokio::test]
    async fn test_profile_marks_organization_accounts() {
        let mut routes = HashMap::new();
        routes.insert(
            "/users/myorg".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({
                    "login": "myorg",
                    "name": "My Org",
                    "html_url": "https://github.com/myorg",
                    "type": "Organization",
                    "public_repos": 0u64,
                    "followers": 12u64,
                    "following": 0u64
                })
                .to_string(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let profile = svc
            .fetch_developer_profile_with_cache(
                "myorg",
                None,
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                Some(&srv.base),
            )
            .await
            .unwrap()
            .profile;
        assert_eq!(
            profile.account_type,
            crate::models::GitHubAccountType::Organization
        );
    }

    #[tokio::test]
    async fn test_profile_maps_all_github_account_roles() {
        use crate::models::GitHubAccountType;

        let cases = [
            ("alice", Some("User"), GitHubAccountType::User),
            ("dependabot-bot", Some("Bot"), GitHubAccountType::Bot),
            (
                "migrated-user",
                Some("Mannequin"),
                GitHubAccountType::Mannequin,
            ),
            (
                "corp-ent",
                Some("Enterprise"),
                GitHubAccountType::Enterprise,
            ),
            ("minimal-user", None, GitHubAccountType::User),
            ("mystery", Some("Alien"), GitHubAccountType::Unknown),
        ];

        let mut routes = HashMap::new();
        for (login, raw_type, _) in &cases {
            let mut body = serde_json::json!({
                "login": login,
                "name": login,
                "html_url": format!("https://github.com/{}", login),
                "public_repos": 0u64,
                "followers": 0u64,
                "following": 0u64
            });
            if let Some(t) = raw_type {
                body["type"] = serde_json::json!(t);
            }
            routes.insert(
                format!("/users/{}", login),
                MockResp {
                    status: 200,
                    reason: "OK",
                    etag: None,
                    body: body.to_string(),
                    honor_inm: None,
                },
            );
        }

        let srv = spawn_mock(routes).await;
        let svc = test_service();
        for (login, _, expected_type) in cases {
            let profile = svc
                .fetch_developer_profile_with_cache(
                    login,
                    None,
                    CachedEtagPayload::default(),
                    CachedEtagPayload::default(),
                    Some(&srv.base),
                )
                .await
                .unwrap()
                .profile;
            assert_eq!(profile.account_type, expected_type, "login={}", login);
        }
    }
}
