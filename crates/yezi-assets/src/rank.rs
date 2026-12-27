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

/// 同系统同架构同类型下的替代/重量级变体（如 `fixed_webview2`）轻量次序降权。
pub const PENALTY_ASSET_ALT_VARIANT: i32 = -2;

/// 目标宿主平台与 CPU 架构（支持编译期默认宿主及测试注入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetHost {
    pub os: DetectedOs,
    pub arch: DetectedArch,
    guest_x86: bool,
    guest_x64: bool,
}

impl TargetHost {
    pub const fn new(os: DetectedOs, arch: DetectedArch) -> Self {
        Self {
            os,
            arch,
            guest_x86: false,
            guest_x64: false,
        }
    }

    /// These are confirmed user-mode execution facts, not guesses from the host CPU.
    pub fn with_confirmed_guest(mut self, guest: DetectedArch) -> Self {
        match (self.os, self.arch, guest) {
            (
                DetectedOs::Windows,
                DetectedArch::X86_64 | DetectedArch::Aarch64,
                DetectedArch::X86,
            ) => self.guest_x86 = true,
            (
                DetectedOs::Windows | DetectedOs::MacOS,
                DetectedArch::Aarch64,
                DetectedArch::X86_64,
            ) => self.guest_x64 = true,
            _ => {}
        }
        self
    }
    pub fn supports_guest(self, arch: DetectedArch) -> bool {
        match arch {
            DetectedArch::X86 => self.guest_x86,
            DetectedArch::X86_64 => self.guest_x64,
            _ => false,
        }
    }
    /// Compile-time process target only; desktop callers inject observed guest abilities.
    pub const fn current() -> Self {
        Self::new(current_target_os_enum(), current_target_arch_enum())
    }
}

