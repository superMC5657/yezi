//! 日志模块薄转发（底层由 `yezi-net::z_log` 实现，此处适配 `AppResult` 错误返回）。

use std::path::{Path, PathBuf};

pub use yezi_net::z_log::*;

/// 将 `log_dir` 内日志脱敏打包到 `dest`（目标路径由 UI 层文件对话框提供）。
pub fn export_log_bundle(log_dir: &Path, dest: &Path) -> crate::AppResult<PathBuf> {
    yezi_net::z_log::export_log_bundle_raw(log_dir, dest).map_err(crate::AppError::new)
}
