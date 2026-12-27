use std::collections::HashSet;
use std::sync::LazyLock;

/// 整词边界匹配：`word` 前后必须为字符串起止或分隔符（`-`/`_`/`.`）。
/// 避免子串误命中（如 `win` 命中 `darwin`/`twin`、`mac` 命中 `machine`、`x86` 命中 `x86_64`）。
pub(crate) fn contains_word(name_lower: &str, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = name_lower[start..].find(word) {
        let s = start + pos;
        let e = s + word.len();
        let before_ok = s == 0 || matches!(name_lower.as_bytes()[s - 1], b'-' | b'_' | b'.');
        let after_ok =
            e == name_lower.len() || matches!(name_lower.as_bytes()[e], b'-' | b'_' | b'.');
        if before_ok && after_ok {
            return true;
        }
        start = s + 1;
    }
    false
}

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
    pub fn as_str(self) -> &'static str {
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

/// 识别到的目标 CPU 架构分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetectedArch {
    X86_64,
    Aarch64,
    X86,
    Armv7,
    Armv6,
    Riscv64,
    Ppc64le,
    S390x,
    Loongarch64,
    Mips64,
    Universal,
}

impl DetectedArch {
    pub fn as_str(self) -> &'static str {
        match self {
            DetectedArch::X86_64 => "x86_64",
            DetectedArch::Aarch64 => "aarch64",
            DetectedArch::X86 => "x86",
            DetectedArch::Armv7 => "armv7",
            DetectedArch::Armv6 => "armv6",
            DetectedArch::Riscv64 => "riscv64",
            DetectedArch::Ppc64le => "ppc64le",
            DetectedArch::S390x => "s390x",
            DetectedArch::Loongarch64 => "loongarch64",
            DetectedArch::Mips64 => "mips64",
            DetectedArch::Universal => "universal",
        }
    }

    pub fn parse_exact(s: &str) -> Option<Self> {
        match s {
            "x86_64" => Some(DetectedArch::X86_64),
            "aarch64" => Some(DetectedArch::Aarch64),
            "x86" => Some(DetectedArch::X86),
            "armv7" => Some(DetectedArch::Armv7),
            "armv6" => Some(DetectedArch::Armv6),
            "riscv64" => Some(DetectedArch::Riscv64),
            "ppc64le" => Some(DetectedArch::Ppc64le),
            "s390x" => Some(DetectedArch::S390x),
            "loongarch64" => Some(DetectedArch::Loongarch64),
            "mips64" => Some(DetectedArch::Mips64),
            "universal" => Some(DetectedArch::Universal),
            _ => None,
        }
    }

    pub fn parse_alias(s: &str) -> Option<Self> {
        match s {
            "x64" | "amd64" => Some(DetectedArch::X86_64),
            "arm64" => Some(DetectedArch::Aarch64),
            "i686" | "i386" => Some(DetectedArch::X86),
            other => Self::parse_exact(other),
        }
    }
}

/// OS 判定置信度：用于决定 Stage 2 上下文推理是否可以改写弱默认分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsConfidence {
    /// 强格式锚点（`.exe`/`.msi`/`.dmg`/`.pkg`/`.deb`/`.rpm`/`.AppImage`/`.apk`/`.app.zip`/`.app.tar*`）
    Hard,
    /// 文件名携带显式平台整词（`darwin`/`macos`/`linux`/`windows`/`win`/`freebsd` 等）
    Explicit,
    /// 无显式 OS 词的通用归档默认先验（如裸 `.zip` 先验 Windows，裸 `.tar.*` 先验 Linux）
    WeakDefault,
    /// 未知/非支持格式
    None,
}

/// CPU 架构匹配结果，`explicit` 区分是否从文件名显式识别（显式 `universal` 不可被隐式主架构覆盖）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchMatch {
    pub arch: DetectedArch,
    pub explicit: bool,
}

