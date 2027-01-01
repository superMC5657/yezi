//! 在线搜索列表：缓存键与索引格式、新鲜度、失败归类，以及供移动端使用的整页读取。

use super::catalog_search::OnlineSearchResult;
use super::CatalogFacade;
use crate::forge::canonical_lookup_id;
use crate::models::AppSummary;
use crate::trends::models::TrendErrorKind;
use crate::{AppResult, AppState};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};

/// 首屏列表的新鲜窗口，命中时不联网。
pub const SEARCH_LIST_FRESH_MS: u64 = 5 * 60 * 1000;
/// 列表索引的有效期，续页在此期间直接使用缓存。
pub const SEARCH_LIST_TTL_MS: u64 = 30 * 60 * 1000;
/// 单页索引写入上限（32 KiB）。
pub const SEARCH_LIST_DB_MAX_BYTES: usize = 32 * 1024;
/// 在线搜索默认每页条数。
pub const DEFAULT_ONLINE_PER_PAGE: u32 = 20;
/// 整页联网读取的时限。短于界面的等待，超时后仍能交付旧页。
const FETCH_TIMEOUT: Duration = Duration::from_secs(35);

/// 一次整页读取可以使用的来源。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineSearchMode {
    /// 新鲜的缓存直接使用，有效期内的首页先交付旧页并要求重验。
    #[default]
    Cached,
    /// 跳过列表缓存，允许条件请求。
    Revalidate,
    /// 用户要求重新搜索。
    Force,
    /// 只读缓存，用于恢复页面，不替用户发起搜索。
    Stored,
}

/// 归一化搜索词：去首尾空白、小写、连续空白压为单个空格。
pub fn normalize_search_query(query: &str) -> String {
    query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// 构造 SQLite 列表缓存键 `"{norm}|{page}|{per_page}"` 与归一化查询词。
pub fn build_search_list_db_key(query: &str, page: u32, per_page: u32) -> (String, String) {
    let norm = normalize_search_query(query);
    let p = page.max(1);
    let pp = per_page.max(1);
    (format!("{norm}|{p}|{pp}"), norm)
}

/// 列表缓存只存有序 ID，卡片内容来自共享富卡表。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchListIndexEnvelope {
    pub v: u8,
    pub ids: Vec<String>,
    pub has_more: bool,
}

impl SearchListIndexEnvelope {
    pub fn parse(json: &str) -> Option<Self> {
        let parsed: Self = serde_json::from_str(json).ok()?;
        if parsed.v != 2 || parsed.ids.is_empty() {
            return None;
        }
        let mut clean = Vec::with_capacity(parsed.ids.len());
        let mut seen = HashSet::new();
        for raw in parsed.ids {
            let id = canonical_lookup_id(&raw);
            if !id.is_empty() && seen.insert(id.clone()) {
                clean.push(id);
            }
        }
        if clean.is_empty() {
            return None;
        }
        Some(Self {
            v: 2,
            ids: clean,
            has_more: parsed.has_more,
        })
    }

    pub fn to_json(&self) -> Option<String> {
        let json = serde_json::to_string(self).ok()?;
        (json.len() <= SEARCH_LIST_DB_MAX_BYTES).then_some(json)
    }
}

/// 列表缓存中的一页，只含顺序与取得时间。
#[derive(Debug, Clone)]
pub struct SearchListPage {
    pub ids: Vec<String>,
    pub has_more: bool,
    pub has_private: bool,
    /// 取得时间（Unix 秒）。
    pub cached_at: i64,
}

/// 取得后写入列表缓存的一页。登录会话已变化时不写入。
#[derive(Debug, Clone)]
pub struct SearchListWrite {
    pub ids: Vec<String>,
    pub has_more: bool,
    pub has_private: bool,
    pub auth_generation: u64,
}

/// 首页在短窗口外需要重验，续页在列表有效期内可直接使用。缺行的页总要重取。
pub fn search_page_is_fresh(page: u32, age_ms: u64, complete: bool) -> bool {
    let window = if page <= 1 {
        SEARCH_LIST_FRESH_MS
    } else {
        SEARCH_LIST_TTL_MS
    };
    complete && age_ms < window
}

fn read_list_page(
    state: &AppState,
    query: &str,
    page: u32,
    per_page: u32,
) -> Option<SearchListPage> {
    let (key, _) = build_search_list_db_key(query, page, per_page);
    let entry = super::trends_cache::get_search_list_cache(state, key).ok()??;
    let index = SearchListIndexEnvelope::parse(&entry.payload_json)?;
    Some(SearchListPage {
        ids: index.ids,
        has_more: index.has_more,
        has_private: entry.has_private,
        cached_at: entry.cached_at,
    })
}

