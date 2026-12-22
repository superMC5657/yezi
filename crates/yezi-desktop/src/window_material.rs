//! 主窗口的系统材质：系统支持时侧栏透出桌面，不支持时窗口保持实色。

/// Mica 的公开接口从 Windows 11 22H2 开始提供。
#[cfg(any(windows, test))]
const MICA_MIN_BUILD: u32 = 22621;

/// 垫在主窗口背后的系统材质。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowMaterial {
    /// 没有可用材质，窗口不透明。
    #[default]
    Opaque,
    /// Windows 11 的 Mica。
    Mica,
    /// macOS 的毛玻璃。
    Vibrancy,
    /// Linux 合成器提供的背景模糊。
    Blur,
}

impl WindowMaterial {
    /// 当前系统自带的材质。Linux 的模糊取决于合成器和界面框架，由壳层自行探测，这里一律不透明。
    pub fn detect() -> Self {
        #[cfg(windows)]
        return Self::for_windows_build(windows_build());
        #[cfg(target_os = "macos")]
        return Self::Vibrancy;
        #[cfg(not(any(windows, target_os = "macos")))]
        return Self::Opaque;
    }

    #[cfg(any(windows, test))]
    const fn for_windows_build(build: u32) -> Self {
        if build >= MICA_MIN_BUILD {
            Self::Mica
        } else {
            Self::Opaque
        }
    }

    pub const fn is_opaque(self) -> bool {
        matches!(self, Self::Opaque)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Opaque => "opaque",
            Self::Mica => "mica",
            Self::Vibrancy => "vibrancy",
            Self::Blur => "blur",
        }
    }
}

/// 系统内部版本号。`GetVersionEx` 会按清单谎报旧版本，`RtlGetVersion` 不会；读取失败返回 0。
#[cfg(windows)]
fn windows_build() -> u32 {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

    // SAFETY: 全零是该纯数据结构的有效值。
    let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    // SAFETY: `info` 可写，且已按要求填好结构大小。
    if unsafe { RtlGetVersion(&mut info) } == 0 {
        info.dwBuildNumber
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mica_starts_at_windows_11_22h2() {
        for (build, expected) in [
            (0, WindowMaterial::Opaque),
            (19045, WindowMaterial::Opaque),
            (22000, WindowMaterial::Opaque),
            (22621, WindowMaterial::Mica),
            (26100, WindowMaterial::Mica),
        ] {
            assert_eq!(
                WindowMaterial::for_windows_build(build),
                expected,
                "{build}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_real_windows_build() {
        assert!(windows_build() >= 10240);
    }
}
