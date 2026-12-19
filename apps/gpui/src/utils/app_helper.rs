//! 跨弹窗与卡片复用的纯领域辅助函数。

use crate::assets::YeziIcon;
use crate::stores::PlatformId;
use yezi_core::models::ReleaseAsset;

/// 平台枚举到内置 SVG 图标的映射。
pub const fn platform_icon(id: PlatformId) -> YeziIcon {
    match id {
        PlatformId::Windows => YeziIcon::PlatformWindows,
        PlatformId::Macos => YeziIcon::PlatformMacos,
        PlatformId::Linux => YeziIcon::PlatformLinux,
        PlatformId::Ios => YeziIcon::PlatformIos,
        PlatformId::Android => YeziIcon::PlatformAndroid,
        PlatformId::Other => YeziIcon::PlatformOther,
    }
}

/// 构建资产三态动作分流（原生安装 / 免安装便携 / 仅下载）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetActionKind {
    Install,
    Portable,
    DownloadOnly,
}

/// 当前宿主 OS 标识（与后端 `installer` 对齐：`windows` / `macos` / `linux`）。
pub const fn host_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// 当前宿主 CPU 架构标识（`x86_64` / `aarch64`）。
pub const fn host_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    }
}

pub use yezi_core::models::homepage::homepage_display as format_homepage_display;
pub use yezi_core::models::homepage::repository_url as build_app_repo_url;
pub use yezi_core::models::installed_view::format_bytes;
pub use yezi_core::release_assets::is_product_display_asset as is_product_asset_name;

/// 判断资产类型是否属于免安装便携系列。
pub fn is_portable_asset_kind(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "portable_zip" | "portable_tarball" | "portable_binary"
    )
}

/// 判断资产类型是否支持在当前宿主安装或便携部署。
pub fn is_installable_asset_kind(kind: &str, current_os: &str, asset_os: &str) -> bool {
    let k = kind.trim().to_ascii_lowercase();
    let os = current_os.trim().to_ascii_lowercase();
    if is_portable_asset_kind(&k) {
        let a_os = asset_os.trim().to_ascii_lowercase();
        return !a_os.is_empty() && (a_os == os || a_os == "all");
    }
    match os.as_str() {
        "windows" => matches!(k.as_str(), "msi" | "setup_exe"),
        "macos" => matches!(k.as_str(), "dmg" | "pkg"),
        "linux" => matches!(k.as_str(), "deb" | "rpm" | "appimage"),
        _ => false,
    }
}

