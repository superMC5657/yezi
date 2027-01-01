use super::http::fetch_trends_text;
use super::models::{
    BoardRows, TrendBoardId, TrendBoardIndexEnvelope, TrendBoardResponse, TrendErrorKind,
    TrendFetchError, TrendRankIndexItem, TrendRepoItem,
};
use super::parse::{
    canonical_github_trend_coord, parse_doforce_json, parse_github_search_json,
    parse_trending_html, sort_healthy, sort_rising,
};
use crate::github::metrics::{Sample, Scene};
use crate::{CatalogHost, RequestCredential};
use std::collections::{HashMap, HashSet};

const TREND_DB_TTL_SECS: i64 = 12 * 60 * 60;
const TREND_DB_DAILY_TTL_SECS: i64 = 60 * 60;
const DOFORCE_CACHE_TTL_SECS: i64 = 12 * 60 * 60;
const TREND_L2_JITTER_MAX_SECS: u64 = 30;
pub(crate) const TREND_DB_PAYLOAD_MAX_BYTES: usize = 32 * 1024;
const DOFORCE_MEM_MAX_ENTRIES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrendCacheTarget {
    Board(TrendBoardId),
    Doforce,
}

impl TrendCacheTarget {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Board(b) => b.as_str(),
            Self::Doforce => "doforce",
        }
    }

    pub(crate) fn ttl_secs(self) -> i64 {
        match self {
            Self::Board(TrendBoardId::Daily) => TREND_DB_DAILY_TTL_SECS,
            _ => TREND_DB_TTL_SECS,
        }
    }
}

pub(crate) type DoforceCache =
    std::sync::Mutex<HashMap<(String, String), (i64, Vec<TrendRepoItem>)>>;

/// 榜单语言筛选。空值与 `all` 表示不筛选，其余仅接受语言名用到的字符，
/// 避免把任意文本拼进 GitHub 搜索条件。
pub(crate) fn board_language(raw: Option<&str>) -> crate::AppResult<Option<&str>> {
    let name = raw.unwrap_or("").trim();
    if name.is_empty() || name.eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '+' | '#' | '-' | '.');
    if name.len() > 40 || !name.chars().all(allowed) {
        return Err("trends: invalid language".into());
    }
    Ok(Some(name))
}

pub(crate) fn normalize_filter_part(raw: Option<&str>) -> String {
    raw.unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .replace("%", "%25")
        .replace("|", "%7C")
}

pub(crate) fn build_trends_cache_key(
    board: TrendBoardId,
    language: Option<&str>,
    category: Option<&str>,
) -> String {
    format!(
        "{}{}|{}|{}",
        if board == TrendBoardId::New {
            "public:"
        } else {
            ""
        },
        board.as_str(),
        normalize_filter_part(language),
        normalize_filter_part(category)
    )
}

pub(crate) fn build_doforce_cache_key(language: Option<&str>, category: Option<&str>) -> String {
    format!(
        "doforce|{}|{}",
        normalize_filter_part(language),
        normalize_filter_part(category)
    )
}

pub(crate) fn trend_l2_jitter_secs(key: &str) -> u64 {
    let mut h: u32 = 2166136261;
    for b in key.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16777619);
    }
    (h as u64) % TREND_L2_JITTER_MAX_SECS
}

pub(crate) fn trend_db_ttl_secs(target: TrendCacheTarget) -> i64 {
    target.ttl_secs()
}

pub(crate) fn trend_l2_effective_ttl_secs(ttl_secs: i64, key: &str) -> i64 {
    let jitter = trend_l2_jitter_secs(key) as i64;
    let cap = ttl_secs / 4;
    ttl_secs - jitter.min(cap)
}

fn trend_repo_coord(item: &TrendRepoItem) -> Option<(String, String, String)> {
    let owner = item.owner.trim();
    let repo = item.repo.trim();
    if !owner.is_empty() && !repo.is_empty() {
        let candidate = format!("{}/{}", owner, repo);
        if let Some((id, _, _)) = canonical_github_trend_coord(&candidate) {
            return Some((id, owner.to_string(), repo.to_string()));
        }
    }
    canonical_github_trend_coord(&item.id)
}