const ARCH_GROUPS: &[(DetectedArch, &[&str])] = &[
    // 64 位与复合词必须在 32 位 `x86` 之前检查，防止 `x86-64` 误命中 `x86`
    (
        DetectedArch::Aarch64,
        &[
            "arm64",
            "aarch64",
            "arm64v8",
            "arm64-v8a",
            "arm-64",
            "aarch-64",
            "apple-silicon",
            "applesilicon",
            "macsilicon",
            "macarm64",
            "winarm64",
        ],
    ),
    (
        DetectedArch::X86_64,
        &[
            "x86_64", "x86-64", "x64", "amd64", "win64", "winx64", "64-bit", "64bit",
        ],
    ),
    (
        DetectedArch::X86,
        &["x86", "i686", "i386", "ia32", "win32", "32-bit", "32bit"],
    ),
    (
        DetectedArch::Armv7,
        &[
            "armv7",
            "armv7l",
            "armv7hl",
            "armhf",
            "armhfp",
            "arm32v7",
            "armv7a",
            "armeabi-v7a",
            "gnueabihf",
            "musleabihf",
        ],
    ),
    (DetectedArch::Armv6, &["armv6", "armv6l"]),
    (DetectedArch::Riscv64, &["riscv64", "riscv64gc"]),
    (DetectedArch::Ppc64le, &["ppc64le", "ppc64"]),
    (DetectedArch::S390x, &["s390x"]),
    (DetectedArch::Loongarch64, &["loongarch64", "loong64"]),
    (DetectedArch::Mips64, &["mips64", "mips64el"]),
];

/// 按整词边界识别 CPU 架构；未命中时返回 `(DetectedArch::Universal, explicit=false)`。
pub fn detect_arch(name_lower: &str) -> ArchMatch {
    for &(canonical, tokens) in ARCH_GROUPS {
        if tokens.iter().any(|tok| contains_word(name_lower, tok)) {
            return ArchMatch {
                arch: canonical,
                explicit: true,
            };
        }
    }
    if contains_word(name_lower, "universal") {
        return ArchMatch {
            arch: DetectedArch::Universal,
            explicit: true,
        };
    }
    ArchMatch {
        arch: DetectedArch::Universal,
        explicit: false,
    }
}

pub(crate) const NON_DESKTOP_OS_TOKENS: &[&str] = &[
    "freebsd",
    "openbsd",
    "netbsd",
    "dragonfly",
    "solaris",
    "sunos",
    "illumos",
    "dsm",
    "fnos",
    "synology",
    "qnap",
    "ios",
    "tvos",
    "xbox",
    "miyoo",
    "aix",
    "plan9",
    "emscripten",
    "wasm",
    "wasm32",
    "web-extension",
    "web-editor",
    "magisk",
];

pub(crate) const WINDOWS_OS_TOKENS: &[&str] = &[
    "windows", "win64", "win32", "winarm64", "winx64", "win", "msvc", "mingw", "mingw32", "nsis",
];

pub(crate) const MACOS_OS_TOKENS: &[&str] = &[
    "darwin",
    "macos",
    "osx",
    "mac",
    "apple-darwin",
    "apple-silicon",
    "applesilicon",
    "macsilicon",
    "macarm64",
    "macx86",
    "mac64intel",
    "mac64arm",
];

pub(crate) const LINUX_OS_TOKENS: &[&str] = &[
    "linux",
    "musllinux",
    "manylinux",
    "gnu",
    "musl",
    "glibc",
    "gnueabihf",
    "musleabi",
    "musleabihf",
];

const BARE_BINARY_EXTRA_TOKENS: &[&str] = &["universal", "unix", "arm"];

fn bare_binary_platform_tokens() -> impl Iterator<Item = &'static str> {
    ARCH_GROUPS
        .iter()
        .flat_map(|(_, toks)| toks.iter().copied())
        .chain(MACOS_OS_TOKENS.iter().copied())
        .chain(LINUX_OS_TOKENS.iter().copied())
        .chain(BARE_BINARY_EXTRA_TOKENS.iter().copied())
}

/// 判断单段 token 是否属于 Unix 裸二进制文件名允许的平台/架构词表（源自 `vocab` SSOT）。
pub(crate) fn is_bare_binary_platform_token(tok: &str) -> bool {
    bare_binary_platform_tokens().any(|t| t == tok)
}