fn save_list_page(state: &AppState, query: &str, page: u32, per_page: u32, list: SearchListWrite) {
    let (key, norm) = build_search_list_db_key(query, page, per_page);
    let index = SearchListIndexEnvelope {
        v: 2,
        ids: list.ids,
        has_more: list.has_more,
    };
    if norm.is_empty() || index.ids.is_empty() {
        return;
    }
    if let Some(payload) = index.to_json() {
        let _ = super::trends_cache::save_search_list_cache(
            state,
            key,
            norm,
            payload,
            list.has_private,
            Some(list.auth_generation),
        );
    }
}

/// 在线搜索失败的展示分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineSearchErrorKind {
    RateLimited,
    Network,
    Unavailable,
}

impl From<TrendErrorKind> for OnlineSearchErrorKind {
    fn from(kind: TrendErrorKind) -> Self {
        match kind {
            TrendErrorKind::RateLimited => Self::RateLimited,
            TrendErrorKind::Network | TrendErrorKind::Timeout => Self::Network,
            TrendErrorKind::Unavailable => Self::Unavailable,
        }
    }
}

pub fn classify_online_error(err: &str) -> OnlineSearchErrorKind {
    let lower = err.to_ascii_lowercase();
    if lower.contains("403")
        || lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("ratelimit")
        || lower.contains("限流")
    {
        OnlineSearchErrorKind::RateLimited
    } else if lower.contains("timeout")
        || lower.contains("dns")
        || lower.contains("connect")
        || lower.contains("network")
        || lower.contains("网络")
    {
        OnlineSearchErrorKind::Network
    } else {
        OnlineSearchErrorKind::Unavailable
    }
}

/// 搜索词命中平替名称而没有命中应用名时，返回对应的商业软件名。
pub fn match_alternative_hint(app: &AppSummary, query: &str) -> Option<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() || app.core.name.to_lowercase().contains(&q) {
        return None;
    }
    app.core
        .alternatives
        .iter()
        .find(|alt| alt.to_lowercase().contains(&q))
        .cloned()
}

#[derive(Debug, Clone, Serialize)]
pub struct OnlineSearchRow {
    pub summary: AppSummary,
    /// 已确认没有可安装资产，区别于尚未查询。
    pub confirmed_other: bool,
}

#[derive(Debug, Serialize)]
pub struct OnlineSearchPage {
    pub rows: Vec<OnlineSearchRow>,
    pub page: u32,
    pub has_more: bool,
    /// 因本地目录已命中而不再重复展示的条数。
    pub duplicates: usize,
    /// 展示的是失败后回退的旧结果，或已过有效期的缓存。
    pub stale: bool,
    /// 先交付的缓存，仍需用 `Revalidate` 取一次。
    pub revalidate: bool,
    /// 列表取得时间（Unix 秒）。没有可信时间时为空。
    pub cached_at: Option<i64>,
    /// 本次请求失败的原因。
    pub error: Option<OnlineSearchErrorKind>,
}

struct CachedPage {
    rows: Vec<OnlineSearchRow>,
    has_more: bool,
    cached_at: i64,
    complete: bool,
}

async fn cached_page(state: &AppState, query: &str, page: u32) -> Option<CachedPage> {
    let list = read_list_page(state, query, page, DEFAULT_ONLINE_PER_PAGE)?;
    let wanted = list.ids.len();
    let cards = super::catalog_detail::get_repo_cards_batch(state, list.ids)
        .await
        .ok()?;
    let rows: Vec<_> = cards
        .into_iter()
        .flatten()
        .map(|card| OnlineSearchRow {
            summary: card.summary,
            confirmed_other: card.confirmed_other,
        })
        .collect();
    (!rows.is_empty()).then_some(CachedPage {
        complete: rows.len() == wanted,
        rows,
        has_more: list.has_more,
        cached_at: list.cached_at,
    })
}