const fn current_target_os_enum() -> DetectedOs {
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

const fn current_target_arch_enum() -> DetectedArch {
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
    TargetHost::current().arch.as_str()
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
        // Legacy cache uses "universal" also for unspecified architecture.
        // Rank an explicitly universal distribution above an unlabeled one.
        let name = a.name.to_ascii_lowercase();
        if ["universal", "universal2", "noarch", "all"]
            .iter()
            .any(|word| vocab::contains_word(&name, word))
        {
            score += SCORE_ASSET_ARCH_UNIVERSAL;
        }
    } else if asset_arch.is_some_and(|arch| host.supports_guest(arch)) {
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

/// A preference for similarly packaged builds, never proof that an ELF payload runs.
/// A dynamically linked YeZi process is evidence for its own runtime. Static
/// builds and foreign OS/CPU previews cannot make that claim.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinuxRuntime {
    Glibc,
    Musl,
}
impl LinuxRuntime {
    pub(crate) fn executing(host: TargetHost) -> Option<Self> {
        if host.os != DetectedOs::Linux
            || host != TargetHost::current()
            || cfg!(target_feature = "crt-static")
        {
            return None;
        }
        if cfg!(target_env = "gnu") {
            Some(Self::Glibc)
        } else if cfg!(target_env = "musl") {
            Some(Self::Musl)
        } else {
            None
        }
    }
    fn advertised(lower: &str) -> Option<Self> {
        if vocab::contains_word(lower, "static") {
            return None;
        }
        let has = |tokens: &[&str]| tokens.iter().any(|word| vocab::contains_word(lower, word));
        match (
            has(&["musl", "musllinux", "musleabi", "musleabihf"]),
            has(&["glibc", "gnu", "gnueabi", "gnueabihf", "manylinux"]),
        ) {
            (true, false) => Some(Self::Musl),
            (false, true) => Some(Self::Glibc),
            _ => None,
        }
    }
}

/// 在 [`score_asset_for_host`] 基础上结合 `repo` 名、配套组件惩罚与替代变体轻量降权。
pub fn score_asset_for_repo_and_host(a: &ReleaseAsset, repo: &str, host: TargetHost) -> i32 {
    score_with_runtime(a, repo, host, LinuxRuntime::executing(host))
}
fn score_with_runtime(
    a: &ReleaseAsset,
    repo: &str,
    host: TargetHost,
    runtime: Option<LinuxRuntime>,
) -> i32 {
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
    if host.os == DetectedOs::Linux {
        if let Some((running, packaged)) = runtime.zip(LinuxRuntime::advertised(&name_lower)) {
            score += if running == packaged { 2 } else { -2 };
        }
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

// Archive names are hints, not signatures. A repository can publish several
// independent products; a host/format score must not break a cross-product tie.
#[derive(PartialEq, Eq)]
struct BuildLine {
    product: String,
    channel: &'static str,
}

impl BuildLine {
    fn continues(&self, previous: &Self) -> bool {
        (previous.product.is_empty() || self.product == previous.product)
            && self.channel == previous.channel
    }
}

fn build_line(lower: &str) -> BuildLine {
    let (stem, ext) = vocab::strip_asset_extension(lower);
    let stem = if ext == ".exe" {
        super::exe::product_stem(stem)
    } else {
        stem
    };
    let channels = ["nightly", "canary", "alpha", "beta", "preview", "dev", "rc"];
    let channel = channels
        .iter()
        .copied()
        .find(|s| {
            stem.split(['-', '_', '.']).any(|part| {
                part.strip_prefix(s)
                    .is_some_and(|tail| tail.bytes().all(|b| b.is_ascii_digit()))
            })
        })
        .unwrap_or("stable");
    let prefix = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .take_while(|s| {
            !s.trim_start_matches('v')
                .starts_with(|c: char| c.is_ascii_digit())
                && !vocab::is_bare_binary_platform_token(s)
                && vocab::detect_explicit_os(s).is_none()
                && !channels.contains(s)
                && !matches!(
                    *s,
                    "stable" | "setup" | "installer" | "portable" | "universal" | "release"
                )
        })
        .collect::<Vec<_>>()
        .join("-");
    let mut product = alnum_lower(&prefix);
    // Version and target tokens end the product prefix, not the identity of a
    // named companion (e.g. Tool-2.0-win-x64-cli). Keep its role regardless
    // of placement. Treat a compound role as one token across -/_ spellings.
    let role_stem = stem.replace('_', "-");
    for role in vocab::companion_roles() {
        if vocab::contains_word(&role_stem, role) {
            let key = alnum_lower(role);
            if !vocab::contains_word(&prefix, role) {
                product.push_str(&key);
            }
        }
    }
    BuildLine { product, channel }
}

/// Whether `next` continues the product/channel of a previously installed file.
/// Auto-update uses it as a ranking preference, never as a filter.
pub fn same_build_line(previous: &str, next: &str) -> bool {
    build_line(&next.to_lowercase()).continues(&build_line(&previous.to_lowercase()))
}

// Rolling nightly releases may retain many builds of the same target. Only a
// complete sortable timestamp is evidence of recency, never a version fragment.
fn nightly_timestamp(name: &str) -> Option<&str> {
    static TIMESTAMP: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[-_]([0-9]{4}-[0-9]{2}-[0-9]{2}[Tt][0-9]{2}_[0-9]{2})\.").unwrap()
    });
    TIMESTAMP.captures(name)?.get(1).map(|m| m.as_str())
}

/// Shared resolution after caller-specific filtering (action availability /
/// installed layout). Any non-empty candidate set yields a default.
pub fn choose_ranked<'a>(
    items: impl IntoIterator<Item = (&'a ReleaseAsset, i32)>,
    repo: &str,
) -> Option<&'a ReleaseAsset> {
    choose_ranked_preferring(items, repo, None)
}

/// [`choose_ranked`] with a previously installed file name as the strongest
/// preference. Ties resolve deterministically: previous build line, product
/// named after the repository, stable channel, main program over companion,
/// score (host fit and format tier), explicit installer, nightly date,
/// shorter name, then name order.
pub fn choose_ranked_preferring<'a>(
    items: impl IntoIterator<Item = (&'a ReleaseAsset, i32)>,
    repo: &str,
    previous: Option<&str>,
) -> Option<&'a ReleaseAsset> {
    use std::cmp::Reverse;
    let repo_lower = repo.to_lowercase();
    let repo = alnum_lower(repo);
    let previous = previous
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| build_line(&p.to_lowercase()));
    items
        .into_iter()
        .map(|(asset, score)| {
            let lower = asset.name.to_lowercase();
            let line = build_line(&lower);
            let explicit_setup = asset.kind == "setup_exe"
                && (vocab::is_windows_app_package(&lower)
                    || lower
                        .strip_suffix(".exe")
                        .is_some_and(super::exe::has_explicit_installer_keyword));
            let key = (
                previous.as_ref().is_some_and(|p| line.continues(p)),
                !repo.is_empty() && line.product == repo,
                line.channel == "stable",
                !vocab::is_companion_asset(&lower, &repo_lower),
                score,
                explicit_setup,
                if line.channel == "nightly" {
                    nightly_timestamp(&asset.name)
                } else {
                    None
                },
                Reverse(asset.name.len()),
                Reverse(asset.name.as_str()),
            );
            (key, asset)
        })
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(_, asset)| asset)
}