/// 判断点号后缀 `tail` 是否命中 Unix 裸二进制平台/架构词表（避免 `app-linux-x86_64` 的末段被当成未知扩展名）。
pub(crate) fn tail_has_bare_binary_platform_token(tail: &str) -> bool {
    bare_binary_platform_tokens().any(|tok| tok == tail || contains_word(tail, tok))
}

/// 从小写文件名中按整词边界提取显式平台。
/// Windows 优先于 GNU 运行时标记，Linux-Android 三元组属于 Android。
pub fn detect_explicit_os(name_lower: &str) -> Option<DetectedOs> {
    static VERSIONED_MAC: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?:^|[-_.])macos[0-9]{1,2}(?:$|[-_.])").unwrap());
    if NON_DESKTOP_OS_TOKENS
        .iter()
        .any(|t| contains_word(name_lower, t))
    {
        return Some(DetectedOs::NonDesktop);
    }
    if WINDOWS_OS_TOKENS
        .iter()
        .any(|t| contains_word(name_lower, t))
    {
        return Some(DetectedOs::Windows);
    }
    if MACOS_OS_TOKENS.iter().any(|t| contains_word(name_lower, t))
        || VERSIONED_MAC.is_match(name_lower)
    {
        return Some(DetectedOs::MacOS);
    }
    if contains_word(name_lower, "linux-android") {
        return Some(DetectedOs::Android);
    }
    if LINUX_OS_TOKENS.iter().any(|t| contains_word(name_lower, t)) {
        return Some(DetectedOs::Linux);
    }
    if contains_word(name_lower, "android") {
        return Some(DetectedOs::Android);
    }
    None
}

/// 发行版名称可用来判定压缩包的平台，但不能截断产品名或让无扩展名文件成为可执行程序。
pub(crate) fn archive_os(stem: &str) -> Option<DetectedOs> {
    detect_explicit_os(stem).or_else(|| {
        ["ubuntu", "debian", "fedora", "appimage"]
            .iter()
            .any(|word| contains_word(stem, word))
            .then_some(DetectedOs::Linux)
    })
}

/// Intel 在 Windows 包名中可能指显卡，ARM 在 Linux 上也可能指 32 位处理器。
pub(crate) fn target_arch(stem: &str, os: DetectedOs) -> ArchMatch {
    let found = detect_arch(stem);
    if found.explicit {
        return found;
    }
    let has = |tokens: &[&str]| tokens.iter().any(|t| contains_word(stem, t));
    let arch = match os {
        DetectedOs::MacOS if has(&["intel", "mac64intel", "macx86"]) => DetectedArch::X86_64,
        DetectedOs::MacOS
            if has(&["arm", "mac64arm", "silicon", "m1"]) || stem.ends_with("-apple") =>
        {
            DetectedArch::Aarch64
        }
        DetectedOs::Windows if stem.ends_with("setuparm64") => DetectedArch::Aarch64,
        DetectedOs::Windows if stem.ends_with("setup32") => DetectedArch::X86,
        DetectedOs::Windows if stem.ends_with("setup64") || stem.ends_with("setupx64") => {
            DetectedArch::X86_64
        }
        _ => return found,
    };
    ArchMatch {
        arch,
        explicit: true,
    }
}

const COMPOUND_EXTENSIONS: &[&str] = &[
    ".app.tar.gz",
    ".app.tar.xz",
    ".app.tgz",
    ".app.tar",
    ".app.zip",
    ".tar.gz",
    ".tar.xz",
    ".tar.bz2",
    ".tar.zst",
];

const SINGLE_EXTENSIONS: &[&str] = &[
    ".appimage",
    ".flatpak",
    ".pacman",
    ".appxbundle",
    ".appx",
    ".msixbundle",
    ".msix",
    ".dmg",
    ".pkg",
    ".exe",
    ".msi",
    ".deb",
    ".rpm",
    ".apk",
    ".zip",
    ".tgz",
    ".tar",
    ".7z",
    ".rar",
    ".spk",
    ".fpk",
    ".gz",
];