/// 读取一页在线结果。联网失败或超时时退回任意时间的旧页，并注明时间和原因。
/// 与本地命中重复的条目、隐藏的条目不返回。
async fn online_page_with<Fut>(
    state: &AppState,
    query: &str,
    page: u32,
    mode: OnlineSearchMode,
    fetch: impl FnOnce(String, u32, bool) -> Fut,
) -> Result<OnlineSearchPage, OnlineSearchErrorKind>
where
    Fut: std::future::Future<Output = AppResult<OnlineSearchResult>>,
{
    const FAILED: OnlineSearchErrorKind = OnlineSearchErrorKind::Unavailable;
    let page = page.max(1);
    if normalize_search_query(query).is_empty() {
        return Err(FAILED);
    }
    let generation = yezi_catalog::RequestCredential::github(state)
        .map_err(|_| FAILED)?
        .auth_generation();
    let cached = cached_page(state, query, page).await;
    // 时钟回拨后的未来时间视为过期。
    let age_ms = cached.as_ref().map_or(u64::MAX, |hit| {
        let age = u64::try_from(crate::now_secs() - hit.cached_at);
        age.map_or(u64::MAX, |secs| secs * 1000)
    });
    let complete = cached.as_ref().is_some_and(|hit| hit.complete);
    let current = complete && age_ms < SEARCH_LIST_TTL_MS;
    let fresh = search_page_is_fresh(page, age_ms, complete);
    let mut reply = match (mode, cached) {
        (OnlineSearchMode::Stored, hit) => OnlineSearchPage {
            stale: age_ms >= SEARCH_LIST_TTL_MS,
            ..hit.ok_or(FAILED)?.into_page(page, None)
        },
        (OnlineSearchMode::Cached, Some(hit)) if current => OnlineSearchPage {
            revalidate: !fresh,
            ..hit.into_page(page, None)
        },
        (mode, cached) => {
            let force = mode == OnlineSearchMode::Force;
            let request = fetch(query.trim().to_string(), page, force);
            let failed = match tokio::time::timeout(FETCH_TIMEOUT, request).await {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(err)) => Err(classify_online_error(&err.to_string())),
                Err(_) => Err(OnlineSearchErrorKind::Network),
            };
            match failed {
                Ok(result) => fetched_page(state, query, page, result, cached.as_ref()),
                Err(kind) => cached.ok_or(kind)?.into_page(page, Some(kind)),
            }
        }
    };
    // 换号后旧会话的私有结果不能再交付。
    if !state.signals.is_auth_generation(generation) {
        return Err(FAILED);
    }
    let hidden = super::hidden_rule_ids(state).map_err(|_| FAILED)?;
    let local: HashSet<String> = super::catalog_browse::visible_apps(state, query, None, None)
        .map_err(|_| FAILED)?
        .into_iter()
        .map(|app| canonical_lookup_id(&app.core.id))
        .collect();
    let mut seen = HashSet::new();
    let mut duplicates = 0;
    reply.rows.retain(|row| {
        let id = canonical_lookup_id(&row.summary.core.id);
        let listed = local.contains(&id);
        duplicates += usize::from(listed);
        !listed && !hidden.contains(&id) && seen.insert(id)
    });
    reply.duplicates = duplicates;
    Ok(reply)
}

/// 保存并交付一次成功答复。上游回退的旧载荷不写缓存，时间取自原来的列表。
fn fetched_page(
    state: &AppState,
    query: &str,
    page: u32,
    result: OnlineSearchResult,
    old: Option<&CachedPage>,
) -> OnlineSearchPage {
    let (cached_at, error) = if result.is_stale {
        let reason = result.stale_reason;
        let unknown = OnlineSearchErrorKind::Unavailable;
        (
            old.map(|hit| hit.cached_at),
            Some(reason.unwrap_or(unknown)),
        )
    } else {
        let list = SearchListWrite {
            ids: result
                .rows
                .iter()
                .map(|row| canonical_lookup_id(&row.core.id))
                .collect(),
            has_more: result.has_more,
            has_private: !result.private_ids.is_empty(),
            auth_generation: result.auth_generation,
        };
        save_list_page(state, query, page, DEFAULT_ONLINE_PER_PAGE, list);
        (Some(crate::now_secs()), None)
    };
    let confirmed: HashSet<_> = result.confirmed_other_ids.into_iter().collect();
    OnlineSearchPage {
        rows: result
            .rows
            .into_iter()
            .map(|summary| OnlineSearchRow {
                confirmed_other: confirmed.contains(&summary.core.id.to_lowercase()),
                summary,
            })
            .collect(),
        page,
        has_more: result.has_more,
        duplicates: 0,
        stale: result.is_stale,
        revalidate: false,
        cached_at,
        error,
    }
}

impl CachedPage {
    fn into_page(self, page: u32, error: Option<OnlineSearchErrorKind>) -> OnlineSearchPage {
        OnlineSearchPage {
            rows: self.rows,
            page,
            has_more: self.has_more,
            duplicates: 0,
            stale: error.is_some(),
            revalidate: false,
            cached_at: Some(self.cached_at),
            error,
        }
    }
}

