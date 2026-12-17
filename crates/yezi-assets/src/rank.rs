use super::vocab::{self, DetectedArch, DetectedOs};
use yezi_model::models::ReleaseAsset;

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
pub const SCORE_ASSET_KIND_TERTIARY: i32 = 12;
pub const SCORE_ASSET_KIND_PORTABLE: i32 = 10;
pub const SCORE_ASSET_KIND_TARBALL: i32 = 5;
pub const SCORE_ASSET_KIND_PORTABLE_BINARY: i32 = 3;

/// 单文件便携二进制清洗后的文件名与仓库名一致时的加成；只用于同平台候选间打破平局，
/// 须小于 `SCORE_ASSET_KIND_TARBALL - SCORE_ASSET_KIND_PORTABLE_BINARY`，不改变 kind 排序。
pub const SCORE_ASSET_NAME_MATCHES_REPO: i32 = 1;

/// 配套子组件（`remote-server` / `native-host` / `cli` 等）降权，确保主程序排在前面。
pub const PENALTY_ASSET_COMPANION: i32 = -8;

/// 同系统同架构同类型下的替代/重量级变体（`fixed_webview2` / `musl`）轻量次序降权。
pub const PENALTY_ASSET_ALT_VARIANT: i32 = -2;

/// 目标宿主平台与 CPU 架构（支持编译期默认宿主及测试注入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetHost {
    pub os: DetectedOs,
    pub arch: DetectedArch,
}

impl TargetHost {
    pub const fn new(os: DetectedOs, arch: DetectedArch) -> Self {
        Self { os, arch }
    }

    pub fn current() -> Self {
        Self {
            os: current_target_os_enum(),
            arch: current_target_arch_enum(),
        }
    }
}

fn current_target_os_enum() -> DetectedOs {
    #[cfg(target_os = "windows")]
    {
        DetectedOs::Windows
    }
    #[cfg(target_os = "macos")]
    {
        DetectedOs::MacOS
    }
    #[cfg(target_os = "linux")]
    {
        DetectedOs::Linux
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        DetectedOs::Unknown
    }
}

fn current_target_arch_enum() -> DetectedArch {
    #[cfg(target_arch = "x86_64")]
    {
        DetectedArch::X86_64
    }
    #[cfg(target_arch = "aarch64")]
    {
        DetectedArch::Aarch64
    }
    #[cfg(target_arch = "x86")]
    {
        DetectedArch::X86
    }
    #[cfg(target_arch = "arm")]
    {
        DetectedArch::Armv7
    }
    #[cfg(target_arch = "riscv64")]
    {
        DetectedArch::Riscv64
    }
    #[cfg(target_arch = "powerpc64")]
    {
        DetectedArch::Ppc64le
    }
    #[cfg(target_arch = "s390x")]
    {
        DetectedArch::S390x
    }
    #[cfg(target_arch = "loongarch64")]
    {
        DetectedArch::Loongarch64
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "x86",
        target_arch = "arm",
        target_arch = "riscv64",
        target_arch = "powerpc64",
        target_arch = "s390x",
        target_arch = "loongarch64"
    )))]
    {
        DetectedArch::Universal
    }
}

/// 获取当前系统平台标识字符串（windows / macos / linux / all）。
pub fn current_target_os() -> &'static str {
    current_target_os_enum().as_str()
}

/// 获取当前 CPU 架构标识字符串。
pub fn current_target_arch() -> &'static str {
    current_target_arch_enum().as_str()
}

/// 根据指定目标宿主与 CPU 架构为资产计算适配匹配度打分。
pub fn score_asset_for_host(a: &ReleaseAsset, host: TargetHost) -> i32 {
    let mut score: i32 = 0;
    let asset_os = DetectedOs::parse_exact(&a.os);
    if asset_os == Some(host.os) {
        score += SCORE_ASSET_OS_MATCH;
    } else if asset_os == Some(DetectedOs::Unknown) {
        score += SCORE_ASSET_OS_ALL;
    } else {
        score += PENALTY_ASSET_OS_MISMATCH;
    }

    let asset_arch = DetectedArch::parse_exact(&a.arch);
    if asset_arch == Some(host.arch) {
        score += SCORE_ASSET_ARCH_MATCH;
    } else if asset_arch == Some(DetectedArch::Universal) {
        score += SCORE_ASSET_ARCH_UNIVERSAL;
    } else if host.arch == DetectedArch::X86_64 && asset_arch == Some(DetectedArch::X86) {
        score += SCORE_ASSET_ARCH_COMPAT_X86;
    } else {
        score += PENALTY_ASSET_ARCH_MISMATCH;
    }

    match (host.os, a.kind.as_str()) {
        (DetectedOs::Windows, "msi") => score += SCORE_ASSET_KIND_PRIMARY,
        (DetectedOs::Windows, "setup_exe") => score += SCORE_ASSET_KIND_SECONDARY,
        (DetectedOs::MacOS, "dmg") => score += SCORE_ASSET_KIND_PRIMARY,
        (DetectedOs::MacOS, "pkg") => score += SCORE_ASSET_KIND_SECONDARY,
        (DetectedOs::Linux, "appimage") => score += SCORE_ASSET_KIND_PRIMARY,
        (DetectedOs::Linux, "deb") => score += SCORE_ASSET_KIND_SECONDARY,
        (DetectedOs::Linux, "rpm") => score += SCORE_ASSET_KIND_TERTIARY,
        (_, "portable_zip") => score += SCORE_ASSET_KIND_PORTABLE,
        (_, "portable_tarball") => score += SCORE_ASSET_KIND_TARBALL,
        (_, "portable_binary") => score += SCORE_ASSET_KIND_PORTABLE_BINARY,
        _ => {}
    }

    score
}

