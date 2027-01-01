//! 在线搜索列表：缓存键与索引格式、新鲜度、失败归类，以及供移动端使用的整页读取。

use super::catalog_search::OnlineSearchResult;
use super::CatalogFacade;
use crate::forge::canonical_lookup_id;
use crate::models::AppSummary;
use crate::{AppResult, AppState};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// 首屏列表的新鲜窗口，命中时不联网。
pub const SEARCH_LIST_FRESH_MS: u64 = 5 * 60 * 1000;
/// 列表索引的有效期，续页在此期间直接使用缓存。
pub const SEARCH_LIST_TTL_MS: u64 = 30 * 60 * 1000;
/// 单页索引写入上限（32 KiB）。
pub const SEARCH_LIST_DB_MAX_BYTES: usize = 32 * 1024;
/// 在线搜索默认每页条数。
pub const DEFAULT_ONLINE_PER_PAGE: u32 = 20;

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

/// 在线搜索失败的展示分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineSearchErrorKind {
    RateLimited,
    Network,
    Unavailable,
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
    /// 联网失败，展示的是旧结果。
    pub stale: bool,
    /// 列表取得时间（Unix 秒）。没有可信时间时为空。
    pub cached_at: Option<i64>,
    /// 沿用旧结果的原因。
    pub error: Option<OnlineSearchErrorKind>,
}

struct CachedPage {
    rows: Vec<OnlineSearchRow>,
    has_more: bool,
    cached_at: i64,
    complete: bool,
}

async fn cached_page(state: &AppState, key: &str) -> Option<CachedPage> {
    let entry = super::trends_cache::get_search_list_cache(state, key.into()).ok()??;
    let index = SearchListIndexEnvelope::parse(&entry.payload_json)?;
    let wanted = index.ids.len();
    let cards = super::catalog_detail::get_repo_cards_batch(state, index.ids)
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
        has_more: index.has_more,
        cached_at: entry.cached_at,
    })
}

fn save_page(state: &AppState, key: &str, norm: &str, result: &OnlineSearchResult) {
    let index = SearchListIndexEnvelope {
        v: 2,
        ids: result
            .rows
            .iter()
            .map(|row| canonical_lookup_id(&row.core.id))
            .collect(),
        has_more: result.has_more,
    };
    if result.is_stale || index.ids.is_empty() {
        return;
    }
    if let Some(payload) = index.to_json() {
        let _ = super::trends_cache::save_search_list_cache(
            state,
            key.into(),
            norm.into(),
            payload,
            !result.private_ids.is_empty(),
            Some(result.auth_generation),
        );
    }
}

/// 读取一页在线结果。缓存够新时不联网，联网失败时退回任意时间的旧页并注明时间。
/// 与本地命中重复的条目、隐藏的条目不返回。
async fn online_page_with<Fut>(
    state: &AppState,
    query: &str,
    page: u32,
    force: bool,
    fetch: impl FnOnce(String, u32) -> Fut,
) -> Result<OnlineSearchPage, OnlineSearchErrorKind>
where
    Fut: std::future::Future<Output = AppResult<OnlineSearchResult>>,
{
    const FAILED: OnlineSearchErrorKind = OnlineSearchErrorKind::Unavailable;
    let page = page.max(1);
    let (key, norm) = build_search_list_db_key(query, page, DEFAULT_ONLINE_PER_PAGE);
    if norm.is_empty() {
        return Err(FAILED);
    }
    let generation = yezi_catalog::RequestCredential::github(state)
        .map_err(|_| FAILED)?
        .auth_generation();
    let window = if page == 1 {
        SEARCH_LIST_FRESH_MS
    } else {
        SEARCH_LIST_TTL_MS
    };
    let is_fresh = |hit: &CachedPage| {
        let age = crate::now_secs() - hit.cached_at;
        hit.complete && (0..window as i64 / 1000).contains(&age)
    };
    let cached = if force {
        None
    } else {
        cached_page(state, &key).await.filter(is_fresh)
    };
    let mut reply = match cached {
        Some(hit) => hit.into_page(page, None),
        None => match fetch(query.trim().to_string(), page).await {
            Ok(result) => {
                save_page(state, &key, &norm, &result);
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
                    cached_at: (!result.is_stale).then(crate::now_secs),
                    error: None,
                }
            }
            Err(err) => {
                let kind = classify_online_error(&err.to_string());
                let hit = cached_page(state, &key).await.ok_or(kind)?;
                hit.into_page(page, Some(kind))
            }
        },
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

impl CachedPage {
    fn into_page(self, page: u32, error: Option<OnlineSearchErrorKind>) -> OnlineSearchPage {
        OnlineSearchPage {
            rows: self.rows,
            page,
            has_more: self.has_more,
            duplicates: 0,
            stale: error.is_some(),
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
        force_refresh: bool,
    ) -> Result<OnlineSearchPage, OnlineSearchErrorKind> {
        let state = &self.state;
        state
            .scope(Box::pin(online_page_with(
                state,
                query,
                page,
                force_refresh,
                |query, page| {
                    super::catalog_search::search_apps_online(
                        state,
                        query,
                        None,
                        Some(page),
                        Some(DEFAULT_ONLINE_PER_PAGE),
                        force_refresh,
                    )
                },
            )))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let load = |page, force, online: bool| {
            online_page_with(&state, " Photo  Editor ", page, force, {
                let (state, calls) = (&state, &calls);
                move |_, _| async move {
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
            load(1, false, false).await.unwrap_err(),
            OnlineSearchErrorKind::Network
        );
        let first = load(1, false, true).await.unwrap();
        assert!(first.has_more && !first.stale && first.cached_at.is_some());
        assert_eq!(ids(&first), ["a/one", "a/two"]);
        let reused = load(1, false, false).await.unwrap();
        assert_eq!((ids(&reused), reused.stale), (ids(&first), false));
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        age(&state, 6 * 60);
        let stale = load(1, false, false).await.unwrap();
        assert!(stale.stale);
        assert_eq!(stale.error, Some(OnlineSearchErrorKind::Network));
        assert!(crate::now_secs() - stale.cached_at.unwrap() >= 6 * 60);
        assert_eq!(ids(&stale), ["a/one", "a/two"]);

        load(2, false, true).await.unwrap();
        age(&state, 6 * 60);
        assert!(!load(2, false, false).await.unwrap().stale);
        assert!(load(2, true, false).await.unwrap().stale);
        age(&state, 86_400);
        assert!(load(2, false, false).await.unwrap().stale);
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
        let page = online_page_with(&state, "photo", 1, false, |_, _| async {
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
        let page = online_page_with(&state, "mine", 1, false, |_, _| async {
            let mut old = reply(&state, &["me/secret"]);
            old.private_ids.push("me/secret".into());
            state.signals.replace_oauth_session(None);
            Ok(old)
        })
        .await;
        assert!(page.is_err());
        assert!(cached_page(&state, "mine|1|20").await.is_none());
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