impl CatalogFacade {
    pub async fn online_search_page(
        &self,
        query: &str,
        page: u32,
        mode: OnlineSearchMode,
    ) -> Result<OnlineSearchPage, OnlineSearchErrorKind> {
        let state = &self.state;
        state
            .scope(Box::pin(online_page_with(
                state,
                query,
                page,
                mode,
                |query, page, force| {
                    super::catalog_search::search_apps_online(
                        state,
                        query,
                        None,
                        Some(page),
                        Some(DEFAULT_ONLINE_PER_PAGE),
                        force,
                    )
                },
            )))
            .await
    }

    /// 已缓存的列表页，时效由调用方按 [`search_page_is_fresh`] 判断。
    pub fn search_list_page(
        &self,
        query: &str,
        page: u32,
        per_page: u32,
    ) -> Option<SearchListPage> {
        read_list_page(&self.state, query, page, per_page)
    }

    pub fn save_search_list_page(
        &self,
        query: &str,
        page: u32,
        per_page: u32,
        list: SearchListWrite,
    ) {
        save_list_page(&self.state, query, page, per_page, list);
    }
}

#[cfg(test)]
mod tests {
    use super::{OnlineSearchMode::*, *};
    use crate::db::Database;
    use crate::github::CatalogService;
    use crate::services::tests::sample_item;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn summary(id: &str) -> AppSummary {
        let catalog = CatalogService::with_items(vec![sample_item(id)]);
        let mut row = catalog.merged_summaries().pop().unwrap();
        row.core.is_cataloged = None;
        row.core.source = None;
        row.core.platforms = vec!["linux".into()];
        row
    }

    fn state(items: Vec<crate::github::CatalogItem>) -> AppState {
        AppState::test_with(
            Database::open_in_memory().unwrap(),
            CatalogService::with_items(items),
        )
    }

    fn reply(state: &AppState, ids: &[&str]) -> OnlineSearchResult {
        let rows: Vec<_> = ids.iter().map(|id| summary(id)).collect();
        let db = state.db().unwrap();
        for row in &rows {
            crate::repositories::card_hydrator::upsert_repo_card(
                &state.catalog,
                &db,
                row,
                false,
                None,
            );
        }
        drop(db);
        OnlineSearchResult {
            auth_generation: yezi_catalog::RequestCredential::auth_generation(
                &yezi_catalog::RequestCredential::github(state).unwrap(),
            ),
            has_more: true,
            rows,
            sid: String::new(),
            is_stale: false,
            stale_reason: None,
            confirmed_other_ids: vec![],
            private_ids: vec![],
        }
    }

    fn ids(page: &OnlineSearchPage) -> Vec<&str> {
        let ids = page.rows.iter().map(|row| row.summary.core.id.as_str());
        ids.collect()
    }

    fn age(state: &AppState, secs: i64) {
        let at = crate::now_secs() - secs;
        let db = state.db().unwrap();
        db.exec_write("UPDATE search_list_cache SET cached_at=?1", [at])
            .unwrap();
    }

    #[tokio::test]
    async fn fresh_pages_skip_the_network_and_failures_keep_a_dated_page() {
        let state = state(vec![]);
        let calls = AtomicUsize::new(0);
        let load = |page, mode, online: bool| {
            online_page_with(&state, " Photo  Editor ", page, mode, {
                let (state, calls) = (&state, &calls);
                move |_, _, _| async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    if online {
                        Ok(reply(state, &["a/one", "a/two"]))
                    } else {
                        Err("network unreachable".into())
                    }
                }
            })
        };
        assert_eq!(
            load(1, Cached, false).await.unwrap_err(),
            OnlineSearchErrorKind::Network
        );
        let first = load(1, Cached, true).await.unwrap();
        assert!(first.has_more && !first.stale && first.cached_at.is_some());
        assert_eq!(ids(&first), ["a/one", "a/two"]);
        let reused = load(1, Cached, false).await.unwrap();
        assert_eq!((ids(&reused), reused.stale), (ids(&first), false));
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // 有效期内的旧首页先交付，再由调用方重验。
        age(&state, 6 * 60);
        let painted = load(1, Cached, false).await.unwrap();
        assert!(painted.revalidate && !painted.stale);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let stale = load(1, Revalidate, false).await.unwrap();
        assert!(stale.stale && !stale.revalidate);
        assert_eq!(stale.error, Some(OnlineSearchErrorKind::Network));
        assert!(crate::now_secs() - stale.cached_at.unwrap() >= 6 * 60);
        assert_eq!(ids(&stale), ["a/one", "a/two"]);

