pub mod downloader_http;
pub mod downloader_progress;
pub mod executor;
pub mod managed;
pub mod node_pm;
pub mod paths;
pub mod version_probe;

#[cfg(test)]
mod tests;

pub use crate::models::DownloadTask;
pub use downloader_http::{
    download_with_progress, download_with_progress_cancellable, download_with_progress_tracked,
    DownloadRegistry, DownloadRequest, DOWNLOAD_CANCELLED_MARKER,
};
pub use executor::parse_uninstaller_command;
pub use paths::{
    default_download_dir, default_portable_base_dir, dirs_or_fallback, dirs_or_fallback_with_base,
    expand_env_path, resolve_uninstaller_command, sanitize_dir_name, sanitize_shortcut_name,
};

/// 同步阻塞闭包卸到 Tokio 阻塞线程池（注册表枚举、文件系统探测、解压、进程启动等）。
pub async fn run_blocking<T, F>(f: F) -> crate::AppResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| crate::AppError::new(e.to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetKind {
    Msi,
    SetupExe,
    PortableZip,
    PortableTarball,
    PortableBinary,
    Deb,
    Rpm,
    AppImage,
    Dmg,
    Pkg,
    Apk,
    Other,
}

/// `AssetKind -> &str` 唯一映射点（禁止另起重复映射）。
impl AssetKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AssetKind::Msi => "msi",
            AssetKind::SetupExe => "setup_exe",
            AssetKind::PortableZip => "portable_zip",
            AssetKind::PortableTarball => "portable_tarball",
            AssetKind::PortableBinary => "portable_binary",
            AssetKind::Deb => "deb",
            AssetKind::Rpm => "rpm",
            AssetKind::AppImage => "appimage",
            AssetKind::Dmg => "dmg",
            AssetKind::Pkg => "pkg",
            AssetKind::Apk => "apk",
            AssetKind::Other => "other",
        }
    }

    pub fn is_portable(&self) -> bool {
        matches!(
            self,
            AssetKind::PortableZip | AssetKind::PortableTarball | AssetKind::PortableBinary
        )
    }
}
