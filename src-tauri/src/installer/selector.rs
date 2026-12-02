use super::{contains_word, AssetKind};

const UNIX_OS_HINTS: &[(&str, &str)] = &[
    ("darwin", "macos"),
    ("macos", "macos"),
    ("osx", "macos"),
    ("mac", "macos"),
    ("linux", "linux"),
];

const NON_BINARY_BARE_NAMES: &[&str] = &[
    "readme",
    "license",
    "licence",
    "copying",
    "changelog",
    "changes",
    "authors",
    "contributors",
    "notice",
    "makefile",
    "dockerfile",
    "rakefile",
    "gemfile",
    "procfile",
];

const BARE_BINARY_PLATFORM_TOKENS: &[&str] = &[
    "linux",
    "darwin",
    "macos",
    "osx",
    "mac",
    "unix",
    "x86_64",
    "x64",
    "amd64",
    "x86",
    "i686",
    "i386",
    "ia32",
    "arm64",
    "aarch64",
    "armv7",
    "armv7l",
    "armhf",
    "arm",
    "riscv64",
    "s390x",
    "ppc64le",
    "universal",
    "gnu",
    "musl",
    "gnueabihf",
    "musleabi",
    "musleabihf",
];

fn detect_unix_os(name_lower: &str) -> Option<&'static str> {
    UNIX_OS_HINTS
        .iter()
        .find_map(|(hint, os)| contains_word(name_lower, hint).then_some(*os))
}

fn has_trailing_file_extension(name_lower: &str) -> bool {
    let Some(dot_pos) = name_lower.rfind('.') else {
        return false;
    };
    let tail = &name_lower[dot_pos + 1..];
    if tail.is_empty() {
        return true;
    }
    if tail.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if BARE_BINARY_PLATFORM_TOKENS
        .iter()
        .any(|tok| *tok == tail || contains_word(tail, tok))
    {
        return false;
    }
    true
}

/// 平台后缀里允许夹带的修饰词（`x86_64-unknown-linux-gnu`、`linux-static`）。
const BARE_BINARY_SUFFIX_FILLERS: &[&str] = &["unknown", "pc", "apple", "static", "glibc"];

