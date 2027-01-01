//! Discovery commands. Filtering, caching and fallback rules live in the shared core.

use super::{AppRow, PlatformState, Reply, SessionState};
use serde::{Deserialize, Serialize};
use std::{future::Future, time::Duration};
use tokio::time::timeout;
use yezi_core::{
    services::{
        match_alternative_hint, CategoryOverview, DiscoverQuery, FoundPlatforms, OnlineSearchMode,
        PlatformCounts, RepoFetchError, TrendCardResult, TrendEnrichRequest,
    },
    trends::models::{GrowthPeriod, TrendBoardId, TrendBoardStatus},
    FetchErrorKind,
};

#[derive(Serialize)]
pub(crate) struct Page {
    pub(super) items: Vec<AppRow>,
    pub(super) total: usize,
    has_more: bool,
    pub(super) matched: usize,
    pub(super) platform_counts: PlatformCounts,
    unconfirmed: usize,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn browse_apps(session: SessionState<'_>, filter: DiscoverQuery) -> Reply<Page> {
    session
        .local(move |core| {
            let feed = core.catalog().discover(&filter)?;
            let row = |app| {
                let alternative = match_alternative_hint(&app, &filter.query);
                let confirmed_other = feed.confirmed_other.contains(&app.core.id);
                AppRow {
                    alternative,
                    ..AppRow::confirmed(app, confirmed_other)
                }
            };
            Ok(Page {
                items: feed.items.into_iter().map(row).collect(),
                total: feed.total,
                has_more: feed.has_more,
                matched: feed.matched,
                platform_counts: feed.platform_counts,
                unconfirmed: feed.unconfirmed,
            })
        })
        .await
}

#[derive(Serialize)]
pub(crate) struct Categories {
    groups: Vec<Category>,
    pub(super) total: usize,
    pub(super) matched: usize,
    platform_counts: PlatformCounts,
}

#[derive(Serialize)]
struct Category {
    id: String,
    count: usize,
    top: Vec<AppRow>,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn browse_categories(
    session: SessionState<'_>,
    platforms: Vec<String>,
    found: Vec<FoundPlatforms>,
) -> Reply<Categories> {
    session
        .local(move |core| {
            let CategoryOverview {
                groups,
                total,
                matched,
                platform_counts,
            } = core.catalog().category_overview(&platforms, &found)?;
            let groups = groups.into_iter().map(|group| Category {
                id: group.category,
                count: group.count,
                top: group.top.into_iter().map(AppRow::from).collect(),
            });
            Ok(Categories {
                groups: groups.collect(),
                total,
                matched,
                platform_counts,
            })
        })
        .await
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HistoryChange {
    Record(String),
    Remove(String),
    Clear,
}

/// Applies one edit and returns the list after it, so the page never merges two replies.
#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn search_history(
    session: SessionState<'_>,
    change: Option<HistoryChange>,
) -> Reply<Vec<String>> {
    session
        .local(move |core| {
            let social = core.social();
            match change {
                Some(HistoryChange::Record(query)) => social.record_search_query(&query)?,
                Some(HistoryChange::Remove(query)) => social.remove_search_query(&query)?,
                Some(HistoryChange::Clear) => social.clear_search_history()?,
                None => {}
            }
            social.get_search_history()
        })
        .await
}

async fn bounded<T>(
    seconds: u64,
    request: impl Future<Output = Reply<T>>,
    late: &'static str,
) -> Reply<T> {
    timeout(Duration::from_secs(seconds), Box::pin(request))
        .await
        .map_err(|_| late)?
}

#[derive(Serialize)]
pub(crate) struct OnlinePage {
    items: Vec<AppRow>,
    page: u32,
    has_more: bool,
    duplicates: usize,
    stale: bool,
    revalidate: bool,
    cached_at: Option<i64>,
    error: Option<FetchErrorKind>,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn search_online(
    session: SessionState<'_>,
    query: String,
    page: u32,
    mode: OnlineSearchMode,
) -> Reply<OnlinePage> {
    let catalog = session.running().await?.catalog();
    let request = async {
        let found = catalog.online_search_page(&query, page, mode).await;
        let found = found.map_err(FetchErrorKind::as_str)?;
        let row = |row: yezi_core::services::OnlineSearchRow| {
            AppRow::confirmed(row.summary, row.confirmed_other)
        };
        Ok(OnlinePage {
            items: found.rows.into_iter().map(row).collect(),
            page: found.page,
            has_more: found.has_more,
            duplicates: found.duplicates,
            stale: found.stale,
            revalidate: found.revalidate,
            cached_at: found.cached_at,
            error: found.error,
        })
    };
    bounded(40, request, "timeout").await
}

#[derive(Serialize)]
pub(crate) struct TrendRow {
    #[serde(flatten)]
    app: AppRow,
    #[serde(skip_serializing_if = "Option::is_none")]
    stars_gained: Option<u64>,
    /// The repository card still has to be fetched with `trend_cards`.
    needs_card: bool,
    /// The saved card is older than the shared window. It stays visible while `trend_cards` checks it.
    card_expired: bool,
}

#[derive(Serialize)]
pub(crate) struct TrendBoard {
    board: TrendBoardId,
    growth_period: GrowthPeriod,
    status: TrendBoardStatus,
    error_kind: Option<FetchErrorKind>,
    stale: bool,
    cached_at: Option<i64>,
    items: Vec<TrendRow>,
}

/// Without a board this opens the one chosen last time.
#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn trend_board(
    session: SessionState<'_>,
    board: Option<TrendBoardId>,
    language: Option<String>,
    force: bool,
) -> Reply<TrendBoard> {
    let board = session
        .local(move |core| {
            let trends = core.trends();
            let Some(board) = board else {
                return trends.last_board();
            };
            trends.remember_board(board).map(|()| board)
        })
        .await?;
    let trends = session.running().await?.trends();
    let request = async {
        let reply = trends
            .card_board(board, language.as_deref(), force)
            .await
            .map_err(|_| "unavailable")?;
        let row = |row: yezi_core::services::TrendCardRow| TrendRow {
            app: AppRow::confirmed(row.summary, row.confirmed_other),
            stars_gained: row.stars_gained,
            needs_card: row.needs_card,
            card_expired: row.card_expired,
        };
        Ok(TrendBoard {
            board: reply.board,
            growth_period: reply.growth_period,
            status: reply.status,
            error_kind: reply.error_kind,
            stale: reply.stale,
            cached_at: reply.cached_at,
            items: reply.rows.into_iter().map(row).collect(),
        })
    };
    // One upstream asks for a wait of up to a minute before its only retry.
    bounded(75, request, "timeout").await
}

/// Why one repository has no card while the rest of the batch may have theirs.
#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum CardError {
    NotFound,
    #[serde(untagged)]
    Failed(FetchErrorKind),
}

/// A failed refresh may still return the card saved earlier, so both fields can be present.
#[derive(Serialize)]
pub(crate) struct CardReply {
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<AppRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<CardError>,
}

impl From<TrendCardResult> for CardReply {
    fn from(result: TrendCardResult) -> Self {
        let (card, failure) = match result {
            Ok(card) => (
                Some(AppRow::confirmed(card.summary, card.confirmed_other)),
                card.failure,
            ),
            Err(failure) => (None, Some(failure)),
        };
        let error = failure.map(|failure| match failure {
            RepoFetchError::NotFound => CardError::NotFound,
            RepoFetchError::Failed(kind) => CardError::Failed(kind),
        });
        Self { card, error }
    }
}

/// Fills in cards for repositories outside the catalog. Each slot succeeds or fails on its own.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn trend_cards(
    session: SessionState<'_>,
    board: TrendBoardId,
    app_ids: Vec<String>,
    force: bool,
) -> Reply<Vec<CardReply>> {
    let catalog = session.running().await?.catalog();
    let repos = app_ids
        .iter()
        .map(|id| {
            let (owner, repo) = id.split_once('/').unwrap_or_default();
            TrendEnrichRequest {
                owner: owner.into(),
                repo: repo.into(),
            }
        })
        .collect();
    let request = async {
        let cards = catalog
            .enrich_trend_cards(repos, Some(board.as_str().into()), force)
            .await
            .map_err(|_| "unavailable")?;
        Ok(cards.into_iter().map(CardReply::from).collect())
    };
    bounded(45, request, "timeout").await
}

