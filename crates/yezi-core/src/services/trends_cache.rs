use crate::models::AppSummary;
use crate::repositories::card_hydrator::placeholder_summary;
use crate::trends::models::{GrowthPeriod, TrendBoardId, TrendBoardStatus, TrendErrorKind};
use crate::AppState;

/// 获取趋势榜单：统一完成抓源、429 重试、HTML/JSON 解析、排序与 L2 SQLite 缓存。
pub async fn get_trend_board(
    state: &AppState,
    board: crate::trends::models::TrendBoardId,
    language: Option<String>,
    category: Option<String>,
    force_refresh: bool,
) -> crate::AppResult<crate::trends::models::TrendBoardResponse> {
    state
        .scope(crate::trends::get_trend_board(
            state,
            board.as_str(),
            language.as_deref(),
            category.as_deref(),
            force_refresh,
        ))
        .await
}

/// 榜单的一行：名次按数组顺序，卡片来自本地缓存。
#[derive(Debug, Clone)]
pub struct TrendCardRow {
    pub summary: AppSummary,
    /// 上游给出的周期增量。未提供或为零时为空，不以总星数代替。
    pub stars_gained: Option<u64>,
    /// 已确认没有可安装资产。
    pub confirmed_other: bool,
    /// 没有本地富卡，需要另行补齐。
    pub needs_card: bool,
}

#[derive(Debug, Clone)]
pub struct TrendCardBoard {
    pub board: TrendBoardId,
    /// 各行增量覆盖的周期。
    pub growth_period: GrowthPeriod,
    pub status: TrendBoardStatus,
    pub error_kind: Option<TrendErrorKind>,
    pub stale: bool,
    pub cached_at: Option<i64>,
    pub rows: Vec<TrendCardRow>,
}

/// 榜单名次与本地富卡合成一次返回。富卡只读本地，缺失的行先给最小信息。
pub async fn trend_card_board(
    state: &AppState,
    board: TrendBoardId,
    language: Option<String>,
    force_refresh: bool,
) -> crate::AppResult<TrendCardBoard> {
    let reply = Box::pin(get_trend_board(state, board, language, None, force_refresh)).await?;
    let ids = reply.repos.iter().map(|repo| repo.id.clone()).collect();
    let cards = super::catalog_detail::get_repo_cards_batch(state, ids).await?;
    let rows = reply
        .repos
        .into_iter()
        .zip(cards)
        .filter_map(|(repo, card)| {
            let needs_card = card.is_none();
            let confirmed_other = card.as_ref().is_some_and(|card| card.confirmed_other);
            let mut summary = match card {
                Some(card) => card.summary,
                None => placeholder_summary(&repo.id)?,
            };
            if needs_card {
                // 与富卡同名，补齐后行内标题不跳变。
                if let Some((_, name)) = repo.name.split_once('/') {
                    summary.core.name = name.to_string();
                }
                summary.core.description = repo.description.unwrap_or_default();
            }
            if repo.stars > 0 {
                summary.core.stars = repo.stars;
            }
            Some(TrendCardRow {
                summary,
                stars_gained: repo.stars_gained.filter(|gained| *gained > 0),
                confirmed_other,
                needs_card,
            })
        })
        .collect();
    Ok(TrendCardBoard {
        board,
        growth_period: board.growth_period(),
        status: reply.status,
        error_kind: reply.error_kind,
        stale: reply.stale,
        cached_at: reply.cached_at,
        rows,
    })
}

/// 读取或改写记住的榜单，与桌面两壳共用同一偏好。无法识别时用周榜。
pub fn trend_preference(
    state: &AppState,
    choose: Option<TrendBoardId>,
) -> crate::AppResult<TrendBoardId> {
    const KEY: &str = crate::db::UI_PREF_TRENDS_OPTS;
    if let Some(board) = choose {
        let value = serde_json::json!({ "board": board }).to_string();
        super::settings::ui_prefs_set(state, KEY, &value)?;
        return Ok(board);
    }
    let saved = super::settings::ui_prefs_get(state, KEY)?;
    Ok(saved
        .and_then(|value| serde_json::from_str::<serde_json::Value>(&value).ok())
        .and_then(|value| TrendBoardId::parse(value["board"].as_str()?).ok())
        .unwrap_or(TrendBoardId::Weekly))
}