pub(crate) fn build_trend_rank_index(repos: &[TrendRepoItem]) -> Vec<TrendRankIndexItem> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for r in repos {
        let Some((id, _, _)) = trend_repo_coord(r) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        out.push(TrendRankIndexItem {
            id,
            stars: r.stars,
            stars_gained: r.stars_gained,
            forks: r.forks,
            language: r.language.clone(),
        });
    }
    out
}

pub(crate) fn decode_trend_l2_payload(payload_json: &str) -> Option<Vec<TrendRepoItem>> {
    let env: TrendBoardIndexEnvelope = serde_json::from_str(payload_json).ok()?;
    if env.v != 2 {
        return None;
    }
    let mut repos = Vec::new();
    let mut seen = HashSet::new();
    for item in env.items {
        let Some((id, owner, repo)) = canonical_github_trend_coord(&item.id) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        repos.push(TrendRepoItem {
            id: id.clone(),
            name: id.clone(),
            owner,
            repo,
            stars: item.stars,
            stars_gained: item.stars_gained,
            forks: item.forks,
            description: None,
            url: Some(format!("https://github.com/{}", id)),
            language: item.language,
        });
    }
    if repos.is_empty() {
        None
    } else {
        Some(repos)
    }
}

pub(crate) fn encode_trend_l2_payload(repos: &[TrendRepoItem]) -> Option<String> {
    let items = build_trend_rank_index(repos);
    if items.is_empty() {
        return None;
    }
    let env = TrendBoardIndexEnvelope { v: 2, items };
    let payload = serde_json::to_string(&env).ok()?;
    if payload.len() > TREND_DB_PAYLOAD_MAX_BYTES {
        return None;
    }
    Some(payload)
}

pub(crate) fn check_l2_freshness(
    cached_at_secs: i64,
    now_secs: i64,
    ttl_secs: i64,
    key: &str,
    allow_stale: bool,
) -> bool {
    if cached_at_secs <= 0 {
        return false;
    }
    if allow_stale {
        return true;
    }
    let elapsed = now_secs - cached_at_secs;
    if elapsed < 0 {
        return false;
    }
    elapsed < trend_l2_effective_ttl_secs(ttl_secs, key)
}

fn read_db_trend_cache(
    state: &dyn CatalogHost,
    key: &str,
    target: TrendCacheTarget,
    allow_stale: bool,
) -> Option<BoardRows> {
    let row = {
        let db = state.db().ok()?;
        db.get_trend_board_cache(key).ok().flatten()?
    };
    let (payload_json, cached_at) = row;
    let ttl = trend_db_ttl_secs(target);
    if !check_l2_freshness(cached_at, crate::now_secs(), ttl, key, allow_stale) {
        return None;
    }
    Some(BoardRows {
        repos: decode_trend_l2_payload(&payload_json)?,
        cached_at: Some(cached_at),
        ..Default::default()
    })
}

fn save_db_trend_cache(
    state: &dyn CatalogHost,
    key: &str,
    target: TrendCacheTarget,
    repos: &[TrendRepoItem],
    auth: Option<&RequestCredential>,
) {
    let Some(payload) = encode_trend_l2_payload(repos) else {
        if !repos.is_empty() {
            let mut ev = crate::z_log::WideEvent::new("trends", "persist skipped");
            ev.field("reason", "payload-too-large-or-empty")
                .dev("key", key);
            ev.warn();
        }
        return;
    };
    if let Ok(db) = state.db() {
        if auth.is_some_and(|auth| auth.check(state, &db).is_err()) {
            return;
        }
        if let Err(e) = db.save_trend_board_cache(key, target.as_str(), &payload) {
            let mut ev = crate::z_log::WideEvent::new("trends", "persist save failed");
            ev.field("reason", crate::log_support::short_reason(&e.to_string()))
                .dev("key", key);
            ev.warn();
        }
    }
}

pub(crate) fn build_trending_url(board: TrendBoardId, language: Option<&str>) -> String {
    let since = board.as_str();
    let lang = language.unwrap_or("").trim();
    if !lang.is_empty() && !lang.eq_ignore_ascii_case("all") {
        format!(
            "https://github.com/trending/{}?since={}",
            urlencoding::encode(lang),
            since
        )
    } else {
        format!("https://github.com/trending?since={}", since)
    }
}

fn new_repos_query(language: Option<&str>) -> String {
    let since_days = crate::date_utils::today_days().saturating_sub(182);
    let since = crate::date_utils::format_epoch_secs_ymd(since_days * 86_400);
    match language {
        Some(language) => format!("created:>{since} language:\"{language}\""),
        None => format!("created:>{since}"),
    }
}

