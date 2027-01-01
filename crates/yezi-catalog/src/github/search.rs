use super::CatalogService;
use crate::github::models::GitHubLicense;
use crate::models::AppSummary;
use serde::Deserialize;
use yezi_model::{FetchErrorKind, FetchFailure};

#[derive(Debug, Deserialize)]
struct OnlineSearchResponse {
    items: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct OnlineSearchItem {
    name: String,
    full_name: String,
    owner: OnlineSearchOwner,
    description: Option<String>,
    stargazers_count: u64,
    forks_count: u64,
    #[serde(default)]
    license: Option<GitHubLicense>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    topics: Option<Vec<String>>,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    visibility: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OnlineSearchOwner {
    login: String,
}

#[derive(Debug, Deserialize)]
struct OnlineRepoResponse {
    full_name: Option<String>,
    name: Option<String>,
    description: Option<String>,
    stargazers_count: Option<u64>,
    forks_count: Option<u64>,
    license: Option<GitHubLicense>,
    homepage: Option<String>,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    topics: Option<Vec<String>>,
}

fn coordinates<'a>(
    full_name: Option<&'a str>,
    owner: &'a str,
    repo: &'a str,
) -> (&'a str, &'a str) {
    full_name
        .filter(|name| crate::forge::canonical_app_id(name).is_some())
        .and_then(|name| name.split_once('/'))
        .unwrap_or((owner, repo))
}

pub(crate) use yezi_model::github_meta::is_private_flag;
pub use yezi_model::github_meta::repo_json_is_private;

/// 过滤掉搜索缓存载荷中的私有仓库条目（无令牌或 401 失效回退时的纵深防御）。
fn strip_private_search_items(data: &mut OnlineSearchResponse) {
    data.items.retain(|val| {
        let Some(obj) = val.as_object() else {
            return true;
        };
        let private = obj
            .get("private")
            .and_then(|p| p.as_bool())
            .unwrap_or(false);
        let visibility = obj.get("visibility").and_then(|p| p.as_str());
        !is_private_flag(private, visibility)
    });
}

/// Search API 载荷 → 卡片、私有仓库规范 id 集与 `(canonical_id, endpoint_url, raw_json)` 播种三元组（`probe=false` 置空图标，零 DB）。
async fn summaries_from_search(
    client: &reqwest::Client,
    data: OnlineSearchResponse,
    token: Option<&str>,
) -> (Vec<AppSummary>, Vec<String>, Vec<(String, String, String)>) {
    let mut items: Vec<OnlineSearchItem> = Vec::with_capacity(data.items.len());
    let mut repo_payloads: Vec<(String, String, String)> = Vec::with_capacity(data.items.len());
    for val in data.items {
        let raw_json = val.to_string();
        let Ok(it) = serde_json::from_value::<OnlineSearchItem>(val) else {
            continue;
        };
        let owner = it.owner.login.trim();
        let repo = it.full_name.split('/').nth(1).unwrap_or("").trim();
        if !owner.is_empty() && !repo.is_empty() {
            repo_payloads.push((
                crate::forge::canonical_app_id_from_parts(owner, repo),
                crate::github::github_repo_endpoint(owner, repo),
                raw_json,
            ));
        }
        items.push(it);
    }
    let private_ids: Vec<String> = items
        .iter()
        .filter(|it| is_private_flag(it.private, it.visibility.as_deref()))
        .filter_map(|it| crate::forge::canonical_app_id(&it.full_name))
        .collect();
    // `probe=false` 不发起任何 I/O，逐条顺序构造即可，无需并发 Future。
    let mut summaries = Vec::with_capacity(items.len());
    for it in items {
        let owner = it.owner.login;
        let repo = it.full_name.split('/').nth(1).unwrap_or("").to_string();
        if let Some(ref b) = it.default_branch {
            crate::icons::remember_repo_default_branch(&owner, &repo, b, token);
        }
        let description_en = it.description.clone();
        let description = it.description.unwrap_or_else(|| "开源软件项目".to_string());
        let topics = it.topics.unwrap_or_default();
        let license = it
            .license
            .as_ref()
            .and_then(GitHubLicense::resolve)
            .unwrap_or_else(|| "OpenSource".to_string());
        let homepage = it.homepage.filter(|h| !h.trim().is_empty());
        summaries.push(
            super::http::fallback_summary(
                client,
                it.full_name.to_lowercase(),
                it.name,
                owner,
                repo,
                description,
                description_en,
                it.stargazers_count,
                it.forks_count,
                license,
                &topics,
                homepage,
                false,
                None,
                token,
            )
            .await,
        );
    }
    (summaries, private_ids, repo_payloads)
}

/// 关键词在线搜索的 GitHub Search API 端点（纯函数，亦作 `api_etag_cache` 键）。
/// 空查询，或 `owner/repo` 形态翻到第 2 页以后（直查只占第 1 页），返回 `None`。
pub fn online_search_endpoint(
    query: &str,
    page: Option<u32>,
    per_page: Option<u32>,
) -> Option<String> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let eff_page = crate::config::LimitsConfig::normalize_online_search_page(page);
    if q.contains('/') && !q.contains(' ') && eff_page > 1 {
        return None;
    }
    let per_page = crate::config::get_project_config()
        .limits
        .clamp_online_search_per_page(per_page);
    Some(format!(
        "https://api.github.com/search/repositories?q={}+in:name,description&sort=stars&order=desc&per_page={}&page={}",
        urlencoding::encode(q),
        per_page,
        eff_page
    ))
}