fn is_bare_binary_suffix_token(tok: &str) -> bool {
    if BARE_BINARY_PLATFORM_TOKENS.contains(&tok) || BARE_BINARY_SUFFIX_FILLERS.contains(&tok) {
        return true;
    }
    // 版本片段：`v1`、`2`、`0`（`v1.2.3` 按 `.` 切开后）
    let digits = tok.strip_prefix('v').unwrap_or(tok);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// 程序名之后必须只剩平台 / 架构 / libc / 版本词，如 `herdr-linux-x86_64`。
/// 平台词之后还跟着其他词的（`app-linux-cli`、`tool-linux-helper`）多半是同一发布里的配套
/// 工具而非主程序，不当作可安装的便携二进制。
fn has_only_platform_suffix(name_lower: &str) -> bool {
    let tokens: Vec<&str> = name_lower
        .split(['-', '_', '.'])
        .filter(|t| !t.is_empty())
        .collect();
    let Some(first_platform) = tokens
        .iter()
        .position(|t| BARE_BINARY_PLATFORM_TOKENS.contains(t))
    else {
        return false;
    };
    first_platform > 0
        && tokens[first_platform..]
            .iter()
            .all(|t| is_bare_binary_suffix_token(t))
}

/// 识别无扩展名的 Unix 单文件便携二进制（如 `herdr-linux-aarch64`、`herdr-macos-x86_64`）。
/// 要求不带真实文件后缀（允许版本号与分隔点）、非文档/校验文件名，整词命中明确的 Unix OS，
/// 且程序名之后只剩平台后缀。
fn classify_bare_binary(
    name_lower: &str,
    arch: &'static str,
) -> Option<(AssetKind, &'static str, &'static str)> {
    let trimmed = name_lower.trim();
    if trimmed.is_empty() || trimmed.starts_with('.') {
        return None;
    }
    if NON_BINARY_BARE_NAMES
        .iter()
        .any(|doc| contains_word(trimmed, doc))
        || trimmed.contains("checksum")
        || trimmed.contains("sha256")
        || trimmed.contains("sha512")
        || trimmed.contains("sha1")
        || trimmed.contains("md5")
    {
        return None;
    }
    if has_trailing_file_extension(trimmed) || !has_only_platform_suffix(trimmed) {
        return None;
    }
    let os = detect_unix_os(trimmed)?;
    Some((AssetKind::PortableBinary, os, arch))
}

pub fn classify_asset(filename: &str) -> (AssetKind, &'static str, &'static str) {
    let name_lower = filename.to_lowercase();
    let n = name_lower.as_str();

    let arch = if contains_word(n, "arm64") || contains_word(n, "aarch64") {
        "aarch64"
    } else if contains_word(n, "x86_64")
        || contains_word(n, "x64")
        || contains_word(n, "amd64")
        || contains_word(n, "win64")
    {
        "x86_64"
    } else if contains_word(n, "x86")
        || contains_word(n, "i686")
        || contains_word(n, "i386")
        || contains_word(n, "win32")
        || contains_word(n, "ia32")
    {
        "x86"
    } else {
        "universal"
    };

    if name_lower.ends_with(".msi") {
        (AssetKind::Msi, "windows", arch)
    } else if name_lower.ends_with(".exe") {
        (AssetKind::SetupExe, "windows", arch)
    } else if name_lower.ends_with(".deb") {
        (AssetKind::Deb, "linux", arch)
    } else if name_lower.ends_with(".rpm") {
        (AssetKind::Rpm, "linux", arch)
    } else if name_lower.ends_with(".appimage") {
        (AssetKind::AppImage, "linux", arch)
    } else if name_lower.ends_with(".dmg") {
        (AssetKind::Dmg, "macos", arch)
    } else if name_lower.ends_with(".pkg") {
        (AssetKind::Pkg, "macos", arch)
    } else if name_lower.ends_with(".apk") {
        (AssetKind::Apk, "android", "arm64-v8a")
    } else if name_lower.ends_with(".zip") {
        let zip_os = if contains_word(n, "darwin")
            || contains_word(n, "macos")
            || contains_word(n, "osx")
            || contains_word(n, "mac")
            || name_lower.ends_with(".app.zip")
        {
            "macos"
        } else if contains_word(n, "linux") {
            "linux"
        } else {
            "windows"
        };
        (AssetKind::PortableZip, zip_os, arch)
    } else if name_lower.ends_with(".7z") {
        // 移除 `.7z` 文件的便携版识别声明 —— 解压器仅支持
        // `zip::ZipArchive`，因此 `.7z` 按照下文 `.tar.gz` 的既有惯例归类为 Other（不支持）。不额外引入 7z 依赖。
        (AssetKind::Other, "all", "universal")
    } else if name_lower.ends_with(".tar.bz2") {
        // executor 仅支持 gzip/xz/plain（无 bzip2 依赖），`.tar.bz2` 必败，
        // 与 `.7z` 一致归类为 Other（不可装），不引入新依赖。
        (AssetKind::Other, "all", "universal")
    } else if name_lower.ends_with(".tar.gz")
        || name_lower.ends_with(".tar.xz")
        || name_lower.ends_with(".tgz")
        || name_lower.ends_with(".tar")
    {
        let tar_os = if contains_word(n, "darwin")
            || contains_word(n, "macos")
            || contains_word(n, "osx")
            || contains_word(n, "mac")
            || crate::github::detail_assets::is_app_bundle_tarball(n)
        {
            "macos"
        } else if contains_word(n, "windows")
            || contains_word(n, "win64")
            || contains_word(n, "win32")
            || contains_word(n, "win")
        {
            "windows"
        } else {
            "linux"
        };
        (AssetKind::PortableTarball, tar_os, arch)
    } else if let Some(bare) = classify_bare_binary(n, arch) {
        bare
    } else {
        (AssetKind::Other, "all", "universal")
    }
}

/// 资产评分权重常量
pub const SCORE_ASSET_OS_MATCH: i32 = 100;
pub const SCORE_ASSET_OS_ALL: i32 = 30;
pub const PENALTY_ASSET_OS_MISMATCH: i32 = -100;

pub const SCORE_ASSET_ARCH_MATCH: i32 = 50;
pub const SCORE_ASSET_ARCH_UNIVERSAL: i32 = 25;
pub const SCORE_ASSET_ARCH_COMPAT_X86: i32 = 10;
pub const PENALTY_ASSET_ARCH_MISMATCH: i32 = -50;

pub const SCORE_ASSET_KIND_PRIMARY: i32 = 20;
pub const SCORE_ASSET_KIND_SECONDARY: i32 = 15;
#[cfg(any(target_os = "linux", test))]
pub const SCORE_ASSET_KIND_TERTIARY: i32 = 12;
pub const SCORE_ASSET_KIND_PORTABLE: i32 = 10;
pub const SCORE_ASSET_KIND_TARBALL: i32 = 5;
pub const SCORE_ASSET_KIND_PORTABLE_BINARY: i32 = 3;
/// 单文件便携二进制清洗后的文件名与仓库名一致时的加成；只用于同平台候选间打破平局，
/// 须小于 `SCORE_ASSET_KIND_TARBALL - SCORE_ASSET_KIND_PORTABLE_BINARY`，不改变 kind 排序。
pub const SCORE_ASSET_NAME_MATCHES_REPO: i32 = 1;

/// 获取当前系统平台标识字符串（windows / macos / linux / all）。
pub fn current_target_os() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "linux")]
    {
        "linux"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        "all"
    }
}

/// 获取当前 CPU 架构标识字符串（x86_64 / aarch64 / universal）。
pub fn current_target_arch() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        "x86_64"
    }
    #[cfg(target_arch = "aarch64")]
    {
        "aarch64"
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        "universal"
    }
}