/// 将指定构建资产分流为原生安装 / 便携安装 / 仅下载。
pub fn classify_asset_action(asset: &ReleaseAsset, current_os: &str) -> AssetActionKind {
    if !asset
        .actions
        .map(|a| a.install.can_attempt())
        .unwrap_or_else(|| is_installable_asset_kind(&asset.kind, current_os, &asset.os))
    {
        return AssetActionKind::DownloadOnly;
    }
    if is_portable_asset_kind(&asset.kind) {
        AssetActionKind::Portable
    } else {
        AssetActionKind::Install
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static DETAIL_SORT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Legacy/injected releases have no host action projection; use shared ranking.
pub fn sort_assets_by_relevance(
    assets: &[ReleaseAsset],
    current_os: &str,
    current_arch: &str,
    repo_name: Option<&str>,
) -> Vec<ReleaseAsset> {
    #[cfg(test)]
    DETAIL_SORT_CALLS.with(|calls| calls.set(calls.get() + 1));

    use yezi_core::release_assets::{rank, DetectedArch, DetectedOs, TargetHost};
    let host = TargetHost::new(
        DetectedOs::parse_exact(current_os).unwrap_or(DetectedOs::Unknown),
        DetectedArch::parse_alias(current_arch).unwrap_or(DetectedArch::Universal),
    );
    let mut sorted = assets.to_vec();
    rank::order_projected_assets(&mut sorted, repo_name.unwrap_or(""), host);
    sorted
}

/// 将 Unix 秒级时间戳格式化为 UTC `HH:MM`。
pub fn format_cached_time_hhmm(epoch_secs: i64) -> String {
    let secs_in_day = epoch_secs.rem_euclid(86_400);
    let h = secs_in_day / 3600;
    let m = (secs_in_day % 3600) / 60;
    format!("{h:02}:{m:02}")
}

/// 去掉版本号首尾空白与前导 `v` / `V`。
pub fn strip_version_prefix(v: &str) -> &str {
    let trimmed = v.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_external_homepage(homepage: Option<&str>, repo_url: &str) -> Option<String> {
        let repo = repo_url
            .split_once("://")
            .map_or(repo_url, |(_, rest)| rest);
        let mut parts = repo.split('/');
        yezi_core::models::homepage::external_homepage(
            homepage,
            parts.next(),
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
        )
    }

    fn asset(name: &str, os: &str, arch: &str, kind: &str, recommended: bool) -> ReleaseAsset {
        ReleaseAsset {
            upstream_id: None,
            name: name.to_string(),
            download_url: format!("https://example.com/{name}"),
            size_bytes: 1024 * 1024,
            sha256: Some("aa".repeat(32)),
            os: os.to_string(),
            arch: arch.to_string(),
            kind: kind.to_string(),
            recommended,
            actions: None,
        }
    }

    #[test]
    fn core_capabilities_override_the_asset_extension() {
        let mut a = asset("app.deb", "linux", "x86_64", "deb", false);
        a.actions = serde_json::from_str(r#"{"install":"missing_package_tool","update":"requires_inspection","download":"available","uninstall":"missing_removal_helper"}"#).unwrap();
        assert_eq!(
            classify_asset_action(&a, "linux"),
            AssetActionKind::DownloadOnly
        );
        a.actions = serde_json::from_str(r#"{"install":"requires_inspection","update":"requires_inspection","download":"available","uninstall":"missing_removal_helper"}"#).unwrap();
        assert_eq!(classify_asset_action(&a, "linux"), AssetActionKind::Install);
    }

    #[test]
    fn sorts_assets_by_os_arch_and_recommended_and_filters_non_products() {
        assert!(!is_product_asset_name("SHA256SUMS.txt"));
        assert!(!is_product_asset_name("app.msi.sig"));
        assert!(is_product_asset_name("app-x64.msi"));

        let list = vec![
            asset(
                "app-linux-x64.AppImage",
                "linux",
                "x86_64",
                "appimage",
                false,
            ),
            asset(
                "app-win-x64-helper.exe",
                "windows",
                "x86_64",
                "setup_exe",
                false,
            ),
            asset(
                "app-win-x64.zip",
                "windows",
                "x86_64",
                "portable_zip",
                false,
            ),
            asset("app-win-x64.msi", "windows", "x86_64", "msi", true),
            asset("app-android.apk", "android", "aarch64", "apk", false),
        ];

        let sorted = sort_assets_by_relevance(&list, "windows", "x86_64", Some("app"));
        assert_eq!(sorted[0].name, "app-win-x64.msi");
        assert_eq!(sorted[1].name, "app-win-x64.zip");
        assert_eq!(sorted[2].name, "app-win-x64-helper.exe");

        assert_eq!(
            classify_asset_action(&sorted[0], "windows"),
            AssetActionKind::Install
        );
        assert_eq!(
            classify_asset_action(&sorted[1], "windows"),
            AssetActionKind::Portable
        );
        assert_eq!(
            classify_asset_action(
                &asset("app-android.apk", "android", "aarch64", "apk", false),
                "windows"
            ),
            AssetActionKind::DownloadOnly
        );
        assert_eq!(
            classify_asset_action(
                &asset(
                    "app-linux-x64.AppImage",
                    "linux",
                    "x86_64",
                    "appimage",
                    false
                ),
                "windows"
            ),
            AssetActionKind::DownloadOnly
        );
    }

    #[test]
    fn homepage_url_validation_rejects_same_repo_and_unsafe_schemes() {
        let repo = build_app_repo_url(Some("github.com"), "Acme", "Demo");
        assert_eq!(repo, "https://github.com/Acme/Demo");
        assert_eq!(
            test_external_homepage(Some("https://github.com/acme/demo"), &repo),
            None
        );
        for same_repo in [
            "https://www.github.com:443/%41cme/D%65mo.git/#readme",
            "http://github.com:80/Acme/Demo",
        ] {
            assert_eq!(test_external_homepage(Some(same_repo), &repo), None);
        }
        assert_eq!(
            test_external_homepage(Some("https://github.com:8443/Acme/Demo"), &repo).as_deref(),
            Some("https://github.com:8443/Acme/Demo"),
        );
        assert_eq!(
            test_external_homepage(Some("javascript:alert(1)"), &repo),
            None
        );
        assert_eq!(
            test_external_homepage(Some("https://user:pass@acme.dev"), &repo),
            None
        );
        assert_eq!(
            test_external_homepage(Some("HTTPS://www.acme.dev/docs/"), &repo).as_deref(),
            Some("https://www.acme.dev/docs/")
        );
        assert_eq!(
            format_homepage_display("https://www.acme.dev/docs/"),
            "acme.dev/docs"
        );
    }
}