/// 关键词在线搜索结果：卡片 + 待落库的新 ETag `(url, etag, payload)` + 是否 304 命中（需 touch）+ 是否回退旧载荷 + 单仓 JSON 播种对。
#[derive(Debug, Clone)]
pub struct OnlineSearchFetch {
    pub generation: super::ListGeneration,
    /// 服务端是否仍有下一页，先于本地隐藏与投影过滤计算。
    pub has_more: bool,
    pub summaries: Vec<AppSummary>,
    /// 本页私有仓库的规范 id（`private`/`visibility == "private"`）。
    pub private_ids: Vec<String>,
    pub etag_write: Option<(String, String, String)>,
    pub touched_url: Option<String>,
    /// 回退旧载荷时本次请求的失败原因。
    pub stale: Option<FetchErrorKind>,
    /// 各条目对应的 `(canonical_id, /repos/{owner}/{repo}, raw_json)`（供跨链路播种 `api_etag_cache`）。
    pub repo_payloads: Vec<(String, String, String)>,
}

/// 趋势榜只允许明确公开的仓库元数据进入持久化及后台流式补图。
pub fn repo_payload_is_public(text: &str) -> bool {
    let Some(obj) = serde_json::from_str::<serde_json::Value>(text).ok() else {
        return false;
    };
    match (
        obj.get("private").and_then(|v| v.as_bool()),
        obj.get("visibility"),
    ) {
        (Some(true), _) => false,
        (_, Some(visibility)) => visibility.as_str() == Some("public"),
        (Some(false), None) => true,
        _ => false,
    }
}

/// REST 验证过的载荷可替换已有行；GraphQL 播种必须保留既有 ETag。
pub enum RepoCacheWrite {
    Validated {
        url: String,
        etag: String,
        payload: String,
    },
    Seed {
        url: String,
        payload: String,
        /// 最新正式版确认没有可安装资产，平台无需再查。
        confirmed_other: bool,
    },
}

/// 单仓条件请求结果（区分 `200 Fresh` / `304 NotModified` / 失败后回退旧载荷）。
pub struct RepoEtagFetchOutcome {
    pub raw_license: Option<GitHubLicense>,
    pub item: AppSummary,
    pub cache_write: Option<RepoCacheWrite>,
    pub touched_url: Option<String>,
    /// 回退旧载荷时本次请求的失败原因。
    pub stale: Option<FetchErrorKind>,
    pub is_explicitly_public: bool,
}