        load(2, Cached, true).await.unwrap();
        age(&state, 6 * 60);
        let next = load(2, Cached, false).await.unwrap();
        assert!(!next.stale && !next.revalidate);
        assert!(load(2, Force, false).await.unwrap().stale);
        age(&state, 86_400);
        let expired = load(2, Cached, false).await.unwrap();
        assert_eq!(
            (expired.stale, expired.error),
            (true, Some(OnlineSearchErrorKind::Network))
        );
    }

    #[tokio::test]
    async fn restoring_a_page_never_starts_a_search() {
        let state = state(vec![]);
        let stored = || {
            online_page_with(&state, "tool", 1, Stored, |_, _, _| async {
                panic!("a restored page must not use the network")
            })
        };
        assert!(stored().await.is_err());
        let online = |_, _, _| async { Ok(reply(&state, &["a/one"])) };
        online_page_with(&state, "tool", 1, Cached, online)
            .await
            .unwrap();
        age(&state, 29 * 60);
        assert!(!stored().await.unwrap().stale);
        age(&state, 31 * 60);
        let page = stored().await.unwrap();
        assert!(page.stale && page.cached_at.is_some() && page.error.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn slow_and_degraded_replies_keep_the_time_and_reason_of_the_old_list() {
        let state = state(vec![]);
        let online = |_, _, _| async { Ok(reply(&state, &["a/one"])) };
        online_page_with(&state, "tool", 1, Cached, online)
            .await
            .unwrap();
        age(&state, 3600);
        let at = crate::now_secs() - 3600;
        let hang = |_, _, _| std::future::pending();
        let slow = online_page_with(&state, "tool", 1, Cached, hang)
            .await
            .unwrap();
        assert_eq!(slow.error, Some(OnlineSearchErrorKind::Network));
        assert!((slow.cached_at.unwrap() - at).abs() <= 1);

        // 登录后限流时，上游层以成功答复交回旧载荷。
        let degraded = |_, _, _| async {
            Ok(OnlineSearchResult {
                is_stale: true,
                stale_reason: Some(OnlineSearchErrorKind::RateLimited),
                ..reply(&state, &["a/one"])
            })
        };
        let page = online_page_with(&state, "tool", 1, Force, degraded)
            .await
            .unwrap();
        assert!(page.stale);
        assert_eq!(page.error, Some(OnlineSearchErrorKind::RateLimited));
        assert!((page.cached_at.unwrap() - at).abs() <= 1);
        // 旧载荷不能刷新列表时间。
        assert!(read_list_page(&state, "tool", 1, 20).unwrap().cached_at <= at + 1);
    }

    #[tokio::test]
    async fn local_hits_hidden_rows_and_repeated_coordinates_appear_once() {
        let mut local = sample_item("org/gimp");
        local.name = "GIMP".into();
        local.aliases = vec!["photo".into()];
        let state = state(vec![local]);
        state
            .db()
            .unwrap()
            .set_hidden_status("a/hidden", true)
            .unwrap();
        let page = online_page_with(&state, "photo", 1, Cached, |_, _, _| async {
            let ids = ["Org/GIMP", "a/hidden", "a/new", "A/New"];
            Ok(reply(&state, &ids))
        })
        .await
        .unwrap();
        assert_eq!(ids(&page), ["a/new"]);
        assert_eq!(page.duplicates, 1);
    }

    #[tokio::test]
    async fn a_reply_from_the_previous_account_is_dropped_without_reaching_the_cache() {
        let state = state(vec![]);
        state.signals.replace_oauth_session(Some("one"));
        let page = online_page_with(&state, "mine", 1, Cached, |_, _, _| async {
            let mut old = reply(&state, &["me/secret"]);
            old.private_ids.push("me/secret".into());
            state.signals.replace_oauth_session(None);
            Ok(old)
        })
        .await;
        assert!(page.is_err());
        assert!(cached_page(&state, "mine", 1).await.is_none());
    }

    #[test]
    fn commercial_names_explain_the_match_only_when_the_title_does_not() {
        let mut app = summary("o/gimp");
        app.core.name = "GIMP".into();
        app.core.alternatives = vec!["Adobe Photoshop".into()];
        let hint = |query| match_alternative_hint(&app, query);
        assert_eq!(hint(" PHOTOSHOP ").as_deref(), Some("Adobe Photoshop"));
        assert_eq!(hint("gimp"), None);
        assert_eq!(hint(""), None);
    }

    #[test]
    fn failures_are_grouped_for_the_shells() {
        use OnlineSearchErrorKind::*;
        for (text, kind) in [
            ("HTTP 403", RateLimited),
            ("GitHub 限流", RateLimited),
            ("dns error", Network),
            ("解析失败", Unavailable),
        ] {
            assert_eq!(classify_online_error(text), kind, "{text}");
        }
    }
}