/// 根据当前系统平台与 CPU 架构为资产计算适配匹配度打分
pub fn score_asset(a: &crate::models::ReleaseAsset) -> i32 {
    let target_os = current_target_os();
    let target_arch = current_target_arch();

    let mut score: i32 = 0;
    if a.os == target_os {
        score += SCORE_ASSET_OS_MATCH;
    } else if a.os == "all" {
        score += SCORE_ASSET_OS_ALL;
    } else {
        score += PENALTY_ASSET_OS_MISMATCH;
    }

    if a.arch == target_arch {
        score += SCORE_ASSET_ARCH_MATCH;
    } else if a.arch == "universal" {
        score += SCORE_ASSET_ARCH_UNIVERSAL;
    } else if target_arch == "x86_64" && a.arch == "x86" {
        score += SCORE_ASSET_ARCH_COMPAT_X86;
    } else {
        score += PENALTY_ASSET_ARCH_MISMATCH;
    }

    // kind 加成为单处 `kind.as_str()` 映射（各目标 OS 的 primary/secondary
    // arm 经 cfg 门控；平台不支持 kind 落默认 arm）。
    match a.kind.as_str() {
        #[cfg(target_os = "windows")]
        "msi" => score += SCORE_ASSET_KIND_PRIMARY,
        #[cfg(target_os = "windows")]
        "setup_exe" => score += SCORE_ASSET_KIND_SECONDARY,
        #[cfg(target_os = "macos")]
        "dmg" => score += SCORE_ASSET_KIND_PRIMARY,
        #[cfg(target_os = "macos")]
        "pkg" => score += SCORE_ASSET_KIND_SECONDARY,
        #[cfg(target_os = "linux")]
        "appimage" => score += SCORE_ASSET_KIND_PRIMARY,
        #[cfg(target_os = "linux")]
        "deb" => score += SCORE_ASSET_KIND_SECONDARY,
        #[cfg(target_os = "linux")]
        "rpm" => score += SCORE_ASSET_KIND_TERTIARY,
        "portable_zip" => score += SCORE_ASSET_KIND_PORTABLE,
        "portable_tarball" => score += SCORE_ASSET_KIND_TARBALL,
        "portable_binary" => score += SCORE_ASSET_KIND_PORTABLE_BINARY,
        _ => {}
    }

    score
}

fn alnum_lower(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// 在 [`score_asset`] 基础上，让「清洗后文件名 == 仓库名」的单文件便携二进制胜过同一发布里的配套工具
/// （如 `cosign-linux-amd64` 对 `gitsign-linux-amd64`）。`repo` 为空时等同 `score_asset`。
pub fn score_asset_for_repo(a: &crate::models::ReleaseAsset, repo: &str) -> i32 {
    let mut score = score_asset(a);
    let repo_key = alnum_lower(repo);
    if a.kind == "portable_binary"
        && !repo_key.is_empty()
        && alnum_lower(&super::executor::portable::clean_portable_binary_name(
            &a.name,
        )) == repo_key
    {
        score += SCORE_ASSET_NAME_MATCHES_REPO;
    }
    score
}

/// 把 [`select_best_asset_for_repo`] 的选择结果写入 `recommended`（至多一个为 `true`），
/// 供前端在同分资产间复用后端的判断。
pub fn mark_recommended_asset(releases: &mut [crate::models::ReleaseAsset], repo: &str) {
    let best = select_best_asset_for_repo(releases, repo).map(|a| a.name.clone());
    for r in releases.iter_mut() {
        r.recommended = best.as_deref() == Some(r.name.as_str());
    }
}

/// 根据当前系统平台（Windows / macOS / Linux）与 CPU 架构（x86_64 / aarch64）智能择取最优安装包资产
pub fn select_best_asset(
    assets: &[crate::models::ReleaseAsset],
) -> Option<&crate::models::ReleaseAsset> {
    select_best_asset_for_repo(assets, "")
}

/// 同 [`select_best_asset`]，并按 `repo` 名在同分的单文件便携二进制间优先主程序。
pub fn select_best_asset_for_repo<'a>(
    assets: &'a [crate::models::ReleaseAsset],
    repo: &str,
) -> Option<&'a crate::models::ReleaseAsset> {
    #[cfg(target_os = "windows")]
    let target_os = "windows";
    #[cfg(target_os = "macos")]
    let target_os = "macos";
    #[cfg(target_os = "linux")]
    let target_os = "linux";
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    let target_os = "all";

    let os_matches: Vec<&crate::models::ReleaseAsset> = assets
        .iter()
        .filter(|a| a.os == target_os || a.os == "all")
        .collect();

    // 故障阻断：产物非空但操作系统匹配结果为空时返回 None ——
    // 绝不可跨系统回退选择产物。
    if os_matches.is_empty() {
        return None;
    }

    os_matches
        .iter()
        .max_by_key(|a| score_asset_for_repo(a, repo))
        .copied()
}
