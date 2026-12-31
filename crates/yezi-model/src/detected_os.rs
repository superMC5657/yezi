/// 识别到的目标操作系统分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetectedOs {
    Windows,
    MacOS,
    Linux,
    Android,
    NonDesktop,
    Unknown,
}

impl DetectedOs {
    /// 编译目标的系统分类，桌面兼容架构由运行时另行探测。
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            DetectedOs::Windows
        } else if cfg!(target_os = "macos") {
            DetectedOs::MacOS
        } else if cfg!(target_os = "linux") {
            DetectedOs::Linux
        } else if cfg!(target_os = "android") {
            DetectedOs::Android
        } else {
            DetectedOs::Unknown
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            DetectedOs::Windows => "windows",
            DetectedOs::MacOS => "macos",
            DetectedOs::Linux => "linux",
            DetectedOs::Android => "android",
            DetectedOs::NonDesktop => "other",
            DetectedOs::Unknown => "all",
        }
    }

    pub fn parse_exact(s: &str) -> Option<Self> {
        match s {
            "windows" => Some(DetectedOs::Windows),
            "macos" => Some(DetectedOs::MacOS),
            "linux" => Some(DetectedOs::Linux),
            "android" => Some(DetectedOs::Android),
            "other" => Some(DetectedOs::NonDesktop),
            "all" => Some(DetectedOs::Unknown),
            _ => None,
        }
    }

    pub fn is_desktop(self) -> bool {
        matches!(
            self,
            DetectedOs::Windows | DetectedOs::MacOS | DetectedOs::Linux
        )
    }
}