async fn fetch_trending_repos(
    state: &dyn CatalogHost,
    board: TrendBoardId,
    language: Option<&str>,
) -> Result<(Vec<TrendRepoItem>, bool), TrendFetchError> {
    let url = build_trending_url(board, language);
    let html = fetch_trends_text(state, &url, None).await?;
    Ok((parse_trending_html(&html), false))
}

async fn fetch_github_new_repos(
    state: &dyn CatalogHost,
    auth: &RequestCredential,
    language: Option<&str>,
) -> Result<(Vec<TrendRepoItem>, bool), TrendFetchError> {
    let query = new_repos_query(language);
    if let Some(token) = auth.token() {
        return new_repos_graphql(state.catalog(), token, &query, None).await;
    }
    let url = format!(
        "https://api.github.com/search/repositories?q={}&sort=stars&order=desc&per_page=20",
        urlencoding::encode(&query)
    );
    let text = fetch_trends_text(state, &url, None).await?;
    parse_github_search_json(&text)
        .map(|repos| (repos, false))
        .map_err(|msg| TrendFetchError::new(TrendErrorKind::Unavailable, msg))
}

async fn new_repos_graphql(
    catalog: &crate::github::CatalogService,
    token: &str,
    query: &str,
    api_base: Option<&str>,
) -> Result<(Vec<TrendRepoItem>, bool), TrendFetchError> {
    use crate::github::{graphql::GqlError, list_page::List};
    let query = format!("{query} is:public");
    let result = catalog
        .list_page(List::Search(&query), token, 1, 20, api_base)
        .await
        .map_err(|err| {
            let kind = match err {
                GqlError::RateLimited => TrendErrorKind::RateLimited,
                _ => TrendErrorKind::Unavailable,
            };
            TrendFetchError::new(kind, err.into_message())
        })?;
    let public = result
        .rows
        .iter()
        .filter(|row| row["private"] == false && row["visibility"] == "public");
    Ok((super::parse::github_search_rows(public), result.stale))
}

async fn fetch_doforce_once(
    state: &dyn CatalogHost,
) -> Result<Vec<TrendRepoItem>, TrendFetchError> {
    let url = crate::config::get_project_config()
        .trends
        .doforce_url
        .clone();
    let text = fetch_trends_text(state, &url, None).await?;
    parse_doforce_json(&text).map_err(|msg| TrendFetchError::new(TrendErrorKind::Unavailable, msg))
}

async fn fetch_doforce_with_retry(
    state: &dyn CatalogHost,
) -> Result<Vec<TrendRepoItem>, TrendFetchError> {
    match fetch_doforce_once(state).await {
        Ok(repos) => Ok(repos),
        Err(err) if err.kind == TrendErrorKind::RateLimited => {
            let Some(wait_ms) = err.retry_after_ms else {
                return Err(err);
            };
            tokio::time::sleep(std::time::Duration::from_millis(wait_ms)).await;
            fetch_doforce_once(state).await.map_err(|mut retry_err| {
                retry_err.retried_429 = true;
                retry_err
            })
        }
        Err(err) => Err(err),
    }
}

fn write_doforce_mem_cache(state: &dyn CatalogHost, key: &(String, String), rows: &BoardRows) {
    let mut mem = state
        .catalog()
        .context
        .doforce_cache
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !mem.contains_key(key) && mem.len() >= DOFORCE_MEM_MAX_ENTRIES {
        if let Some(oldest) = mem
            .iter()
            .min_by_key(|(_, (time, _))| *time)
            .map(|(key, _)| key.clone())
        {
            mem.remove(&oldest);
        }
    }
    let at = rows.cached_at.unwrap_or_else(crate::now_secs);
    mem.insert(key.clone(), (at, rows.repos.clone()));
}

fn log_trend_fetch_failure(
    board_label: &str,
    err: &TrendFetchError,
    stale_fallback: bool,
    started: std::time::Instant,
) {
    let action = if stale_fallback {
        "board fetch stale"
    } else {
        "board fetch error"
    };
    let mut ev = crate::z_log::WideEvent::new("trends", action).with_started(started);
    ev.field("board", board_label)
        .field("kind", err.kind.as_str())
        .field_opt("status", err.status)
        .field_opt("via", err.via)
        .field_opt("host", err.host.as_deref())
        .field_opt("retry_after_ms", err.retry_after_ms);
    if err.retried_429 {
        ev.field("retried_429", true);
    }
    if let Some(path) = err.path.as_deref() {
        ev.dev("path", path);
    }
    ev.dev("reason", &err.message);
    ev.warn();
}

