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

/// 格式化字节大小为可读字符串。
pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let f = bytes as f64;
    if bytes < 1024 * 1024 {
        return format!("{:.1} KB", f / 1024.0);
    }
    if bytes < 1024 * 1024 * 1024 {
        return format!("{:.1} MB", f / (1024.0 * 1024.0));
    }
    format!("{:.2} GB", f / (1024.0 * 1024.0 * 1024.0))
}

const NON_PRODUCT_SUFFIXES: &[&str] = &[
    ".sig",
    ".asc",
    ".pem",
    ".gpg",
    ".sign",
    ".signature",
    ".sha256",
    ".sha512",
    ".sha1",
    ".md5",
    ".checksum",
    ".hash",
    ".sbom",
    ".blockmap",
    ".zsync",
    ".json",
    ".yml",
    ".yaml",
    ".txt",
    ".md",
];

const NON_PRODUCT_NAME_HINTS: &[&str] = &[
    "checksum",
    "checksums",
    "sha256sums",
    "sha512sums",
    "md5sums",
];

/// 判断 Release 资产是否为真实产物（排除签名、校验和与元数据文件）。
pub fn is_product_asset_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if NON_PRODUCT_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
        return false;
    }
    if NON_PRODUCT_NAME_HINTS.iter().any(|h| lower.contains(h)) {
        return false;
    }
    true
}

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

fn asset_kind_tier_score(kind: &str, current_os: &str) -> i32 {
    let k = kind.trim().to_ascii_lowercase();
    match k.as_str() {
        "portable_binary" => return 3,
        "portable_tarball" => return 5,
        "portable_zip" => return 10,
        _ => {}
    }
    match current_os.trim().to_ascii_lowercase().as_str() {
        "windows" => match k.as_str() {
            "msi" => 20,
            "setup_exe" => 15,
            _ => 0,
        },
        "macos" => match k.as_str() {
            "dmg" => 20,
            "pkg" => 15,
            _ => 0,
        },
        "linux" => match k.as_str() {
            "appimage" => 20,
            "deb" => 15,
            "rpm" => 12,
            _ => 0,
        },
        _ => 0,
    }
}