#[derive(Serialize)]
pub(crate) struct PlatformRow {
    id: String,
    state: PlatformState,
    platforms: Vec<String>,
}

/// Looks up platforms for a whole list at once. `unknown` in the reply means the lookup failed.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn app_platforms(
    session: SessionState<'_>,
    app_ids: Vec<String>,
    force: bool,
) -> Reply<Vec<PlatformRow>> {
    let detail = session.running().await?.detail();
    let request = async {
        let found = detail.get_platforms_lite_batch(app_ids, force).await;
        Ok(found
            .into_iter()
            .flat_map(|item| {
                use yezi_core::models::PlatformOutcome;
                let state = match item.outcome() {
                    PlatformOutcome::Known => PlatformState::Known,
                    PlatformOutcome::ConfirmedOther => PlatformState::None,
                    PlatformOutcome::TemporaryOther => PlatformState::Unknown,
                };
                let platforms = match (state, item.result) {
                    (PlatformState::Known, Some(result)) => result.platforms,
                    _ => Vec::new(),
                };
                item.input_ids.into_iter().map(move |id| PlatformRow {
                    id,
                    state,
                    platforms: platforms.clone(),
                })
            })
            .collect())
    };
    bounded(45, request, "timeout").await
}

#[cfg(all(test, not(target_os = "android")))]
pub(super) mod tests {
    use super::*;
    use crate::session::Session;
    use serde_json::{json, to_value};
    use yezi_core::runtime::CoreRuntime;