impl CatalogService {
    /// 关键词在线搜索：登录后按游标查询，匿名走 REST 条件请求，失败可沿用旧载荷。
    #[allow(clippy::too_many_arguments)]
    pub async fn search_github_online(
        &self,
        query: &str,
        token: Option<&str>,
        page: Option<u32>,
        per_page: Option<u32>,
        cached_etag: Option<&str>,
        cached_payload: Option<&str>,
        api_base: Option<&str>,
        force_refresh: bool,
    ) -> Result<OnlineSearchFetch, FetchFailure> {
        struct SearchOnline;
        let cached_etag = cached_etag.filter(|_| {
            super::refresh::Resource::Search
                .mode(force_refresh)
                .allow_etag()
        });
        let credential = crate::request_scope::CredentialKey::current(token);
        let key = (
            online_search_endpoint(query, page, per_page),
            credential.clone(),
            force_refresh,
            cached_etag.map(str::to_owned),
            crate::request_scope::payload_id(cached_payload),
            api_base.map(str::to_owned),
            self.projection_version(),
        );
        let table = self
            .context
            .flights
            .get::<SearchOnline, _, Result<OnlineSearchFetch, FetchFailure>>();
        let result = table
            .run(key, || {
                self.search_github_online_once(
                    query,
                    token,
                    page,
                    per_page,
                    cached_etag,
                    cached_payload,
                    api_base,
                )
            })
            .await;
        if !credential.is_current() {
            return Err("登录会话已更改，忽略旧请求结果".into());
        }
        result.as_ref().clone()
    }