fn contains_asset_word(name_lower: &str, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let bytes = name_lower.as_bytes();
    let is_delim = |b: u8| matches!(b, b'-' | b'_' | b'.');
    let mut start = 0;
    while let Some(pos) = name_lower[start..].find(word) {
        let abs = start + pos;
        let end = abs + word.len();
        let before_ok = abs == 0 || is_delim(bytes[abs - 1]);
        let after_ok = end == bytes.len() || is_delim(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

const COMPANION_PHRASES: &[&str] = &[
    "remote-server",
    "remote_server",
    "native-host",
    "native_host",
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

const HEAVY_OR_ALT_VARIANTS: &[&str] = &[
    "fixed_webview2",
    "fixed-webview2",
    "standalone-webview2",
    "musl",
    "musllinux",
];

/// 计算构建资产相对宿主环境的匹配分。
pub fn score_asset_relevance(
    asset: &ReleaseAsset,
    current_os: &str,
    current_arch: &str,
    repo_name: Option<&str>,
) -> i32 {
    let os = current_os.trim().to_ascii_lowercase();
    let arch = current_arch.trim().to_ascii_lowercase();
    let a_os = asset.os.trim().to_ascii_lowercase();
    let a_arch = asset.arch.trim().to_ascii_lowercase();

    let mut score = 0;
    if a_os == os {
        score += 100;
    } else if a_os == "all" {
        score += 30;
    } else {
        score -= 100;
    }

    if a_arch == arch {
        score += 50;
    } else if a_arch == "universal" {
        score += 25;
    } else if arch == "x86_64" && a_arch == "x86" {
        score += 10;
    } else {
        score -= 50;
    }

    score += asset_kind_tier_score(&asset.kind, &os);

    let name_lower = asset.name.to_ascii_lowercase();
    let repo_lower = repo_name.unwrap_or("").to_ascii_lowercase();
    if COMPANION_PHRASES.iter().any(|tok| {
        contains_asset_word(&name_lower, tok)
            && (repo_lower.is_empty() || !contains_asset_word(&repo_lower, tok))
    }) {
        score -= 8;
    }
    if HEAVY_OR_ALT_VARIANTS
        .iter()
        .any(|tok| contains_asset_word(&name_lower, tok))
    {
        score -= 2;
    }
    score
}

/// 按宿主 OS/Arch 相关度降序排列构建资产（同分时 `recommended` 优先，其次按文件名排序）。
pub fn sort_assets_by_relevance(
    assets: &[ReleaseAsset],
    current_os: &str,
    current_arch: &str,
    repo_name: Option<&str>,
) -> Vec<ReleaseAsset> {
    let mut out = assets.to_vec();
    out.sort_by(|x, y| {
        let sx = score_asset_relevance(x, current_os, current_arch, repo_name);
        let sy = score_asset_relevance(y, current_os, current_arch, repo_name);
        sy.cmp(&sx)
            .then_with(|| y.recommended.cmp(&x.recommended))
            .then_with(|| x.name.cmp(&y.name))
    });
    out
}

/// 构造代码托管仓网页 URL（缺失 `owner`/`repo` 返回空串）。
pub fn build_app_repo_url(forge_host: Option<&str>, owner: &str, repo: &str) -> String {
    let host = forge_host
        .unwrap_or("")
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    let host = if host.is_empty() { "github.com" } else { host };
    let owner = owner.trim().trim_matches('/');
    let repo = repo.trim().trim_matches('/');
    if owner.is_empty() || repo.is_empty() {
        return String::new();
    }
    format!("https://{host}/{owner}/{repo}")
}

/// 校验并解析「官方主页」外链：拒绝非 `http(s)`、含凭据或与仓库同址的 URL。
pub fn resolve_external_homepage_url(homepage: Option<&str>, repo_url: &str) -> Option<String> {
    let raw = homepage?.trim();
    if raw.is_empty() || raw.chars().any(char::is_whitespace) {
        return None;
    }
    let normalized = if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        format!("https://{}", &raw[8..])
    } else if raw
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
    {
        format!("http://{}", &raw[7..])
    } else {
        return None;
    };

    let after_scheme = normalized.split_once("://")?.1;
    let (authority, path_rest) = match after_scheme.find(['/', '?', '#']) {
        Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
        None => (after_scheme, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host_no_port = authority
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host_no_port.is_empty() || host_no_port.starts_with('.') {
        return None;
    }
    if !host_no_port.contains('.')
        && host_no_port != "localhost"
        && !(host_no_port.starts_with('[') && host_no_port.ends_with(']'))
    {
        return None;
    }

    if !repo_url.trim().is_empty() {
        let hp_comp = comparable_host_and_path(&normalized);
        let rp_comp = comparable_host_and_path(repo_url);
        if let (Some(h), Some(r)) = (hp_comp, rp_comp) {
            if h == r {
                return None;
            }
        }
    }
    let _ = path_rest;
    Some(normalized)
}

fn comparable_host_and_path(url: &str) -> Option<(String, String)> {
    let after = url.trim().split_once("://")?.1;
    let (auth, rest) = match after.find(['/', '?', '#']) {
        Some(idx) => (&after[..idx], &after[idx..]),
        None => (after, ""),
    };
    let host = auth
        .trim_start_matches("www.")
        .trim_start_matches("WWW.")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let path_only = rest.split(['?', '#']).next().unwrap_or("");
    let clean_path = path_only
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or(path_only.trim_end_matches('/'))
        .to_ascii_lowercase();
    Some((host, clean_path))
}

/// 格式化主页显示文案（剥除协议头、`www.`、query/fragment 与尾部斜杠）。
pub fn format_homepage_display(url: &str) -> String {
    let no_scheme = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .or_else(|| url.trim().strip_prefix("HTTPS://"))
        .or_else(|| url.trim().strip_prefix("HTTP://"))
        .unwrap_or(url.trim());
    let no_query = no_scheme.split(['?', '#']).next().unwrap_or(no_scheme);
    no_query
        .strip_prefix("www.")
        .or_else(|| no_query.strip_prefix("WWW."))
        .unwrap_or(no_query)
        .trim_end_matches('/')
        .to_string()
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
            resolve_external_homepage_url(Some("https://github.com/acme/demo"), &repo),
            None
        );
        assert_eq!(
            resolve_external_homepage_url(Some("javascript:alert(1)"), &repo),
            None
        );
        assert_eq!(
            resolve_external_homepage_url(Some("https://user:pass@acme.dev"), &repo),
            None
        );
        assert_eq!(
            resolve_external_homepage_url(Some("HTTPS://www.acme.dev/docs/"), &repo).as_deref(),
            Some("https://www.acme.dev/docs/")
        );
        assert_eq!(
            format_homepage_display("https://www.acme.dev/docs/"),
            "acme.dev/docs"
        );
    }
}