/// 根据当前编译期宿主系统平台与 CPU 架构为资产计算适配匹配度打分。
pub fn score_asset(a: &ReleaseAsset) -> i32 {
    score_asset_for_host(a, TargetHost::current())
}

fn alnum_lower(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// 在 [`score_asset_for_host`] 基础上结合 `repo` 名、配套组件惩罚与替代变体轻量降权。
pub fn score_asset_for_repo_and_host(a: &ReleaseAsset, repo: &str, host: TargetHost) -> i32 {
    let mut score = score_asset_for_host(a, host);
    let repo_key = alnum_lower(repo);
    if a.kind == "portable_binary"
        && !repo_key.is_empty()
        && alnum_lower(&yezi_model::path_utils::clean_portable_binary_name(&a.name)) == repo_key
    {
        score += SCORE_ASSET_NAME_MATCHES_REPO;
    }

    let name_lower = a.name.to_lowercase();
    let repo_lower = repo.to_lowercase();
    if vocab::is_companion_asset(&name_lower, &repo_lower) {
        score += PENALTY_ASSET_COMPANION;
    }
    if vocab::is_heavy_or_alt_variant(&name_lower) {
        score += PENALTY_ASSET_ALT_VARIANT;
    }

    score
}

/// 在 [`score_asset`] 基础上，按 `repo` 名在同分资产间优先主程序并降权配套组件与替代变体。
pub fn score_asset_for_repo(a: &ReleaseAsset, repo: &str) -> i32 {
    score_asset_for_repo_and_host(a, repo, TargetHost::current())
}

/// 按指定目标宿主选出最优可安装资产；OS 无匹配时 fail-closed 返回 `None`。
pub fn select_best_asset_for_repo_and_host<'a>(
    assets: &'a [ReleaseAsset],
    repo: &str,
    host: TargetHost,
) -> Option<&'a ReleaseAsset> {
    let os_matches: Vec<&ReleaseAsset> = assets
        .iter()
        .filter(|a| a.kind != "other")
        .filter(|a| {
            matches!(
                DetectedOs::parse_exact(&a.os),
                Some(os) if os == host.os || os == DetectedOs::Unknown
            )
        })
        .collect();

    if os_matches.is_empty() {
        return None;
    }

    // max_by_key 在同分时取最后一个；对配套/同名测试保持既有稳定性。
    os_matches
        .into_iter()
        .max_by_key(|a| score_asset_for_repo_and_host(a, repo, host))
}

/// 把 [`select_best_asset_for_repo_and_host`] 的选择结果写入 `recommended`（至多一个为 `true`）。
pub fn mark_recommended_asset_for_host(
    releases: &mut [ReleaseAsset],
    repo: &str,
    host: TargetHost,
) {
    let best = select_best_asset_for_repo_and_host(releases, repo, host).map(|a| a.name.clone());
    for r in releases.iter_mut() {
        r.recommended = best.as_deref() == Some(r.name.as_str());
    }
}

/// 把 [`select_best_asset_for_repo`] 的选择结果写入 `recommended`（至多一个为 `true`）。
pub fn mark_recommended_asset(releases: &mut [ReleaseAsset], repo: &str) {
    mark_recommended_asset_for_host(releases, repo, TargetHost::current());
}

/// 按指定宿主相关度降序排列资产并写入 `recommended`。
pub fn sort_assets_for_host(releases: &mut [ReleaseAsset], repo: &str, host: TargetHost) {
    releases.sort_by(|a, b| {
        score_asset_for_repo_and_host(b, repo, host)
            .cmp(&score_asset_for_repo_and_host(a, repo, host))
            .then_with(|| a.name.cmp(&b.name))
    });
    mark_recommended_asset_for_host(releases, repo, host);
}

/// 根据当前系统平台（Windows / macOS / Linux）与 CPU 架构智能择取最优安装包资产。
pub fn select_best_asset(assets: &[ReleaseAsset]) -> Option<&ReleaseAsset> {
    select_best_asset_for_repo(assets, "")
}

/// 同 [`select_best_asset`]，并按 `repo` 名在同分候选间优先主程序。
pub fn select_best_asset_for_repo<'a>(
    assets: &'a [ReleaseAsset],
    repo: &str,
) -> Option<&'a ReleaseAsset> {
    select_best_asset_for_repo_and_host(assets, repo, TargetHost::current())
}