/// 默认宿主能力；运行时的系统包能力另由桌面层先过滤。
pub fn select_best_asset_for_repo_and_host<'a>(
    assets: &'a [ReleaseAsset],
    repo: &str,
    host: TargetHost,
) -> Option<&'a ReleaseAsset> {
    select_for_runtime(assets, repo, host, LinuxRuntime::executing(host))
}

pub(crate) fn select_for_runtime<'a>(
    assets: &'a [ReleaseAsset],
    repo: &str,
    host: TargetHost,
    runtime: Option<LinuxRuntime>,
) -> Option<&'a ReleaseAsset> {
    choose_ranked(
        assets
            .iter()
            .filter(|a| {
                let arch = DetectedArch::parse_alias(&a.arch);
                a.kind != "other"
                    && matches!(DetectedOs::parse_exact(&a.os),
            Some(os) if os == host.os || os == DetectedOs::Unknown)
                    && (arch.is_none()
                        || arch == Some(host.arch)
                        || arch == Some(DetectedArch::Universal)
                        || host.arch == DetectedArch::Universal
                        || arch.is_some_and(|arch| host.supports_guest(arch)))
            })
            .map(|a| (a, score_with_runtime(a, repo, host, runtime))),
        repo,
    )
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
    order_assets(releases, repo, host, false);
    mark_recommended_asset_for_host(releases, repo, host);
}

/// Order the final UI projection without recomputing authorization or recommendation.
/// Cached keys keep scoring and the tie key to one calculation per asset.
pub fn order_projected_assets(releases: &mut [ReleaseAsset], repo: &str, host: TargetHost) {
    order_assets(releases, repo, host, true);
}

fn asset_matches_host_os_name(asset: &ReleaseAsset, os: &str) -> bool {
    let a_os = asset.os.trim().to_ascii_lowercase();
    a_os == os || a_os == "all"
}

/// Shared Core policy for choosing the default primary asset from an already
/// host-ordered list of display assets. Both Tauri and GPUI consume this
/// decision via `ReleaseActions::default_selected` and retain explicit user
/// selection independently.
pub fn select_default_asset_name<'a>(
    ordered_assets: &'a [ReleaseAsset],
    os: &str,
    arch: &str,
) -> Option<&'a str> {
    use yezi_model::models::ActionAvailability;

    // 0. Host-compatible recommended asset.
    if let Some(found) = ordered_assets
        .iter()
        .find(|a| a.recommended && asset_matches_host_os_name(a, os))
    {
        return Some(found.name.as_str());
    }
    // Without a unique recommendation, prefer the first asset in Core's host
    // order that this machine can directly install/update, then one that can be
    // attempted after inspection (excluding explicit-only observed MSIX choices),
    // and finally a downloadable host asset or sole downloadable file.
    if ordered_assets.iter().any(|a| a.actions.is_some()) {
        let auto_eligible = |a: &ReleaseAsset| {
            a.actions
                .is_some_and(|actions| actions.observed_package_choice.is_none())
        };
        if let Some(direct) = ordered_assets.iter().find(|a| {
            auto_eligible(a)
                && a.actions.is_some_and(|actions| {
                    matches!(actions.install, ActionAvailability::Available)
                        || matches!(actions.update, ActionAvailability::Available)
                })
        }) {
            return Some(direct.name.as_str());
        }
        if let Some(inspectable) = ordered_assets.iter().find(|a| {
            auto_eligible(a)
                && asset_matches_host_os_name(a, os)
                && a.actions.is_some_and(|actions| {
                    actions.install.can_attempt() || actions.update.can_attempt()
                })
        }) {
            return Some(inspectable.name.as_str());
        }
        if let Some(host_download) = ordered_assets.iter().find(|a| {
            auto_eligible(a)
                && asset_matches_host_os_name(a, os)
                && a.actions
                    .is_some_and(|actions| actions.download.can_attempt())
        }) {
            return Some(host_download.name.as_str());
        }
        return match ordered_assets {
            [single]
                if auto_eligible(single)
                    && single
                        .actions
                        .is_some_and(|actions| actions.download.can_attempt()) =>
            {
                Some(single.name.as_str())
            }
            _ => None,
        };
    }
    // Unprojected fallback: exact arch → universal → x86_64→x86 → same OS → first.
    if let Some(found) = ordered_assets
        .iter()
        .find(|a| asset_matches_host_os_name(a, os) && a.arch.eq_ignore_ascii_case(arch))
    {
        return Some(found.name.as_str());
    }
    if let Some(found) = ordered_assets
        .iter()
        .find(|a| asset_matches_host_os_name(a, os) && a.arch.eq_ignore_ascii_case("universal"))
    {
        return Some(found.name.as_str());
    }
    if arch.eq_ignore_ascii_case("x86_64") {
        if let Some(found) = ordered_assets
            .iter()
            .find(|a| asset_matches_host_os_name(a, os) && a.arch.eq_ignore_ascii_case("x86"))
        {
            return Some(found.name.as_str());
        }
    }
    if let Some(found) = ordered_assets
        .iter()
        .find(|a| asset_matches_host_os_name(a, os))
    {
        return Some(found.name.as_str());
    }
    ordered_assets.first().map(|a| a.name.as_str())
}

