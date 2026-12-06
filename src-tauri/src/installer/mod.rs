pub mod download;
pub mod downloader_http;
pub mod downloader_progress;
pub mod engine;
pub mod inplace;
pub mod managed;
pub mod node_pm;
pub mod paths;
pub mod pe_sniff;
pub mod plan;
pub mod platform;
pub mod portable;
pub mod uninstall;
pub mod version_probe;

#[cfg(test)]
mod engine_e2e_tests;
#[cfg(test)]
mod tests;

pub use download::DownloadAssetResult;
pub use downloader_http::{
    download_with_progress, download_with_progress_cancellable, DownloadRegistry, DownloadRequest,
    DOWNLOAD_CANCELLED_MARKER,
};
pub use engine::{InstallEngine, InstallLockRegistry, InstallRequest};
pub use paths::{
    default_download_dir, default_portable_base_dir, dirs_or_fallback, dirs_or_fallback_with_base,
    expand_env_path, resolve_uninstaller_command, sanitize_dir_name, sanitize_shortcut_name,
};
pub use uninstall::parse_uninstaller_command;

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

    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "msi" => Some(Self::Msi),
            "setup_exe" => Some(Self::SetupExe),
            "portable_zip" => Some(Self::PortableZip),
            "portable_tarball" => Some(Self::PortableTarball),
            "portable_binary" => Some(Self::PortableBinary),
            "deb" => Some(Self::Deb),
            "rpm" => Some(Self::Rpm),
            "appimage" => Some(Self::AppImage),
            "dmg" => Some(Self::Dmg),
            "pkg" => Some(Self::Pkg),
            "apk" => Some(Self::Apk),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// 入站安装/更新意图（缺省或未知值归一为 `Auto`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    Install,
    Update,
    Auto,
}

impl InstallMode {
    pub fn from_opt(raw: Option<&str>) -> Self {
        match raw
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "install" => Self::Install,
            "update" => Self::Update,
            _ => Self::Auto,
        }
    }
}

/// 已安装应用归属域（持久化于 `installed_apps.install_scope`），界定更新落盘与卸载清理边界。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallScope {
    YeziPortable,
    ExternalInplace,
    SystemInstaller,
    MacosApp,
    NodePm,
}

impl InstallScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::YeziPortable => "yezi_portable",
            Self::ExternalInplace => "external_inplace",
            Self::SystemInstaller => "system_installer",
            Self::MacosApp => "macos_app",
            Self::NodePm => "node_pm",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "yezi_portable" => Some(Self::YeziPortable),
            "external_inplace" => Some(Self::ExternalInplace),
            "system_installer" => Some(Self::SystemInstaller),
            "macos_app" => Some(Self::MacosApp),
            "node_pm" => Some(Self::NodePm),
            _ => None,
        }
    }
}

/// 外部包管理器类型（识别后禁止 YeZi 盲目覆写其受管目录或软链）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalPmKind {
    Scoop,
    Homebrew,
    Flatpak,
    Snap,
    Nix,
}

impl ExternalPmKind {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Scoop => "Scoop",
            Self::Homebrew => "Homebrew",
            Self::Flatpak => "Flatpak",
            Self::Snap => "Snap",
            Self::Nix => "Nix",
        }
    }
}
