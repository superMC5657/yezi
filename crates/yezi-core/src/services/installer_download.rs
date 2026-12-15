use crate::{AppError, AppResult, AppState};

pub use crate::installer::DownloadAssetResult;

/// 仅下载：复用安装通道（经用户配置镜像加速）+ 流式下载 + SHA-256 校验 + 进度事件，
/// 但不调用任何安装器。文件落盘至用户配置的下载目录，前端展示进度并提供“打开所在文件夹”。
pub async fn download_asset(
    state: &AppState,
    app_id: String,
    asset_name: Option<String>,
) -> AppResult<DownloadAssetResult> {
    state
        .scope(async move {
            let app_id = super::require_app_id(&app_id)?;
            crate::installer::download::download_only(
                state.events.as_ref(),
                state,
                &app_id,
                asset_name.as_deref(),
            )
            .await
        })
        .await
}

/// 将进度、取消与本次调用绑定；旧入口仍可不携带任务编号。
pub async fn download_asset_attempt(
    state: &AppState,
    app_id: String,
    asset_name: Option<String>,
    attempt_id: Option<u64>,
) -> AppResult<DownloadAssetResult> {
    crate::installer::with_download_attempt(attempt_id, download_asset(state, app_id, asset_name))
        .await
}

/// 协同取消指定应用的在途下载；若任务已进入安装阶段或已结束，返回 `false`。
pub fn cancel_download(state: &AppState, app_id: String) -> AppResult<bool> {
    cancel_download_attempt(state, app_id, None)
}

pub fn cancel_download_attempt(
    state: &AppState,
    app_id: String,
    attempt_id: Option<u64>,
) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    Ok(state.downloads.cancel_attempt(&app_id, attempt_id))
}

/// 在系统文件管理器中选中已下载的文件（Windows 资源管理器 /select，macOS 访达 -R，Linux 打开父目录）。
pub fn show_file_in_folder(path: &std::path::Path) -> AppResult<bool> {
    if path.as_os_str().is_empty() || path.to_string_lossy().trim().is_empty() {
        return Err(AppError::invalid_input("文件路径为空"));
    }
    Ok(super::system::open_desktop_path(path, true)?)
}

/// 直接打开目录（若传入文件路径则打开其父目录）。
pub fn open_folder(path: &std::path::Path) -> AppResult<bool> {
    if path.as_os_str().is_empty() || path.to_string_lossy().trim().is_empty() {
        return Err(AppError::invalid_input("目录路径为空"));
    }
    Ok(super::system::open_desktop_path(path, false)?)
}