/// doforce 只有一份榜单，语言在取得后本地筛选，切换语言不再请求上游。
async fn fetch_doforce_shared(
    state: &dyn CatalogHost,
    category: Option<&str>,
    force_refresh: bool,
    started: std::time::Instant,
) -> Result<BoardRows, TrendFetchError> {
    struct DoforceFlight;
    let key = build_doforce_cache_key(None, category);
    let url = crate::config::get_project_config()
        .trends
        .doforce_url
        .clone();
    let memory_key = (url, key.clone());
    let table = state
        .signals()
        .request_flights()
        .get::<DoforceFlight, _, Result<BoardRows, TrendFetchError>>();
    table
        .run((memory_key.clone(), force_refresh), || async {
            if !force_refresh {
                let cached = {
                    let mut mem = state
                        .catalog()
                        .context
                        .doforce_cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let hit = mem
                        .get(&memory_key)
                        .filter(|(at, _)| {
                            (0..DOFORCE_CACHE_TTL_SECS).contains(&(crate::now_secs() - *at))
                        })
                        .map(|(at, rows)| BoardRows {
                            repos: rows.clone(),
                            cached_at: Some(*at),
                            ..Default::default()
                        });
                    if hit.is_none() {
                        mem.remove(&memory_key);
                    }
                    hit
                };
                if let Some(hit) = cached {
                    return Ok(hit);
                }
                if let Some(hit) =
                    read_db_trend_cache(state, &key, TrendCacheTarget::Doforce, false)
                {
                    write_doforce_mem_cache(state, &memory_key, &hit);
                    return Ok(hit);
                }
            }
            match fetch_doforce_with_retry(state).await {
                Ok(repos) => {
                    let rows = BoardRows {
                        repos,
                        cached_at: Some(crate::now_secs()),
                        ..Default::default()
                    };
                    if !rows.repos.is_empty() {
                        write_doforce_mem_cache(state, &memory_key, &rows);
                        save_db_trend_cache(
                            state,
                            &key,
                            TrendCacheTarget::Doforce,
                            &rows.repos,
                            None,
                        );
                    }
                    Ok(rows)
                }
                Err(err) => {
                    if let Some(rows) =
                        read_db_trend_cache(state, &key, TrendCacheTarget::Doforce, true)
                    {
                        log_trend_fetch_failure("doforce", &err, true, started);
                        Ok(BoardRows {
                            stale: true,
                            error: Some(err.kind),
                            ..rows
                        })
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await
        .as_ref()
        .clone()
}

struct DirectBoardContext<'a> {
    started: std::time::Instant,
    auth: &'a RequestCredential,
}

async fn fetch_direct_board_with_l2<F, Fut>(
    state: &dyn CatalogHost,
    board: TrendBoardId,
    language: Option<&str>,
    category: Option<&str>,
    force_refresh: bool,
    context: DirectBoardContext<'_>,
    load: F,
) -> TrendBoardResponse
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(Vec<TrendRepoItem>, bool), TrendFetchError>>,
{
    let DirectBoardContext { started, auth } = context;
    let target = TrendCacheTarget::Board(board);
    let key = build_trends_cache_key(board, language, category);
    let scene = if board == TrendBoardId::New {
        Scene::NewBoard
    } else {
        Scene::Trends
    };
    if !force_refresh {
        if let Some(hit) = read_db_trend_cache(state, &key, target, false) {
            scene.record(Sample::Local);
            return TrendBoardResponse::from_rows(hit);
        }
    }

    match scene.track(load()).await {
        // GraphQL 可返回同会话的旧页，展示时保留原榜单的检查时间。
        Ok((repos, true)) => {
            scene.record(Sample::Stale);
            TrendBoardResponse {
                cached_at: read_db_trend_cache(state, &key, target, true)
                    .and_then(|rows| rows.cached_at),
                ..TrendBoardResponse::ok(repos, true)
            }
        }
        Ok((repos, false)) if repos.is_empty() => TrendBoardResponse::empty(),
        Ok((repos, false)) => {
            save_db_trend_cache(state, &key, target, &repos, Some(auth));
            TrendBoardResponse::from_rows(BoardRows {
                repos,
                cached_at: Some(crate::now_secs()),
                ..Default::default()
            })
        }
        Err(err) => {
            if let Some(rows) = read_db_trend_cache(state, &key, target, true) {
                log_trend_fetch_failure(board.as_str(), &err, true, started);
                scene.record(Sample::Stale);
                return TrendBoardResponse::from_rows(BoardRows {
                    stale: true,
                    error: Some(err.kind),
                    ..rows
                });
            }
            log_trend_fetch_failure(board.as_str(), &err, false, started);
            TrendBoardResponse::error(err.kind)
        }
    }
}

async fn fetch_doforce_board(
    state: &dyn CatalogHost,
    board_id: TrendBoardId,
    language: Option<&str>,
    category: Option<&str>,
    force_refresh: bool,
    started: std::time::Instant,
    sort_fn: fn(&mut [TrendRepoItem]),
) -> TrendBoardResponse {
    let mut loaded = fetch_doforce_shared(state, category, force_refresh, started).await;
    // 早期缓存没有语言字段，按语言筛选前重取一次。
    let unlabelled =
        |rows: &BoardRows| !rows.stale && rows.repos.iter().all(|repo| repo.language.is_none());
    if language.is_some() && !force_refresh && loaded.as_ref().is_ok_and(unlabelled) {
        loaded = fetch_doforce_shared(state, category, true, started).await;
    }
    match loaded {
        Ok(mut rows) => {
            if let Some(language) = language {
                rows.repos.retain(|repo| {
                    repo.language
                        .as_deref()
                        .is_some_and(|lang| lang.eq_ignore_ascii_case(language))
                });
            }
            // 旧榜在当前语言下可能为空，失败原因与时间仍要保留。
            if rows.repos.is_empty() && !rows.stale {
                TrendBoardResponse::empty()
            } else {
                sort_fn(&mut rows.repos);
                TrendBoardResponse::from_rows(rows)
            }
        }
        Err(err) => {
            log_trend_fetch_failure(board_id.as_str(), &err, false, started);
            TrendBoardResponse::error(err.kind)
        }
    }
}

/// 获取指定趋势榜单：负责上游抓取、429 单次重试、HTML/JSON 解析、排序与 SQLite L2 缓存。
pub async fn get_trend_board(
    state: &dyn CatalogHost,
    board: &str,
    language: Option<&str>,
    category: Option<&str>,
    force_refresh: bool,
) -> crate::AppResult<TrendBoardResponse> {
    struct DirectTrend;
    let board = TrendBoardId::parse(board)?;
    let language = board_language(language)?;
    let auth = RequestCredential::github(state)?;
    let key = (
        board,
        normalize_filter_part(language),
        normalize_filter_part(category),
        force_refresh,
        auth.key(),
        (board == TrendBoardId::New).then(crate::date_utils::today_days),
    );
    auth.scope(state.signals(), async {
        // 避免榜单抓取的完整 Future 嵌入单飞等待和凭据作用域，放大桌面端分发栈。
        let run = || {
            Box::pin(get_trend_board_once(
                state,
                board,
                language,
                category,
                force_refresh,
                &auth,
            ))
        };
        let result = if matches!(
            board,
            TrendBoardId::Daily | TrendBoardId::Weekly | TrendBoardId::Monthly | TrendBoardId::New
        ) {
            let table = state
                .signals()
                .request_flights()
                .get::<DirectTrend, _, TrendBoardResponse>();
            table.run(key, run).await.as_ref().clone()
        } else {
            run().await
        };
        auth.check_current(state)?;
        Ok(result)
    })
    .await
}

async fn get_trend_board_once(
    state: &dyn CatalogHost,
    board_id: TrendBoardId,
    language: Option<&str>,
    category: Option<&str>,
    force_refresh: bool,
    auth: &RequestCredential,
) -> TrendBoardResponse {
    let started = std::time::Instant::now();
    match board_id {
        TrendBoardId::Daily | TrendBoardId::Weekly | TrendBoardId::Monthly => {
            fetch_direct_board_with_l2(
                state,
                board_id,
                language,
                category,
                force_refresh,
                DirectBoardContext { started, auth },
                || fetch_trending_repos(state, board_id, language),
            )
            .await
        }
        TrendBoardId::New => {
            fetch_direct_board_with_l2(
                state,
                board_id,
                language,
                category,
                force_refresh,
                DirectBoardContext { started, auth },
                || fetch_github_new_repos(state, auth, language),
            )
            .await
        }
        TrendBoardId::Rising => {
            fetch_doforce_board(
                state,
                board_id,
                language,
                category,
                force_refresh,
                started,
                sort_rising,
            )
            .await
        }
        TrendBoardId::Healthy => {
            fetch_doforce_board(
                state,
                board_id,
                language,
                category,
                force_refresh,
                started,
                sort_healthy,
            )
            .await
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn new_board_queries_only_public_repositories_and_rejects_private_nodes() {
    use crate::test_support::{serve_concurrent, Reply};
    use serde_json::{json, Value};
    let srv=serve_concurrent(|raw|async move{
        assert!(raw.starts_with("POST /graphql "));
        let sent:Value=serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(sent["variables"]["query"],"created:>2026-01-01 is:public sort:stars-desc");
        let repo=|name:&str,visibility:&str|json!({"owner":{"login":"acme"},"name":name,
            "stargazerCount":8,"forkCount":1,"isPrivate":visibility=="PRIVATE","visibility":visibility,
            "repositoryTopics":{"nodes":[]}});
        Reply::ok(json!({"data":{"search":{"pageInfo":{"hasNextPage":false},
            "nodes":[repo("app","PUBLIC"),repo("secret","PRIVATE"),repo("internal","INTERNAL")]}}}).to_string())
    }).await;
    let (rows, stale) = new_repos_graphql(
        &crate::github::CatalogService::new_empty(),
        "synthetic",
        "created:>2026-01-01",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert!(!stale);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "acme/app");
}

#[cfg(test)]
#[tokio::test]
async fn new_board_stale_page_never_renews_rank_cache() {
    use crate::test_support::{serve_concurrent, Reply};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = AtomicUsize::new(0);
    let srv = serve_concurrent(move |_| {
        let n = calls.fetch_add(1, Ordering::SeqCst);
        async move {
            match n {
                1 => Reply::status("502 Bad Gateway"),
                2 => Reply::status("429 Too Many Requests"),
                _ => Reply::ok(
                    serde_json::json!({"data":{"search":{
                        "pageInfo":{"hasNextPage":false},
                        "nodes":[{"owner":{"login":"acme"},"name":format!("app-{n}"),
                            "stargazerCount":8,"forkCount":1,"isPrivate":false,
                            "visibility":"PUBLIC","repositoryTopics":{"nodes":[]}}]
                    }}})
                    .to_string(),
                ),
            }
        }
    })
    .await;
    let state = crate::TestCatalogHost::test_with(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
    );
    *state.github_token.lock().unwrap() = Some("synthetic".into());
    let auth = RequestCredential::github(&state).unwrap();
    let key = build_trends_cache_key(TrendBoardId::New, None, None);
    let refresh = || {
        fetch_direct_board_with_l2(
            &state,
            TrendBoardId::New,
            None,
            None,
            true,
            DirectBoardContext {
                started: std::time::Instant::now(),
                auth: &auth,
            },
            || {
                new_repos_graphql(
                    state.catalog(),
                    auth.token().unwrap(),
                    "created:>2026-01-01",
                    Some(&srv.base),
                )
            },
        )
    };
    let first = refresh().await;
    assert!(!first.stale);
    assert_eq!(first.repos[0].id, "acme/app-0");
    state
        .db()
        .unwrap()
        .exec_write("UPDATE trend_board_cache SET cached_at=1", [])
        .unwrap();
    let snapshot = || {
        state
            .db()
            .unwrap()
            .get_trend_board_cache(&key)
            .unwrap()
            .unwrap()
    };
    let before = snapshot();
    for _ in 0..2 {
        let fallback = refresh().await;
        assert_eq!(fallback.repos, first.repos);
        assert!(fallback.stale);
        assert_eq!(snapshot(), before);
    }
    let recovered = refresh().await;
    assert!(!recovered.stale);
    assert_eq!(recovered.repos[0].id, "acme/app-3");
    assert!(snapshot().1 > before.1);
}
