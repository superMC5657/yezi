use crate::AppState;

/// 获取趋势榜单：统一完成抓源、429 重试、HTML/JSON 解析、排序与 L2 SQLite 缓存。
pub async fn get_trend_board(
    state: &AppState,
    board: crate::trends::models::TrendBoardId,
    language: Option<String>,
    category: Option<String>,
    force_refresh: Option<bool>,
) -> crate::AppResult<crate::trends::models::TrendBoardResponse> {
    state
        .scope(crate::trends::get_trend_board(
            state,
            board.as_str(),
            language.as_deref(),
            category.as_deref(),
            force_refresh.unwrap_or(false),
        ))
        .await
}

/// 读取在线搜索列表快照：`cache_key` 经 trim，空返回 `None`；新鲜度由 UI 判定。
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
    has_private: Option<bool>,
) -> crate::AppResult<()> {
    let db = state.db()?;
    Ok(db.save_search_list_cache(
        &cache_key,
        &norm_query,
        &payload_json,
        has_private.unwrap_or(false),
    )?)
}
