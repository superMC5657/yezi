use super::{CatalogService, GITHUB_API_BASE};
use reqwest::header::AUTHORIZATION;

/// Star 列表单页上限（GitHub `per_page` 最大值）。
pub const STARRED_PAGE_MAX: u32 = 100;

/// 单页 Star 列表中的一项：仓库坐标 + 原始仓库 JSON。
/// `/users/{u}/starred` 每项与 `/repos/{o}/{r}` 同形，组卡时直接解析该 JSON，无需逐仓请求。
#[derive(Debug)]
pub struct StarredRepoPayload {
    pub coord: crate::icons::RepoCoord,
    pub payload: String,
    /// 仓库 JSON 标记为私有（`private == true` 或 `visibility == "private"`）。
    pub is_private: bool,
}

/// GitHub 单页 Star 列表（按 Star 时间倒序）。
#[derive(Debug)]
pub struct StarredPage {
    pub repos: Vec<StarredRepoPayload>,
    pub has_more: bool,
}

/// Star 列表请求地址：用户名为空且已登录时查自己（`/user/starred`，含私有 Star），否则查指定用户。
pub fn starred_page_url(
    username: Option<&str>,
    has_token: bool,
    page: u32,
    per_page: u32,
) -> Result<String, String> {
    let user = username.map(str::trim).filter(|u| !u.is_empty());
    let page = page.max(1);
    let per_page = per_page.clamp(1, STARRED_PAGE_MAX);
    match user {
        Some(u) => Ok(format!(
            "{}/users/{}/starred?per_page={}&page={}",
            GITHUB_API_BASE,
            urlencoding::encode(u),
            per_page,
            page
        )),
        None if has_token => Ok(format!(
            "{}/user/starred?per_page={}&page={}",
            GITHUB_API_BASE, per_page, page
        )),
        None => Err("请提供 GitHub 用户名或先在「设置」中登录 GitHub 账号".to_string()),
    }
}

/// GitHub 分页 `Link` 头是否含下一页（`rel="next"`）；缺头即最后一页。
pub fn link_has_next(link: Option<&str>) -> bool {
    link.map(|l| {
        l.split(',')
            .any(|part| part.split(';').skip(1).any(|p| p.trim() == "rel=\"next\""))
    })
    .unwrap_or(false)
}

/// 原始 Star 列表条目（兼容裸仓库对象与 `star+json` `{ starred_at, repo }` 包装）→ 逐项坐标与仓库 JSON。
fn parse_starred_value_items(items: Vec<serde_json::Value>) -> Vec<StarredRepoPayload> {
    items
        .into_iter()
        .filter_map(|item| {
            let repo_val = item.get("repo").filter(|v| v.is_object()).unwrap_or(&item);
            let full_name = repo_val.get("full_name")?.as_str()?.trim().to_string();
            let (owner, repo) = full_name.split_once('/')?;
            if owner.is_empty() || repo.is_empty() || repo.contains('/') {
                return None;
            }
            let id = crate::forge::canonical_app_id(&full_name)?;
            let is_private = repo_val.get("private").and_then(|v| v.as_bool()) == Some(true)
                || repo_val
                    .get("visibility")
                    .and_then(|v| v.as_str())
                    .is_some_and(|v| v.eq_ignore_ascii_case("private"));
            Some(StarredRepoPayload {
                is_private,
                coord: crate::icons::RepoCoord {
                    id,
                    owner: owner.to_string(),
                    repo: repo.to_string(),
                },
                payload: repo_val.to_string(),
            })
        })
        .collect()
}

/// 原始 Star 列表 JSON → 逐项坐标与仓库 JSON（无 `full_name` 或非 `owner/repo` 形态的项跳过）。
pub fn parse_starred_payloads(body: &str) -> Result<Vec<StarredRepoPayload>, String> {
    let items: Vec<serde_json::Value> = serde_json::from_str(body)
        .map_err(|e| format!("解析 GitHub Starred 列表数据失败: {}", e))?;
    Ok(parse_starred_value_items(items))
}