    #[allow(clippy::too_many_arguments)]
    async fn search_github_online_once(
        &self,
        query: &str,
        token: Option<&str>,
        page: Option<u32>,
        per_page: Option<u32>,
        cached_etag: Option<&str>,
        cached_payload: Option<&str>,
        api_base: Option<&str>,
    ) -> Result<OnlineSearchFetch, FetchFailure> {
        let Some(url) = online_search_endpoint(query, page, per_page) else {
            return Ok(OnlineSearchFetch {
                generation: Default::default(),
                summaries: Vec::new(),
                has_more: false,
                private_ids: Vec::new(),
                etag_write: None,
                touched_url: None,
                stale: None,
                repo_payloads: Vec::new(),
            });
        };
        let client = super::http::build_api_client()?;
        let headers = super::http::token_headers(token);
        let cached_ok =
            cached_payload.filter(|p| serde_json::from_str::<OnlineSearchResponse>(p).is_ok());
        let size = crate::config::get_project_config()
            .limits
            .clamp_online_search_per_page(per_page);
        if let Some(token) = token.filter(|s| !s.trim().is_empty()) {
            let result = self
                .list_page(
                    super::list_page::List::Search(&format!(
                        "{} in:name,description",
                        query.trim()
                    )),
                    token,
                    page.unwrap_or(1).max(1),
                    size as u32,
                    api_base,
                )
                .await;
            let (data, stale, has_more, generation) = match result {
                Ok(result) => {
                    let stale = result.stale_reason();
                    let data = OnlineSearchResponse { items: result.rows };
                    (data, stale, result.has_more, result.generation)
                }
                Err(
                    err @ (super::graphql::GqlError::HttpStatus(404)
                    | super::graphql::GqlError::InsufficientScopes
                    | super::graphql::GqlError::Forbidden(_)),
                ) => return Err(err.into()),
                Err(err) => {
                    let Some(mut cached) =
                        cached_ok.and_then(|body| serde_json::from_str(body).ok())
                    else {
                        return Err(err.into());
                    };
                    if matches!(err, super::graphql::GqlError::Unauthorized) {
                        strip_private_search_items(&mut cached);
                    }
                    let has_more = cached.items.len() >= size;
                    (cached, Some(err.kind()), has_more, Default::default())
                }
            };
            let (summaries, private_ids, repo_payloads) =
                summaries_from_search(&client, data, Some(token)).await;
            return Ok(OnlineSearchFetch {
                generation,
                has_more,
                summaries,
                private_ids,
                repo_payloads,
                stale,
                etag_write: None,
                touched_url: None,
            });
        }
        // 没有可用旧载荷时不发 `If-None-Match`，避免 304 后无物可回。
        let send_etag = cached_ok.and(cached_etag);
        let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, &headers);
        let (outcome, diag) =
            super::http::get_with_etag_diag(&client, &url, api_base, &headers, send_etag).await;
        use super::http::EtagGetOutcome;
        match outcome {
            EtagGetOutcome::Fresh { text, etag } => {
                let data: OnlineSearchResponse = serde_json::from_str(&text)
                    .map_err(|e| format!("解析 GitHub 搜索结果失败: {}", e))?;
                let has_more = data.items.len() >= size;
                let (summaries, private_ids, repo_payloads) =
                    summaries_from_search(&client, data, token).await;
                Ok(OnlineSearchFetch {
                    generation: Default::default(),
                    has_more,
                    summaries,
                    private_ids,
                    etag_write: etag.map(|e| (url, e, text)),
                    touched_url: None,
                    stale: None,
                    repo_payloads,
                })
            }
            EtagGetOutcome::NotModified => {
                let mut data: OnlineSearchResponse = cached_ok
                    .and_then(|p| serde_json::from_str(p).ok())
                    .ok_or_else(|| "GitHub 搜索缓存缺失".to_string())?;
                if token.is_none() {
                    strip_private_search_items(&mut data);
                }
                let has_more = data.items.len() >= size;
                let (summaries, private_ids, repo_payloads) =
                    summaries_from_search(&client, data, token).await;
                Ok(OnlineSearchFetch {
                    generation: Default::default(),
                    has_more,
                    summaries,
                    private_ids,
                    etag_write: None,
                    touched_url: Some(url),
                    stale: None,
                    repo_payloads,
                })
            }
            EtagGetOutcome::Unauthorized | EtagGetOutcome::Failed => {
                if diag.status == Some(404) {
                    return Err("GitHub 搜索请求失败（HTTP 404）".into());
                }
                let kind = super::http::failure_kind(&diag);
                let reason = match diag.status {
                    Some(code) => format!("GitHub 搜索请求失败（HTTP {}）", code),
                    None => format!(
                        "GitHub 搜索网络失败: {}",
                        diag.err_reason.as_deref().unwrap_or("network")
                    ),
                };
                let unauthorized = matches!(outcome, EtagGetOutcome::Unauthorized);
                if unauthorized {
                    auth_attempt.check_401(401, "op=search_online");
                }
                if let Some(mut data) =
                    cached_ok.and_then(|p| serde_json::from_str::<OnlineSearchResponse>(p).ok())
                {
                    if unauthorized || token.is_none() {
                        strip_private_search_items(&mut data);
                    }
                    let has_more = data.items.len() >= size;
                    let (summaries, private_ids, repo_payloads) =
                        summaries_from_search(&client, data, token).await;
                    return Ok(OnlineSearchFetch {
                        generation: Default::default(),
                        has_more,
                        summaries,
                        private_ids,
                        etag_write: None,
                        touched_url: None,
                        stale: Some(kind),
                        repo_payloads,
                    });
                }
                Err(FetchFailure::new(kind, reason))
            }
        }
    }

    /// 纯同步从 GitHub `/repos/{owner}/{repo}` JSON 文本构建 `AppSummary`（零网络、零 DB 直连）。
    pub(crate) fn parse_summary_from_repo_json(
        owner: &str,
        repo: &str,
        payload_json: &str,
        confirmed_icon: Option<String>,
    ) -> Result<AppSummary, String> {
        let repo_data: OnlineRepoResponse =
            serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
        let (owner, repo) = coordinates(repo_data.full_name.as_deref(), owner, repo);
        let repo_desc = repo_data.description.clone();
        let description = repo_desc.clone().unwrap_or_default();
        let license = repo_data
            .license
            .as_ref()
            .and_then(GitHubLicense::resolve)
            .unwrap_or_else(|| "unknown".to_string());
        let topics = repo_data.topics.unwrap_or_default();
        let cat = super::http::guess_category(Some(&description), repo_desc.as_deref(), &topics);
        Ok(AppSummary {
            core: crate::models::AppCore {
                id: crate::forge::canonical_app_id_from_parts(owner, repo),
                name: repo_data.name.unwrap_or_else(|| repo.to_string()),
                description_en: repo_desc,
                owner: owner.to_string(),
                repo: repo.to_string(),
                icon: confirmed_icon.unwrap_or_default(),
                icon_bg: cat.gradient.to_string(),
                description,
                stars: repo_data.stargazers_count.unwrap_or(0),
                forks: repo_data.forks_count.unwrap_or(0),
                license,
                latest_version: "latest".to_string(),
                category: cat.key.to_string(),
                category_name: cat.name.to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: repo_data.homepage.filter(|h| !h.trim().is_empty()),
                platforms: Vec::new(),
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        })
    }

    /// 从 GitHub `/repos/{owner}/{repo}` JSON 文本构建 `AppSummary`（`probe` 控制是否内联探测图标）。
    pub(crate) async fn build_summary_from_repo_json(
        client: &reqwest::Client,
        owner: &str,
        repo: &str,
        payload_json: &str,
        pre_confirmed: Option<String>,
        probe: bool,
        token: Option<&str>,
    ) -> Result<(AppSummary, Option<GitHubLicense>), String> {
        let repo_data: OnlineRepoResponse =
            serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
        let (owner, repo) = coordinates(repo_data.full_name.as_deref(), owner, repo);
        if let Some(ref b) = repo_data.default_branch {
            crate::icons::remember_repo_default_branch(owner, repo, b, token);
        }
        let repo_desc = repo_data.description.clone();
        let license = repo_data
            .license
            .as_ref()
            .and_then(GitHubLicense::resolve)
            .unwrap_or_else(|| "unknown".to_string());
        let topics = repo_data.topics.unwrap_or_default();
        let item = super::http::fallback_summary(
            client,
            crate::forge::canonical_app_id_from_parts(owner, repo),
            repo_data.name.unwrap_or_else(|| repo.to_string()),
            owner.to_string(),
            repo.to_string(),
            repo_desc.clone().unwrap_or_default(),
            repo_desc,
            repo_data.stargazers_count.unwrap_or(0),
            repo_data.forks_count.unwrap_or(0),
            license,
            &topics,
            repo_data.homepage,
            probe,
            pre_confirmed,
            token,
        )
        .await;
        Ok((item, repo_data.license))
    }

    /// 区分 `304 NotModified` 与旧载荷回退的单仓条件拉取，供 `enrich_trend_repos` 等续期软 TTL 使用。
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_online_repo_with_etag_outcome(
        &self,
        owner: &str,
        repo: &str,
        token: Option<&str>,
        pre_confirmed: Option<String>,
        cached_etag: Option<String>,
        cached_payload: Option<String>,
        probe_icons: bool,
        api_base: Option<&str>,
    ) -> Result<RepoEtagFetchOutcome, FetchErrorKind> {
        self.fetch_online_repo_with_etag_outcome_at(
            owner,
            repo,
            token,
            pre_confirmed,
            cached_etag,
            cached_payload,
            probe_icons,
            api_base,
            None,
        )
        .await
    }

    /// `fetch_online_repo_with_etag_outcome` 的可换 API 基址实现（`api_base` 仅测试指向本地 mock）。
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn fetch_online_repo_with_etag_outcome_at(
        &self,
        owner: &str,
        repo: &str,
        token: Option<&str>,
        pre_confirmed: Option<String>,
        cached_etag: Option<String>,
        cached_payload: Option<String>,
        probe_icons: bool,
        api_base: Option<&str>,
        stop: Option<&super::http::BatchStop>,
    ) -> Result<RepoEtagFetchOutcome, FetchErrorKind> {
        let client = crate::shared_http_client();
        let headers = super::http::token_headers(token);

        let url = crate::github::github_repo_endpoint(owner, repo);

        let (outcome, diag, _) = super::http::get_with_etag_diag_inner(
            &client,
            &url,
            api_base,
            &headers,
            cached_etag.as_deref(),
            stop,
        )
        .await;
        match outcome {
            super::http::EtagGetOutcome::Fresh { text, etag } => {
                let (item, raw_license) = Self::build_summary_from_repo_json(
                    &client,
                    owner,
                    repo,
                    &text,
                    pre_confirmed,
                    probe_icons,
                    token,
                )
                .await
                .map_err(|_| FetchErrorKind::Unavailable)?;
                let is_explicitly_public = repo_payload_is_public(&text);
                let cache_write = etag.map(|etag| RepoCacheWrite::Validated {
                    url,
                    etag,
                    payload: text,
                });
                Ok(RepoEtagFetchOutcome {
                    raw_license,
                    item,
                    cache_write,
                    touched_url: None,
                    stale: None,
                    is_explicitly_public,
                })
            }
            super::http::EtagGetOutcome::NotModified => {
                if let Some(ref cached_text) = cached_payload {
                    let (item, raw_license) = Self::build_summary_from_repo_json(
                        &client,
                        owner,
                        repo,
                        cached_text,
                        pre_confirmed,
                        probe_icons,
                        token,
                    )
                    .await
                    .map_err(|_| FetchErrorKind::Unavailable)?;
                    return Ok(RepoEtagFetchOutcome {
                        raw_license,
                        item,
                        cache_write: None,
                        touched_url: Some(url),
                        stale: None,
                        is_explicitly_public: repo_payload_is_public(cached_text),
                    });
                }
                Err(FetchErrorKind::Unavailable)
            }
            super::http::EtagGetOutcome::Unauthorized | super::http::EtagGetOutcome::Failed => {
                Self::stale_repo_outcome(
                    &client,
                    owner,
                    repo,
                    cached_payload.as_deref(),
                    pre_confirmed,
                    probe_icons,
                    token,
                    super::http::failure_kind(&diag),
                )
                .await
            }
        }
    }

    /// 单仓远端不可用时回退旧载荷并附上失败原因；没有可解析的旧载荷时返回本次失败原因。
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn stale_repo_outcome(
        client: &reqwest::Client,
        owner: &str,
        repo: &str,
        cached_payload: Option<&str>,
        pre_confirmed: Option<String>,
        probe_icons: bool,
        token: Option<&str>,
        failure: FetchErrorKind,
    ) -> Result<RepoEtagFetchOutcome, FetchErrorKind> {
        if let Some(cached_text) = cached_payload {
            if let Ok((item, raw_license)) = Self::build_summary_from_repo_json(
                client,
                owner,
                repo,
                cached_text,
                pre_confirmed,
                probe_icons,
                token,
            )
            .await
            {
                return Ok(RepoEtagFetchOutcome {
                    raw_license,
                    item,
                    cache_write: None,
                    touched_url: None,
                    stale: Some(failure),
                    is_explicitly_public: repo_payload_is_public(cached_text),
                });
            }
        }
        Err(failure)
    }
}

