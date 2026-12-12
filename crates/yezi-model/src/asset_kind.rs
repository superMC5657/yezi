//! Release 构建资产形态枚举（跨平台通用，供资产解析、桌面安装器与移动端下载共用）。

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

    /// 由系统安装程序 / 包管理器落盘、更新须重新调起外部安装器的形态（`.dmg` 走 `.app` 包替换，不在此列）。
    pub fn is_system_package(&self) -> bool {
        matches!(
            self,
            AssetKind::Msi | AssetKind::SetupExe | AssetKind::Pkg | AssetKind::Deb | AssetKind::Rpm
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
