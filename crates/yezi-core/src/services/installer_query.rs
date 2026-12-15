use crate::models::InstalledApp;
use crate::{AppResult, AppState};
use std::sync::Arc;

/// 已安装应用列表（含路径自愈、导入版本更正与幽灵隐藏）。
pub async fn get_installed_apps(state: &AppState) -> AppResult<Vec<InstalledApp>> {
    let _guard = state.inventory_scan.lock().await;
    crate::installer::managed::load_installed_apps(state).await
}

/// 手动探测单个应用的版本：运行其主程序的 `--version` 并写回安装记录，返回探测到的版本号。
/// 仅由用户在无静态版本源的应用上显式触发，扫描与刷新从不调用（ADR-0033）。
pub async fn probe_app_version(state: &AppState, app_id: String) -> AppResult<String> {
    let app_id = super::require_app_id(&app_id)?;
    crate::installer::version_probe::probe_installed_version(state, &app_id).await
}

/// 手动设置或清空单个无静态版本源应用的版本号，并返回写回后的版本号。
pub async fn set_app_version(
    state: &AppState,
    app_id: String,
    version: String,
) -> AppResult<String> {
    let app_id = super::require_app_id(&app_id)?;
    let guard = state.install_locks.try_acquire(&app_id)?;
    let app = state.db()?.get_installed_app(&app_id)?;
    if let Some(app) = app {
        guard.lock_installed(&app)?;
        guard.invalidate()?;
    }
    let db = state.db()?;
    crate::installer::managed::set_installed_version(&db, &app_id, &version).map_err(Into::into)
}

/// 启动应用：在阻塞线程池中解析可执行路径并启动进程。
pub async fn launch_app(state: Arc<AppState>, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    crate::installer::run_blocking(move || {
        crate::installer::managed::launch_installed_app(state.as_ref(), &app_id)
    })
    .await?
}