/// 读取在线搜索列表快照：`cache_key` 经 trim，空返回 `None`。附带取得时间，时效由读取方判断。
pub fn get_search_list_cache(
    state: &AppState,
    cache_key: String,
) -> crate::AppResult<Option<crate::models::SearchListCacheEntry>> {
    let db = state.db()?;
    Ok(db
        .get_search_list_cache(&cache_key)?
        .map(
            |(payload_json, cached_at, has_private)| crate::models::SearchListCacheEntry {
                payload_json,
                cached_at,
                has_private,
            },
        ))
}

/// 保存在线搜索列表快照（`v: 2` 分页有序 id 索引）：键、查询与载荷经 trim，空串跳过；
/// 单条超过 64 KiB 拒绝；`has_private` 为真时随登出清除。
pub fn save_search_list_cache(
    state: &AppState,
    cache_key: String,
    norm_query: String,
    payload_json: String,
    has_private: bool,
    auth_generation: Option<u64>,
) -> crate::AppResult<()> {
    let db = state.db()?;
    // 切换凭据和清理索引也持有此锁。旧版调用方可能没有传递会话序号。
    if auth_generation.is_some_and(|generation| !state.signals.is_auth_generation(generation)) {
        return Ok(());
    }
    Ok(db.save_search_list_cache(&cache_key, &norm_query, &payload_json, has_private)?)
}

#[test]
fn delayed_index_cannot_reappear_after_logout_or_same_user_relogin() {
    let state = AppState::test_with(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
    );
    let key = "mine|1|20";
    let save = |generation| {
        save_search_list_cache(
            &state,
            key.into(),
            "mine".into(),
            "{}".into(),
            true,
            Some(generation),
        )
        .unwrap()
    };
    state.signals.replace_oauth_session(Some("same"));
    let old = yezi_catalog::RequestCredential::github(&state).unwrap();
    for token in [None, Some("same"), Some("other")] {
        state.signals.replace_oauth_session(token);
        save(old.auth_generation());
        assert!(get_search_list_cache(&state, key.into()).unwrap().is_none());
    }
    let current = yezi_catalog::RequestCredential::github(&state).unwrap();
    save(current.auth_generation());
    assert!(
        get_search_list_cache(&state, key.into())
            .unwrap()
            .unwrap()
            .has_private
    );
}

#[cfg(test)]
#[tokio::test]
async fn board_rows_keep_rank_and_never_present_total_stars_as_growth() {
    let mut item = crate::services::tests::sample_item("org/known");
    item.stars = 5;
    item.platforms = vec!["windows".into()];
    let state = AppState::test_with(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::with_items(vec![item]),
    );
    assert_eq!(
        trend_preference(&state, None).unwrap(),
        TrendBoardId::Weekly
    );
    trend_preference(&state, Some(TrendBoardId::Daily)).unwrap();
    assert_eq!(trend_preference(&state, None).unwrap(), TrendBoardId::Daily);
    let payload = r#"{"v":2,"items":[{"id":"a/new","stars":900},
        {"id":"org/known","stars":40,"stars_gained":12},{"id":"a/flat","stars":3,"stars_gained":0}]}"#;
    state
        .db()
        .unwrap()
        .save_trend_board_cache("weekly||", "weekly", payload)
        .unwrap();
    let board = trend_card_board(&state, TrendBoardId::Weekly, None, false)
        .await
        .unwrap();
    let rows: Vec<_> = board
        .rows
        .iter()
        .map(|row| {
            let core = &row.summary.core;
            (
                core.id.as_str(),
                core.stars,
                row.stars_gained,
                row.needs_card,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("a/new", 900, None, true),
            ("org/known", 40, Some(12), false),
            ("a/flat", 3, None, true),
        ]
    );
    assert_eq!(board.rows[1].summary.core.platforms, ["windows"]);
    assert_eq!(board.rows[0].summary.core.is_cataloged, Some(false));
    assert_eq!(board.rows[0].summary.core.name, "new");
    assert_eq!(board.rows[2].summary.core.name, "flat");
    assert!(!board.stale && board.cached_at.is_some());
}
