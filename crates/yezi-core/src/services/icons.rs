use crate::icons::{IconCycleResult, IconHit};
use crate::AppState;

/// 获取并缓存远程图标，返回本地缓存绝对路径与级别元数据。
pub async fn get_or_fetch_icon(
    state: &AppState,
    app_id: Option<String>,
    remote_url: String,
) -> crate::AppResult<IconHit> {
    crate::icons::get_or_fetch_icon(state, app_id, remote_url).await
}

/// 循环切换应用图标 (L1..=L5)。
pub async fn cycle_app_icon(state: &AppState, app_id: String) -> crate::AppResult<IconCycleResult> {
    crate::icons::cycle_app_icon(state, app_id).await
}

/// 只读恢复或探测应用当前图标轮换状态。
pub async fn restore_or_fetch_icon_cycle(
    state: &AppState,
    app_id: String,
) -> crate::AppResult<IconCycleResult> {
    crate::icons::restore_or_fetch_icon_cycle(state, app_id).await
}