    /// The same commands answer from local data on every mobile platform.
    /// Expects the `fixture/*` catalog and never leaves the device.
    pub(in crate::session) async fn answers_without_a_device(
        session: &Session,
        core: &CoreRuntime,
    ) {
        let index = r#"{"v":2,"ids":["fixture/droid","fixture/fruit"],"hasMore":true}"#;
        core.catalog()
            .save_search_list_cache("elsewhere|1|20", "elsewhere", index, false, None)
            .unwrap();
        let online = search_online(session, " Elsewhere ".into(), 1, OnlineSearchMode::Cached)
            .await
            .unwrap();
        let wire = to_value(&online).unwrap();
        assert_eq!(wire["items"][1]["id"], "fixture/fruit");
        assert_eq!(wire["items"][1]["platform_state"], "known");
        assert_eq!(
            (&wire["stale"], &wire["has_more"]),
            (&json!(false), &json!(true))
        );

        assert_eq!(
            trend_board(
                session,
                Some(TrendBoardId::Monthly),
                Some("go\"".into()),
                false
            )
            .await
            .err(),
            Some("unavailable")
        );
        let board = session.local(|core| core.trends().last_board());
        assert_eq!(board.await.unwrap(), TrendBoardId::Monthly);

        let ids = vec!["fixture/fruit".into(), "not a repository".into()];
        let cards = trend_cards(session, TrendBoardId::Weekly, ids.clone(), false)
            .await
            .unwrap();
        let cards = to_value(&cards).unwrap();
        assert_eq!(cards[0]["card"]["platforms"], json!(["ios"]));
        assert_eq!(cards[1], json!({"error": "unavailable"}));
        let platforms = app_platforms(session, ids, false).await.unwrap();
        assert_eq!(platforms[0].state, PlatformState::Known);
        assert_eq!(platforms[1].state, PlatformState::Unknown);
    }

    #[test]
    fn unknown_and_confirmed_empty_platforms_stay_distinct() {
        let windows = ["windows".to_string()];
        assert_eq!(PlatformState::of(&windows, true), PlatformState::Known);
        assert_eq!(PlatformState::of(&[], true), PlatformState::None);
        assert_eq!(PlatformState::of(&[], false), PlatformState::Unknown);
    }

    #[test]
    fn every_missing_card_carries_its_reason() {
        let wire = |error| to_value(CardReply::from(Err(error))).unwrap();
        assert_eq!(
            wire(RepoFetchError::NotFound),
            json!({"error": "not-found"})
        );
        assert_eq!(
            wire(RepoFetchError::Failed(FetchErrorKind::RateLimited)),
            json!({"error": "rate-limited"})
        );
        // A failed refresh hands back the card saved earlier together with the reason.
        let saved = json!({"id": "a/b", "name": "b", "owner": "a", "repo": "b", "icon": "", "icon_bg": "",
            "description": "", "stars": 1, "forks": 0, "license": "", "latest_version": "", "category": "",
            "category_name": "", "is_verified": false, "platforms": []});
        let kept = to_value(CardReply {
            card: Some(
                serde_json::from_value::<yezi_core::models::AppSummary>(saved)
                    .unwrap()
                    .into(),
            ),
            error: Some(CardError::Failed(FetchErrorKind::Timeout)),
        })
        .unwrap();
        assert!(kept["card"].is_object());
        assert_eq!(kept["error"], "timeout");
    }

    #[tokio::test]
    async fn a_late_reply_reports_its_own_reason() {
        let never = std::future::pending::<Reply<()>>();
        assert_eq!(bounded(0, never, "timeout").await, Err("timeout"));
    }
}
