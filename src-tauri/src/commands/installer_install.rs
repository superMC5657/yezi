use crate::installer::{InstallEngine, InstallMode, InstallRequest};
use crate::models::InstalledApp;
use crate::{AppResult, AppState};
use tauri::{AppHandle, State};

/// 安装或原地更新应用核心命令（薄 IPC 适配器，业务编排统一收口于 `installer::engine`）。
#[tauri::command(rename_all = "camelCase")]
pub async fn install_app(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    app_id: String,
    asset_name: Option<String>,
    custom_install_dir: Option<String>,
    allow_unverified: Option<bool>,
    mode: Option<String>,
) -> AppResult<InstalledApp> {
    let app_id = super::require_app_id(&app_id)?;
    InstallEngine::install_or_update(
        &app_handle,
        &state,
        InstallRequest {
            app_id,
            asset_name,
            custom_install_dir,
            allow_unverified,
            mode: InstallMode::from_opt(mode.as_deref()),
        },
    )
    .await
}