/// Projects the Core default primary asset decision into each asset's
/// `actions.default_selected` field after host ordering.
pub fn project_default_asset(releases: &mut [ReleaseAsset], host: TargetHost) {
    let products: Vec<ReleaseAsset> = releases
        .iter()
        .filter(|a| crate::is_product_display_asset(&a.name))
        .cloned()
        .collect();
    let pool: &[ReleaseAsset] = if products.is_empty() {
        releases
    } else {
        products.as_slice()
    };
    let chosen =
        select_default_asset_name(pool, host.os.as_str(), host.arch.as_str()).map(str::to_owned);
    for asset in releases.iter_mut() {
        if let Some(actions) = asset.actions.as_mut() {
            actions.default_selected = Some(chosen.as_deref() == Some(asset.name.as_str()));
        }
    }
}

fn order_assets(
    releases: &mut [ReleaseAsset],
    repo: &str,
    host: TargetHost,
    prefer_recommended: bool,
) {
    use std::cmp::Reverse;
    let runtime = LinuxRuntime::executing(host);
    releases.sort_by_cached_key(|asset| {
        (
            Reverse(score_with_runtime(asset, repo, host, runtime)),
            Reverse(prefer_recommended && asset.recommended),
            asset.name.clone(),
        )
    });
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

#[cfg(test)]
mod default_projection_tests {
    use super::*;
    use yezi_model::models::{ActionAvailability as A, ReleaseActions};

    #[test]
    fn project_default_asset_marks_first_auto_eligible_and_excludes_observed_only_choices() {
        let mk = |name: &str, observed: Option<[u8; 32]>| ReleaseAsset {
            upstream_id: None,
            name: name.into(),
            download_url: format!("https://example.invalid/{name}"),
            size_bytes: 1024,
            sha256: None,
            os: "windows".into(),
            arch: "x86_64".into(),
            kind: "setup_exe".into(),
            recommended: false,
            actions: Some(ReleaseActions {
                observed_package_choice: observed,
                default_selected: None,
                install: A::Available,
                update: A::RequiresInspection,
                download: A::Available,
                uninstall: A::RequiresInspection,
            }),
        };
        let host = TargetHost::new(crate::DetectedOs::Windows, crate::DetectedArch::X86_64);
        let mut releases = vec![
            mk("tool-x64.msixbundle", Some([1; 32])),
            mk("tool-x64-setup.exe", None),
        ];
        project_default_asset(&mut releases, host);
        assert_eq!(releases[0].actions.unwrap().default_selected, Some(false));
        assert_eq!(releases[1].actions.unwrap().default_selected, Some(true));
    }
}