#[cfg(test)]
mod tests {
    use crate::github::developer_starred::test_support::*;
    use std::collections::HashMap;

    fn repo_body() -> String {
        serde_json::json!({
            "name": "tool",
            "description": "A tool",
            "stargazers_count": 12u64,
            "forks_count": 3u64,
            "default_branch": "main",
            "topics": []
        })
        .to_string()
    }

    #[tokio::test]
    async fn repo_fetch_without_probe_returns_blank_icon_and_single_request() {
        let mut routes = HashMap::new();
        routes.insert(
            "/repos/acme/tool".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"r1\"".to_string()),
                body: repo_body(),
                honor_inm: Some("\"r1\"".to_string()),
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let started = std::time::Instant::now();
        let out = svc
            .fetch_online_repo_with_etag_outcome_at(
                "acme",
                "tool",
                None,
                None,
                None,
                None,
                false,
                Some(&srv.base),
                None,
            )
            .await
            .unwrap();
        let item = out.item;
        assert_eq!(item.core.id, "acme/tool");
        assert_eq!(item.core.stars, 12);
        assert!(
            item.core.icon.is_empty(),
            "no inline probe: {}",
            item.core.icon
        );
        let Some(super::RepoCacheWrite::Validated {
            url,
            etag: tag,
            payload: text,
        }) = out.cache_write
        else {
            panic!("fresh etag to persist")
        };
        assert_eq!(url, "https://api.github.com/repos/acme/tool");
        assert_eq!(tag, "\"r1\"");

        // 304 复用缓存载荷，同样不探图。
        let again = svc
            .fetch_online_repo_with_etag_outcome_at(
                "acme",
                "tool",
                None,
                None,
                Some(tag),
                Some(text),
                false,
                Some(&srv.base),
                None,
            )
            .await
            .unwrap();
        assert!(again.cache_write.is_none());
        assert!(again.item.core.icon.is_empty());
        assert_eq!(
            srv.seen_inm
                .lock()
                .unwrap()
                .get("/repos/acme/tool")
                .cloned()
                .flatten(),
            Some("\"r1\"".to_string())
        );
        assert_eq!(srv.request_counts.lock().unwrap().len(), 1);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[tokio::test]
    async fn repo_fetch_keeps_pre_confirmed_icon_without_probe() {
        let mut routes = HashMap::new();
        routes.insert(
            "/repos/acme/tool".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: repo_body(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let out = test_service()
            .fetch_online_repo_with_etag_outcome_at(
                "acme",
                "tool",
                None,
                Some("https://cdn.simpleicons.org/tool".to_string()),
                None,
                None,
                false,
                Some(&srv.base),
                None,
            )
            .await
            .unwrap();
        assert_eq!(out.item.core.icon, "https://cdn.simpleicons.org/tool");
    }

    #[tokio::test]
    async fn keyword_search_uses_etag_and_recovers_on_304() {
        let url = super::online_search_endpoint("tool", Some(1), Some(20)).unwrap();
        let path = url
            .strip_prefix("https://api.github.com")
            .unwrap()
            .to_string();
        let body = serde_json::json!({
            "items": [{
                "name": "tool",
                "full_name": "Acme/tool",
                "owner": {"login": "Acme"},
                "description": "A tool",
                "stargazers_count": 5u64,
                "forks_count": 1u64
            }]
        })
        .to_string();
        let mut routes = HashMap::new();
        routes.insert(
            path.clone(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"q1\"".to_string()),
                body,
                honor_inm: Some("\"q1\"".to_string()),
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = test_service();
        let first = svc
            .search_github_online(
                "tool",
                None,
                Some(1),
                Some(20),
                None,
                None,
                Some(&srv.base),
                false,
            )
            .await
            .unwrap();
        assert_eq!(first.summaries.len(), 1);
        assert_eq!(first.summaries[0].core.id, "acme/tool");
        assert!(first.summaries[0].core.icon.is_empty());
        let (saved_url, etag, text) = first.etag_write.expect("etag");
        assert_eq!(saved_url, url);

        let second = svc
            .search_github_online(
                "tool",
                None,
                Some(1),
                Some(20),
                Some(&etag),
                Some(&text),
                Some(&srv.base),
                false,
            )
            .await
            .unwrap();
        assert_eq!(
            srv.seen_inm.lock().unwrap().get(&path).cloned().flatten(),
            Some("\"q1\"".to_string())
        );
        assert_eq!(second.touched_url.as_deref(), Some(url.as_str()));
        assert!(second.etag_write.is_none());
        assert!(second.stale.is_none());
        assert_eq!(second.summaries[0].core.stars, 5);

        let forced = svc
            .search_github_online(
                "tool",
                None,
                Some(1),
                Some(20),
                Some(&etag),
                Some(&text),
                Some(&srv.base),
                true,
            )
            .await
            .unwrap();
        assert!(forced.etag_write.is_some());
        assert!(forced.touched_url.is_none());
    }

    #[tokio::test]
    async fn keyword_search_falls_back_to_cached_payload_or_errors() {
        let srv =
            crate::test_support::serve(|_| crate::test_support::Reply::status("502 Bad Gateway"))
                .await;
        let cached = serde_json::json!({"items": []}).to_string();
        let out = test_service()
            .search_github_online(
                "tool",
                None,
                None,
                None,
                Some("\"q\""),
                Some(&cached),
                Some(&srv.base),
                false,
            )
            .await
            .unwrap();
        assert!(out.stale.is_some());
        let err = test_service()
            .search_github_online("tool", None, None, None, None, None, Some(&srv.base), false)
            .await
            .err()
            .unwrap();
        assert!(err.message.contains("502"));
        let missing = spawn_mock(HashMap::new()).await;
        let err = test_service()
            .search_github_online(
                "tool",
                None,
                None,
                None,
                None,
                Some(&cached),
                Some(&missing.base),
                false,
            )
            .await
            .err()
            .unwrap();
        assert!(err.message.contains("404"), "{}", err);
    }

    /// 403 既可能是配额也可能是拒绝访问，连接失败与响应失败也要分开。
    #[tokio::test]
    async fn anonymous_failures_carry_the_reason_seen_on_the_wire() {
        use crate::test_support::{serve, Reply};
        use yezi_model::FetchErrorKind::*;
        fn refused(body: &str) -> Reply {
            Reply::status("403 Forbidden").body(body)
        }
        let replies: [(fn() -> Reply, _); 4] = [
            (|| refused(r#"{"message":"Access blocked"}"#), Unavailable),
            (
                || refused(r#"{"message":"API rate limit exceeded"}"#),
                RateLimited,
            ),
            (
                || Reply::status("403 Forbidden").header("X-RateLimit-Remaining", "0"),
                RateLimited,
            ),
            (|| Reply::status("429 Too Many Requests"), RateLimited),
        ];
        let service = test_service();
        for (at, (reply, kind)) in replies.into_iter().enumerate() {
            let srv = serve(move |_| reply()).await;
            let base = Some(srv.base.as_str());
            let search =
                service.search_github_online("tool", None, None, None, None, None, base, false);
            assert_eq!(search.await.unwrap_err().kind, kind, "search {at}");
            let repo = service
                .fetch_online_repo_with_etag_outcome("o", "r", None, None, None, None, false, base);
            assert_eq!(repo.await.err(), Some(kind), "repository {at}");
        }
        let closed = Some("http://127.0.0.1:1");
        let search =
            service.search_github_online("tool", None, None, None, None, None, closed, false);
        assert_eq!(search.await.unwrap_err().kind, Network);
        let signed_in = service.search_github_online(
            "tool",
            Some("synthetic"),
            None,
            None,
            None,
            None,
            closed,
            false,
        );
        assert_eq!(signed_in.await.unwrap_err().kind, Network);
    }

    #[tokio::test]
    async fn keyword_search_stale_fallback_without_token_strips_private_repos() {
        let srv =
            crate::test_support::serve(|_| crate::test_support::Reply::status("502 Bad Gateway"))
                .await;
        let cached = serde_json::json!({
            "items": [
                {
                    "name": "secret-bool",
                    "full_name": "org/secret-bool",
                    "owner": { "login": "org" },
                    "description": "private by bool",
                    "stargazers_count": 5,
                    "forks_count": 1,
                    "private": true
                },
                {
                    "name": "secret-vis",
                    "full_name": "org/secret-vis",
                    "owner": { "login": "org" },
                    "description": "private by visibility",
                    "stargazers_count": 3,
                    "forks_count": 0,
                    "visibility": "private"
                },
                {
                    "name": "open-tool",
                    "full_name": "pub/open-tool",
                    "owner": { "login": "pub" },
                    "description": "public repo",
                    "stargazers_count": 99,
                    "forks_count": 4,
                    "private": false
                }
            ]
        })
        .to_string();
        let out = test_service()
            .search_github_online(
                "tool",
                None,
                None,
                None,
                Some("\"q\""),
                Some(&cached),
                Some(&srv.base),
                false,
            )
            .await
            .unwrap();
        assert!(out.stale.is_some());
        assert!(out.private_ids.is_empty());
        assert_eq!(out.summaries.len(), 1);
        assert_eq!(out.summaries[0].core.id, "pub/open-tool");
    }

    #[test]
    fn search_endpoint_skips_empty_and_direct_page_two() {
        assert!(super::online_search_endpoint("  ", None, None).is_none());
        assert!(super::online_search_endpoint("a/b", Some(2), None).is_none());
        let ep = super::online_search_endpoint("a/b", Some(1), Some(10)).unwrap();
        assert!(ep.contains("q=a%2Fb+in:name,description"), "{}", ep);
        assert!(ep.ends_with("per_page=10&page=1"), "{}", ep);
    }
}