/// 本人 Star 离线切片兜底：当用户查自己（`username == None`）且断网无 `per_page=20` 缓存时，
/// 尝试从 `affinity` 已同步的 `/user/starred?per_page=100&page=K` 缓存载荷按页窗口切片组卡。
pub fn slice_self_starred_from_affinity_cache(
    db: &crate::db::Database,
    page: u32,
    per_page: u32,
) -> Option<StarredPage> {
    let page = page.max(1);
    let per_page = per_page.clamp(1, STARRED_PAGE_MAX);
    let start = (page as usize - 1) * per_page as usize;
    let end = start + per_page as usize;
    let aff_size = STARRED_PAGE_MAX as usize;
    let first_aff_page = (start / aff_size) as u32 + 1;
    let last_aff_page = ((end - 1) / aff_size) as u32 + 1;

    let read_aff_raw = |aff_page: u32| -> Option<Vec<serde_json::Value>> {
        let ep = crate::recommend::affinity_starred_page_endpoint(aff_page);
        let payload = db.get_cached_payload(&ep).ok().flatten()?;
        serde_json::from_str::<Vec<serde_json::Value>>(&payload).ok()
    };

    let first_items = read_aff_raw(first_aff_page)?;
    let offset_in_first = start % aff_size;
    let mut selected_items: Vec<serde_json::Value> = Vec::new();
    let mut has_more = false;

    if first_aff_page == last_aff_page {
        if offset_in_first < first_items.len() {
            let take_end = (offset_in_first + per_page as usize).min(first_items.len());
            selected_items.extend_from_slice(&first_items[offset_in_first..take_end]);
        }
        if offset_in_first + (per_page as usize) < first_items.len() {
            has_more = true;
        } else if first_items.len() >= aff_size {
            has_more = read_aff_raw(first_aff_page + 1).is_some_and(|next| !next.is_empty());
        }
    } else {
        if offset_in_first < first_items.len() {
            selected_items.extend_from_slice(&first_items[offset_in_first..]);
        }
        if first_items.len() >= aff_size {
            let second_items = read_aff_raw(last_aff_page)?;
            let need_from_second = per_page as usize - selected_items.len();
            let take_second = need_from_second.min(second_items.len());
            selected_items.extend_from_slice(&second_items[..take_second]);
            if need_from_second < second_items.len() {
                has_more = true;
            } else if second_items.len() >= aff_size {
                has_more = read_aff_raw(last_aff_page + 1).is_some_and(|next| !next.is_empty());
            }
        }
    }

    let repos = parse_starred_value_items(selected_items);
    Some(StarredPage { repos, has_more })
}

/// 当前凭据下的 Star 列表地址（与 `fetch_starred_page` 判定「是否已登录」的口径一致）。
/// 调用方据此预读 `api_etag_cache`。
pub fn starred_url_for_token(
    username: Option<&str>,
    token: Option<&str>,
    page: u32,
    per_page: u32,
) -> Result<String, String> {
    let has_token = super::http::bearer_headers(token).contains_key(AUTHORIZATION);
    starred_page_url(username, has_token, page, per_page)
}

/// 单页 Star 拉取结果：页内容 + 待落库 ETag `(url, etag, payload)` + 304 命中待 touch 的 URL +
/// 是否回退旧载荷（`Some(true)`）。
#[derive(Debug)]
pub struct StarredFetchOutcome {
    pub generation: super::ListGeneration,
    pub page: StarredPage,
    pub etag_write: Option<(String, String, String)>,
    pub touched_url: Option<String>,
    pub is_stale: Option<bool>,
}

/// 可用的缓存载荷：须能解析为 JSON 数组，否则视同无缓存（不发 `If-None-Match`）。
fn usable_payload(payload: Option<&str>) -> Option<&str> {
    payload.filter(|p| serde_json::from_str::<Vec<serde_json::Value>>(p).is_ok())
}

