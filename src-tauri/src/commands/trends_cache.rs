use crate::AppState;
use tauri::State;

/// 获取趋势榜单：后端统一完成抓源、429 重试、HTML/JSON 解析、排序与 L2 SQLite 缓存。
#[tauri::command(rename_all = "camelCase")]
pub async fn get_trend_board(
    state: State<'_, AppState>,
    board: String,
    language: Option<String>,
    category: Option<String>,
    force_refresh: Option<bool>,
) -> crate::AppResult<crate::trends::models::TrendBoardResponse> {
    crate::trends::get_trend_board(
        &state,
        &board,
        language.as_deref(),
        category.as_deref(),
        force_refresh.unwrap_or(false),
    )
    .await
}

/// 读取在线搜索列表快照：`cache_key` 经 trim，空返回 `None`；新鲜度由前端判定。
#[tauri::command(rename_all = "camelCase")]
pub fn get_search_list_cache(
    state: State<'_, AppState>,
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
#[tauri::command(rename_all = "camelCase")]
pub fn save_search_list_cache(
    state: State<'_, AppState>,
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
