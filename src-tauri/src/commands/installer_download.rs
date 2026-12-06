pub use crate::installer::DownloadAssetResult;
use crate::AppState;
use tauri::{AppHandle, State};

/// 仅下载：复用 `installer::download` 通道与 SHA-256 校验，不调用安装器。
#[tauri::command(rename_all = "camelCase")]
pub async fn download_asset(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    app_id: String,
    asset_name: Option<String>,
) -> crate::AppResult<DownloadAssetResult> {
    let app_id = super::require_app_id(&app_id)?;
    Ok(crate::installer::download::download_only(
        &app_handle,
        &state,
        &app_id,
        asset_name.as_deref(),
    )
    .await?)
}

/// 协同取消指定应用的在途下载；若任务已进入安装阶段或已结束，返回 `false`。
#[tauri::command(rename_all = "camelCase")]
pub fn cancel_download(state: State<'_, AppState>, app_id: String) -> crate::AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    Ok(state.downloads.cancel(&app_id))
}

/// 在系统文件管理器中选中已下载的文件。
#[tauri::command]
pub fn show_file_in_folder(path: String) -> crate::AppResult<bool> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(crate::AppError::new("文件路径为空"));
    }
    Ok(super::system::open_desktop_path(
        std::path::Path::new(trimmed),
        true,
    )?)
}

/// 直接打开目录（若传入文件路径则打开其父目录）。
#[tauri::command]
pub fn open_folder(path: String) -> crate::AppResult<bool> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(crate::AppError::new("目录路径为空"));
    }
    Ok(super::system::open_desktop_path(
        std::path::Path::new(trimmed),
        false,
    )?)
}