/// 由缓存载荷恢复一页：`304` 可能省略 `Link`，满页即视为还有下一页。
fn page_from_cached(body: &str, has_next: bool, per_page: u32) -> Result<StarredPage, String> {
    let raw_len = serde_json::from_str::<Vec<serde_json::Value>>(body)
        .map(|v| v.len())
        .unwrap_or(0);
    let full_page = raw_len >= per_page.clamp(1, STARRED_PAGE_MAX) as usize;
    Ok(StarredPage {
        repos: parse_starred_payloads(body)?,
        has_more: has_next || full_page,
    })
}

fn starred_error_message(
    status: Option<u16>,
    username: Option<&str>,
    reason: Option<&str>,
) -> String {
    match status {
        Some(401) => "GitHub 认证失败 (401)：登录凭据无效或已过期，请在「设置」中重新登录 GitHub 账号。".to_string(),
        Some(403) | Some(429) => "GitHub API 限额已耗尽 (403): 触发了未登录 API 每小时 60 次的速率限制。请在「设置」中填入个人 GitHub Token (PAT) 即可免费提升至 5000 次/小时配额。".to_string(),
        Some(404) => format!(
            "未在 GitHub 上找到用户「{}」，请检查用户名拼写是否正确。",
            username.map(str::trim).filter(|u| !u.is_empty()).unwrap_or("当前用户")
        ),
        Some(code) => format!("GitHub API 响应异常 (HTTP {})", code),
        None => format!(
            "连接 GitHub API 失败: {}. 如遇国内网络阻断，请检查网络设置或配置下载加速代理。",
            reason.unwrap_or("network")
        ),
    }
}