/// 剥离小写文件名的扩展名（优先匹配复合后缀 `.app.tar.gz` / `.tar.gz`），返回 `(stem, ext)`。
pub fn strip_asset_extension(name_lower: &str) -> (&str, &str) {
    for &ext in COMPOUND_EXTENSIONS {
        if let Some(stem) = name_lower.strip_suffix(ext) {
            return (stem, ext);
        }
    }
    for &ext in SINGLE_EXTENSIONS {
        if let Some(stem) = name_lower.strip_suffix(ext) {
            return (stem, ext);
        }
    }
    (name_lower, "")
}

/// 将 stem 中的版本号与架构词归一化剔除，产出用于跨后缀/同族聚类匹配的模板键。
pub fn normalize_template_key(stem_lower: &str) -> String {
    let pre = stem_lower
        .replace("x86-64", "-")
        .replace("arm-64", "-")
        .replace("aarch-64", "-")
        .replace("64-bit", "-")
        .replace("32-bit", "-")
        .replace("apple-silicon", "-")
        .replace("arm64-v8a", "-")
        .replace("armeabi-v7a", "-");

    static ARCH_SET: LazyLock<HashSet<&str>> = LazyLock::new(|| {
        ARCH_GROUPS
            .iter()
            .flat_map(|(_, toks)| toks.iter().copied())
            .chain(std::iter::once("universal"))
            .collect()
    });

    let kept: Vec<&str> = pre
        .split(['-', '_', '.', ' '])
        .filter(|t| !t.is_empty())
        .filter(|t| !ARCH_SET.contains(t))
        .filter(|t| !is_version_like_token(t))
        .collect();

    if kept.is_empty() {
        stem_lower.to_string()
    } else {
        kept.join("-")
    }
}

fn is_version_like_token(tok: &str) -> bool {
    let body = tok.strip_prefix('v').unwrap_or(tok);
    if !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    // 预发布分段：rc1 / beta2 / alpha1 / dev0
    for prefix in ["rc", "beta", "alpha", "dev", "pre"] {
        if let Some(rest) = body.strip_prefix(prefix) {
            if rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

const COMPANION_PHRASES: &[&str] = &[
    "remote-server",
    "native-host",
    "sandbox-setup",
    "sandbox-service",
    "helper",
    "daemon",
    "agent",
    "cli",
    "symbols",
    "debug",
    "pdb",
    "sdk",
    "headless",
    "updater",
];

pub(crate) fn companion_roles() -> impl Iterator<Item = &'static str> {
    COMPANION_PHRASES.iter().copied()
}

/// 判断资产是否为配套工具/子组件（例如 `zed-remote-server-*`、`LocalSend-CLI-*`）。
/// 若仓库名自身已包含该词（如某个专门的 CLI 工具仓），则不视为配套组件。
pub fn is_companion_asset(name_lower: &str, repo_lower: &str) -> bool {
    let name = name_lower.replace('_', "-");
    let repo = repo_lower.replace('_', "-");
    for tok in companion_roles() {
        if contains_word(&name, tok) && (repo_lower.is_empty() || !contains_word(&repo, tok)) {
            return true;
        }
    }
    false
}

const HEAVY_OR_ALT_VARIANTS: &[&str] = &["fixed_webview2", "fixed-webview2", "standalone-webview2"];

/// 判断资产是否属于同平台内的重量级/替代运行时变体（如离线 WebView2 完整包），
/// 在同 OS + Arch + Kind 下做轻量次序降权，使标准构建排在前面。
pub fn is_heavy_or_alt_variant(name_lower: &str) -> bool {
    HEAVY_OR_ALT_VARIANTS
        .iter()
        .any(|tok| contains_word(name_lower, tok))
}

/// Traditional AppX and MSIX share the Windows package deployment contract.
pub(crate) fn is_windows_app_package(lowercase_name: &str) -> bool {
    [".msix", ".msixbundle", ".appx", ".appxbundle"]
        .iter()
        .any(|suffix| lowercase_name.ends_with(suffix))
}