impl CatalogService {
    /// 拉取一页 Star 列表（登录用 GraphQL 游标、匿名用 REST Link），错误附带可恢复标记。
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_starred_page_diag(
        &self,
        username: Option<&str>,
        token: Option<&str>,
        page: u32,
        per_page: u32,
        cached_etag: Option<&str>,
        cached_payload: Option<&str>,
        api_base: Option<&str>,
    ) -> Result<StarredFetchOutcome, (String, bool)> {
        use super::http::EtagGetOutcome;
        let client = super::http::build_api_client().map_err(|e| (e, false))?;
        let headers = super::http::bearer_headers(token);
        let target_url =
            starred_url_for_token(username, token, page, per_page).map_err(|e| (e, false))?;
        let cached = usable_payload(cached_payload);
        if let Some(token) = token.filter(|s| !s.trim().is_empty()) {
            use super::graphql::GqlError;
            let result = self
                .list_page(
                    super::list_page::List::starred(username),
                    token,
                    page.max(1),
                    per_page.clamp(1, STARRED_PAGE_MAX),
                    api_base,
                )
                .await;
            let (page, is_stale, generation) = match result {
                Ok(list) => (
                    StarredPage {
                        repos: parse_starred_value_items(list.rows),
                        has_more: list.has_more,
                    },
                    list.stale.then_some(true),
                    list.generation,
                ),
                Err(err) => {
                    let recoverable = !matches!(
                        err,
                        GqlError::Unauthorized
                            | GqlError::HttpStatus(404)
                            | GqlError::InsufficientScopes
                            | GqlError::Forbidden(_)
                    );
                    let Some(body) = cached.filter(|_| recoverable) else {
                        return Err((err.into_message(), recoverable));
                    };
                    (
                        page_from_cached(body, false, per_page).map_err(|e| (e, false))?,
                        Some(true),
                        Default::default(),
                    )
                }
            };
            return Ok(StarredFetchOutcome {
                generation,
                page,
                etag_write: None,
                touched_url: None,
                is_stale,
            });
        }
        let mut send_etag = cached.and(cached_etag);
        loop {
            let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, &headers);
            let (outcome, diag, has_next) = super::http::get_with_etag_with_link_diag(
                &client,
                &target_url,
                api_base,
                &headers,
                send_etag,
            )
            .await;
            match outcome {
                EtagGetOutcome::Fresh { text, etag } => {
                    let page = StarredPage {
                        repos: parse_starred_payloads(&text).map_err(|e| (e, false))?,
                        has_more: has_next,
                    };
                    return Ok(StarredFetchOutcome {
                        generation: Default::default(),
                        page,
                        etag_write: etag.map(|e| (target_url, e, text)),
                        touched_url: None,
                        is_stale: None,
                    });
                }
                EtagGetOutcome::NotModified => match cached {
                    Some(body) => {
                        return Ok(StarredFetchOutcome {
                            generation: Default::default(),
                            page: page_from_cached(body, has_next, per_page)
                                .map_err(|e| (e, false))?,
                            etag_write: None,
                            touched_url: Some(target_url),
                            is_stale: None,
                        });
                    }
                    None if send_etag.is_some() => {
                        send_etag = None;
                        continue;
                    }
                    None => {
                        return Err((starred_error_message(Some(304), username, None), false));
                    }
                },
                EtagGetOutcome::Unauthorized => {
                    auth_attempt.check_401(401, "op=list_github_starred");
                    return Err((starred_error_message(Some(401), username, None), false));
                }
                EtagGetOutcome::Failed => {
                    let recoverable = match diag.status {
                        None => true,
                        Some(code) => code == 403 || code == 429 || code >= 500,
                    };
                    if recoverable {
                        if let Some(body) = cached {
                            return Ok(StarredFetchOutcome {
                                generation: Default::default(),
                                page: page_from_cached(body, false, per_page)
                                    .map_err(|e| (e, false))?,
                                etag_write: None,
                                touched_url: None,
                                is_stale: Some(true),
                            });
                        }
                    }
                    return Err((
                        starred_error_message(diag.status, username, diag.err_reason.as_deref()),
                        recoverable,
                    ));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_starred_page(
        &self,
        username: Option<&str>,
        token: Option<&str>,
        page: u32,
        per_page: u32,
        cached_etag: Option<&str>,
        cached_payload: Option<&str>,
        api_base: Option<&str>,
    ) -> Result<StarredFetchOutcome, String> {
        self.fetch_starred_page_diag(
            username,
            token,
            page,
            per_page,
            cached_etag,
            cached_payload,
            api_base,
        )
        .await
        .map_err(|(msg, _)| msg)
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::CatalogService;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    pub(crate) fn test_service() -> CatalogService {
        CatalogService::with_items(Vec::new())
    }

    pub(crate) struct MockResp {
        pub(crate) status: u16,
        pub(crate) reason: &'static str,
        pub(crate) etag: Option<String>,
        pub(crate) body: String,
        /// 若设置，当请求中的 If-None-Match 等于该值时响应 304。
        pub(crate) honor_inm: Option<String>,
    }

    pub(crate) struct MockRoute {
        pub(crate) resp: MockResp,
        pub(crate) link: Option<String>,
    }

    pub(crate) struct MockServer {
        pub(crate) base: String,
        pub(crate) seen_inm: Arc<Mutex<HashMap<String, Option<String>>>>,
        pub(crate) request_counts: Arc<Mutex<HashMap<String, usize>>>,
        /// 每个路径最近一次请求的 `Accept` 头。
        pub(crate) seen_accept: Arc<Mutex<HashMap<String, Option<String>>>>,
    }

    pub(crate) async fn spawn_mock(routes: HashMap<String, MockResp>) -> MockServer {
        let wrapped = routes
            .into_iter()
            .map(|(k, resp)| (k, MockRoute { resp, link: None }))
            .collect();
        spawn_mock_routes(wrapped).await
    }

    pub(crate) async fn spawn_mock_routes(routes: HashMap<String, MockRoute>) -> MockServer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let routes = Arc::new(routes);
        let seen_inm: Arc<Mutex<HashMap<String, Option<String>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let request_counts: Arc<Mutex<HashMap<String, usize>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let seen_accept: Arc<Mutex<HashMap<String, Option<String>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let seen_c = seen_inm.clone();
        let counts_c = request_counts.clone();
        let accept_c = seen_accept.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let routes = routes.clone();
                let seen = seen_c.clone();
                let counts = counts_c.clone();
                let accepts = accept_c.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
                    let mut reader = tokio::io::BufReader::new(&mut sock);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).await.is_err() {
                        return;
                    }
                    let path = req_line
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/")
                        .to_string();
                    let mut inm: Option<String> = None;
                    let mut accept: Option<String> = None;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.is_err() {
                            return;
                        }
                        if line == "\r\n" || line == "\n" || line.trim().is_empty() {
                            break;
                        }
                        if let Some(v) = line.strip_prefix("if-none-match:") {
                            inm = Some(v.trim().to_string());
                        } else if let Some(v) = line.strip_prefix("If-None-Match:") {
                            inm = Some(v.trim().to_string());
                        } else if let Some((name, v)) = line.split_once(':') {
                            if name.trim().eq_ignore_ascii_case("accept") {
                                accept = Some(v.trim().to_string());
                            }
                        }
                    }
                    seen.lock().unwrap().insert(path.clone(), inm.clone());
                    accepts.lock().unwrap().insert(path.clone(), accept);
                    *counts.lock().unwrap().entry(path.clone()).or_insert(0) += 1;
                    let (status, reason, etag, link, body) = match routes.get(&path) {
                        Some(route) => {
                            let r = &route.resp;
                            if let Some(ref want) = r.honor_inm {
                                if inm.as_deref() == Some(want.as_str()) {
                                    (304u16, "Not Modified", None, None, String::new())
                                } else {
                                    (
                                        r.status,
                                        r.reason,
                                        r.etag.clone(),
                                        route.link.clone(),
                                        r.body.clone(),
                                    )
                                }
                            } else {
                                (
                                    r.status,
                                    r.reason,
                                    r.etag.clone(),
                                    route.link.clone(),
                                    r.body.clone(),
                                )
                            }
                        }
                        None => (404u16, "Not Found", None, None, "{}".to_string()),
                    };
                    let mut resp = format!("HTTP/1.1 {} {}\r\n", status, reason);
                    resp.push_str("connection: close\r\n");
                    if let Some(e) = etag {
                        resp.push_str(&format!("etag: {}\r\n", e));
                    }
                    if let Some(l) = link {
                        resp.push_str(&format!("link: {}\r\n", l));
                    }
                    if status != 304 {
                        resp.push_str("content-type: application/json\r\n");
                        resp.push_str(&format!("content-length: {}\r\n", body.len()));
                    }
                    resp.push_str("\r\n");
                    resp.push_str(&body);
                    let _ = reader.into_inner().write_all(resp.as_bytes()).await;
                });
            }
        });
        MockServer {
            base: format!("http://127.0.0.1:{}", port),
            seen_inm,
            request_counts,
            seen_accept,
        }
    }

    pub(crate) fn user_json(login: &str) -> String {
        serde_json::json!({
            "login": login,
            "name": login,
            "avatar_url": format!("https://avatars.githubusercontent.com/{}", login),
            "html_url": format!("https://github.com/{}", login),
            "bio": "bio",
            "public_repos": 2u64,
            "followers": 3u64,
            "following": 4u64
        })
        .to_string()
    }

    pub(crate) fn repos_json() -> String {
        serde_json::json!([
            {"name": "r1", "full_name": "someone/r1", "html_url": "https://github.com/someone/r1",
             "description": "d1", "stargazers_count": 5u64, "forks_count": 1u64, "language": "Rust"}
        ])
        .to_string()
    }
}
