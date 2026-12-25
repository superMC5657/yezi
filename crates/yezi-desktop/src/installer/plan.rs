use super::pe_sniff::ExeInspection;
use super::portable::clean_portable_binary_name;
use super::{AssetKind, ExternalPmKind, InstallMode, InstallScope};
use std::fmt;
use std::path::{Path, PathBuf};
use yezi_assets::single::{has_explicit_installer_keyword, is_app_bundle_tarball};
use yezi_assets::{DetectedOs, TargetHost};
use yezi_model::models::{InstalledApp, ReleaseAsset};
use yezi_scanner::NodePm;

impl ExternalPmKind {
    pub fn suggested_upgrade_command(&self, pkg_hint: Option<&str>, fallback_name: &str) -> String {
        let pkg = pkg_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let trimmed = fallback_name.trim();
                if trimmed.is_empty() {
                    "<package>"
                } else {
                    trimmed
                }
            });
        match self {
            Self::Scoop => format!("scoop update {pkg}"),
            Self::Homebrew => format!("brew upgrade {pkg}"),
            Self::Flatpak => format!("flatpak update {pkg}"),
            Self::Snap => format!("snap refresh {pkg}"),
            Self::Nix => format!("nix profile upgrade {pkg}"),
            Self::Uv => "uv tool upgrade <package>".into(),
        }
    }
}

/// 现有安装实例的磁盘布局只读探测结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstalledLayout {
    None,
    NodeGlobal {
        pm: NodePm,
        package_name: String,
        pkg_dir: PathBuf,
    },
    ExternalPkgManager {
        manager: ExternalPmKind,
        package_hint: Option<String>,
        path: PathBuf,
    },
    SystemInstaller {
        kind_hint: Option<AssetKind>,
        install_path: PathBuf,
        has_uninstaller: bool,
    },
    YeziPortableDir {
        app_dir: PathBuf,
        entry_path: PathBuf,
        kind_hint: Option<AssetKind>,
    },
    ExternalSingleBinary {
        binary_path: PathBuf,
        parent_is_shared: bool,
    },
    ExternalDedicatedDir {
        app_dir: PathBuf,
        entry_path: PathBuf,
    },
    MacAppBundle {
        bundle_path: PathBuf,
        parent_dir: PathBuf,
        is_yezi_managed: bool,
    },
    LinuxAppImage {
        file_path: PathBuf,
        is_yezi_managed: bool,
    },
}

/// 布局探测上下文（支持测试注入虚拟宿主 OS 与目录集合）。
#[derive(Debug, Clone)]
pub struct LayoutProbeContext {
    pub host: TargetHost,
    pub owned_portable_dirs: Vec<PathBuf>,
    /// 设置里的共享目录：里面的程序始终按单个文件对待，不论目录叫什么、还有没有别的程序
    pub shared_dir: PathBuf,
    pub custom_scan_dirs: Vec<PathBuf>,
    pub app_tokens: Vec<String>,
    /// `system_import` 无卸载命令时的只读系统归属探测结果（Windows 注册表路径锚定 / Linux `dpkg -S` 或 `rpm -qf`）。
    pub system_import_owner: Option<Option<AssetKind>>,
}

impl LayoutProbeContext {
    pub fn from_settings(
        app_id: &str,
        app_name: &str,
        repo: &str,
        custom_portable_dir: Option<&str>,
        custom_shared_dir: Option<&str>,
        custom_scan_dirs: Vec<PathBuf>,
    ) -> Self {
        let mut app_tokens = Vec::new();
        for raw in [repo, app_name, app_id.rsplit('/').next().unwrap_or(app_id)] {
            let clean = normalize_token(raw);
            if !clean.is_empty() && !app_tokens.contains(&clean) {
                app_tokens.push(clean);
            }
        }
        Self {
            host: super::local_target_host(),
            owned_portable_dirs: super::paths::resolve_owned_portable_dirs(
                app_id,
                custom_portable_dir,
            ),
            shared_dir: super::paths::shared_dir(custom_shared_dir),
            custom_scan_dirs,
            app_tokens,
            system_import_owner: None,
        }
    }

    /// `dir` 是否就是设置里的共享目录。
    pub(super) fn is_shared_dir(&self, dir: &Path) -> bool {
        let windows = self.host.os == DetectedOs::Windows;
        let key = |dir: &Path| yezi_model::path_utils::shared_dir_key(dir, windows);
        dir == self.shared_dir || key(dir) == key(&self.shared_dir)
    }

    fn is_shared_or_protected(&self, dir: &Path) -> bool {
        self.is_shared_dir(dir)
            || is_shared_or_protected_dir(
                dir,
                self.host.os,
                &self.custom_scan_dirs,
                &self.app_tokens,
            )
    }
}

/// 规划阶段结构化错误（所有失败闭环，绝不静默降级双份安装）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    BlockedByExternalPm {
        manager: ExternalPmKind,
        suggested_command: String,
    },
    IncompatibleUpdateFormat {
        current_family: String,
        available_kinds: Vec<String>,
    },
    AssetNotFound(String),
    NoCompatibleAsset(String),
    InvalidState(String),
}

impl PlanError {
    pub fn to_user_message(&self) -> String {
        match self {
            Self::BlockedByExternalPm {
                manager,
                suggested_command,
            } => format!(
                "检测到该应用由 {} 托管，YeZi 已禁止直接覆写受管目录/软链；请使用原生命令升级：{}",
                manager.display_name(),
                suggested_command
            ),
            Self::IncompatibleUpdateFormat {
                current_family,
                available_kinds,
            } => {
                let avail = if available_kinds.is_empty() {
                    "无可用兼容资产".to_string()
                } else {
                    available_kinds.join(" / ")
                };
                format!(
                    "最新 Release 未提供与当前安装方式（{}）匹配的更新包（可用格式：{}），请在应用详情页选择兼容的安装包，或仅下载文件",
                    current_family, avail
                )
            }
            Self::AssetNotFound(msg) | Self::NoCompatibleAsset(msg) | Self::InvalidState(msg) => {
                msg.clone()
            }
        }
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_user_message())
    }
}

impl From<PlanError> for String {
    fn from(err: PlanError) -> Self {
        err.to_user_message()
    }
}

/// 下载后 `.exe` 最终裁决结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExeDisposition {
    ExternalInstaller,
    StandaloneBinary,
}

/// 确定性安装/更新执行策略。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallStrategy {
    NodePmUpgrade,
    ExternalInstaller {
        kind: AssetKind,
        existing_install_path: Option<PathBuf>,
        verify_static_version: bool,
    },
    InPlaceSingleBinary {
        target_file: PathBuf,
    },
    InPlaceSingleBinaryFromArchive {
        target_file: PathBuf,
        archive_kind: AssetKind,
    },
    OverlayExternalDedicatedDir {
        target_dir: PathBuf,
        existing_entry: PathBuf,
        archive_kind: AssetKind,
    },
    YeziPortableDir {
        app_dir: PathBuf,
        asset_kind: AssetKind,
        create_shortcut: bool,
        is_upgrade: bool,
    },
    MacAppBundleSwap {
        target_parent_dir: PathBuf,
        existing_bundle: Option<PathBuf>,
        source_kind: AssetKind,
    },
    LinuxAppImagePlace {
        target_file: PathBuf,
        is_upgrade: bool,
    },
}

impl InstallStrategy {
    /// Switches with staged, reversible objects and an engine-owned commit.
    /// Single-file deployments own their separate journal; native installers,
    /// package managers and legacy external overlays are not ours to reverse.
    pub(super) fn reversible_publication(&self) -> bool {
        match self {
            Self::YeziPortableDir { .. }
            | Self::MacAppBundleSwap { .. }
            | Self::LinuxAppImagePlace { .. } => true,
            Self::NodePmUpgrade
            | Self::ExternalInstaller { .. }
            | Self::InPlaceSingleBinary { .. }
            | Self::InPlaceSingleBinaryFromArchive { .. }
            | Self::OverlayExternalDedicatedDir { .. } => false,
        }
    }
}

/// 完整的安装/更新执行计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    pub mode: InstallMode,
    pub strategy: InstallStrategy,
    pub target_scope: InstallScope,
    pub target_method: String,
}

pub(crate) fn normalize_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn normalize_slashes(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_string()
}

fn path_to_slash(p: &Path) -> String {
    normalize_slashes(&p.to_string_lossy())
}

/// 跨平台父目录提取（使 `D:\bin\jbgit.exe` 在非 Windows 宿主单测上也能正确解析父目录）。
fn cross_parent(p: &Path) -> Option<PathBuf> {
    let raw = p.to_string_lossy();
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.contains('\\') && !trimmed.contains('/') {
        let s = trimmed.trim_end_matches('\\');
        let idx = s.rfind('\\')?;
        let parent = &s[..idx];
        if parent.is_empty() {
            return None;
        }
        if parent.ends_with(':') {
            return Some(PathBuf::from(format!("{parent}\\")));
        }
        return Some(PathBuf::from(parent));
    }
    p.parent().map(Path::to_path_buf)
}

fn cross_file_name(p: &Path) -> Option<String> {
    let raw = p.to_string_lossy();
    let trimmed = raw.trim().trim_matches('"').trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn cross_join(dir: &Path, child: &str) -> PathBuf {
    let raw = dir.to_string_lossy();
    if raw.contains('\\') && !raw.contains('/') {
        let base = raw.trim_end_matches('\\');
        PathBuf::from(format!("{base}\\{child}"))
    } else {
        dir.join(child)
    }
}

fn dir_contains_path_cross(cand_dir: &Path, owned_dir: &Path, host_os: DetectedOs) -> bool {
    let mut cand = path_to_slash(cand_dir);
    let mut owned = path_to_slash(owned_dir);
    if cand.is_empty() || owned.is_empty() {
        return false;
    }
    if host_os == DetectedOs::Windows {
        cand = cand.to_ascii_lowercase();
        owned = owned.to_ascii_lowercase();
    }
    cand == owned
        || (cand.len() > owned.len()
            && cand.starts_with(&owned)
            && cand.as_bytes().get(owned.len()) == Some(&b'/'))
}

fn detect_external_pm_single(path: &Path) -> Option<(ExternalPmKind, Option<String>)> {
    let norm = path_to_slash(path);
    if norm.is_empty() {
        return None;
    }
    let lower = norm.to_ascii_lowercase();

    // Scoop shims are independent-looking executables but point at a
    // manager-owned installation. Never grant them standalone permissions.
    if lower.contains("/scoop/shims/") || lower.ends_with("/scoop/shims") {
        return Some((ExternalPmKind::Scoop, None));
    }
    // Scoop: */scoop/apps/<pkg>/*
    if let Some(pos) = lower.find("/scoop/apps/") {
        let rest = &norm[pos + "/scoop/apps/".len()..];
        let pkg = rest
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        return Some((ExternalPmKind::Scoop, pkg));
    }

    // Homebrew: */Cellar/<pkg>/* or */Caskroom/<pkg>/*
    for marker in ["/cellar/", "/caskroom/"] {
        if let Some(pos) = lower.find(marker) {
            let rest = &norm[pos + marker.len()..];
            let pkg = rest
                .split('/')
                .next()
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            return Some((ExternalPmKind::Homebrew, pkg));
        }
    }

    // Nix: /nix/store/*
    if lower.starts_with("/nix/store/") || lower == "/nix/store" {
        return Some((ExternalPmKind::Nix, None));
    }

    // Snap: /snap/<pkg>/*
    if let Some(rest) = lower.strip_prefix("/snap/") {
        let orig_rest = &norm["/snap/".len()..];
        let _ = rest;
        let pkg = orig_rest
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        return Some((ExternalPmKind::Snap, pkg));
    }

    // Flatpak: */flatpak/app/<id>/*, */flatpak/exports/bin/<id>, /var/lib/flatpak/*, ~/.local/share/flatpak/*
    if let Some(pos) = lower.find("/flatpak/app/") {
        let rest = &norm[pos + "/flatpak/app/".len()..];
        let id = rest
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        return Some((ExternalPmKind::Flatpak, id));
    }
    if let Some(pos) = lower.find("/flatpak/exports/bin/") {
        let rest = &norm[pos + "/flatpak/exports/bin/".len()..];
        let id = rest
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        return Some((ExternalPmKind::Flatpak, id));
    }
    if lower == "/var/lib/flatpak"
        || lower.starts_with("/var/lib/flatpak/")
        || lower.ends_with("/.local/share/flatpak")
        || lower.contains("/.local/share/flatpak/")
    {
        return Some((ExternalPmKind::Flatpak, None));
    }

    None
}

/// 识别路径或软链目标是否落入外部包管理器受管存储（Scoop / Homebrew / Nix / Snap / Flatpak）。
pub fn detect_external_pm(
    path: &Path,
    resolved_symlink_target: Option<&Path>,
) -> Option<(ExternalPmKind, Option<String>)> {
    detect_external_pm_single(path)
        .or_else(|| resolved_symlink_target.and_then(detect_external_pm_single))
        .or_else(|| {
            yezi_scanner::custom_paths::is_uv_launcher(resolved_symlink_target.unwrap_or(path))
                .then_some((ExternalPmKind::Uv, None))
        })
}

fn is_windows_drive_root_slash(norm_lower: &str) -> bool {
    let b = norm_lower.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && norm_lower[2..].is_empty()
}

fn is_home_like_dir(norm_lower: &str) -> bool {
    // Windows: C:/Users/<name> ; macOS: /Users/<name> ; Linux: /home/<name>
    if let Some(rest) = norm_lower
        .strip_prefix("/users/")
        .or_else(|| norm_lower.strip_prefix("/home/"))
    {
        return !rest.is_empty() && !rest.contains('/');
    }
    if norm_lower.len() >= 3 && norm_lower.as_bytes()[1] == b':' {
        if let Some(rest) = norm_lower[2..].strip_prefix("/users/") {
            return !rest.is_empty() && !rest.contains('/');
        }
    }
    false
}

fn looks_like_executable_entry(path: &Path, host_os: DetectedOs) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("uninstall")
        || lower.starts_with("unins")
        || lower.starts_with('.')
        || matches!(
            lower.as_str(),
            "readme" | "readme.md" | "readme.txt" | "license" | "license.txt"
        )
    {
        return false;
    }
    if host_os == DetectedOs::Windows || cfg!(target_os = "windows") {
        return lower.ends_with(".exe") || lower.ends_with(".bat") || lower.ends_with(".cmd");
    }
    if lower.ends_with(".appimage") {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            return meta.is_file() && (meta.permissions().mode() & 0o111 != 0);
        }
    }
    // 非 Unix 平台兜底仅检查无扩展名的常规文件
    path.is_file() && !lower.contains('.')
}

fn entry_matches_app_tokens(name: &str, app_tokens: &[String]) -> bool {
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    let norm = normalize_token(stem);
    let full_norm = normalize_token(name);
    app_tokens.iter().any(|tok| {
        !tok.is_empty()
            && (norm == *tok || full_norm == *tok || norm.contains(tok) || tok.contains(&norm))
    })
}

/// 判定给定目录是否属于系统保护目录、公共目录、通用 `bin` 共享目录或含其他无关程序的混合目录。
pub fn is_shared_or_protected_dir(
    dir: &Path,
    host_os: DetectedOs,
    custom_scan_dirs: &[PathBuf],
    app_tokens: &[String],
) -> bool {
    let raw = dir.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || yezi_scanner::scan_dirs::is_drive_or_root_path(trimmed)
        || yezi_scanner::scan_dirs::is_protected_system_scan_dir(trimmed)
    {
        return true;
    }

    let norm = path_to_slash(dir);
    if norm.is_empty() || norm == "/" {
        return true;
    }
    let lower = norm.to_ascii_lowercase();
    if is_windows_drive_root_slash(&lower) || is_home_like_dir(&lower) {
        return true;
    }

    let last_seg = lower.rsplit('/').next().unwrap_or("");
    if matches!(
        last_seg,
        "bin"
            | "sbin"
            | "shims"
            | "scripts"
            | "tools"
            | "desktop"
            | "downloads"
            | "applications"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "yezi-apps"
    ) {
        return true;
    }

    if lower.ends_with("/appdata/local")
        || lower.ends_with("/appdata/roaming")
        || lower.ends_with("/appdata/local/programs")
        || lower.ends_with("/.local/bin")
        || lower == "/usr/local"
        || lower == "/opt"
        || lower == "/opt/homebrew"
    {
        return true;
    }

    let key =
        |path: &Path| yezi_model::path_utils::shared_dir_key(path, host_os == DetectedOs::Windows);
    if custom_scan_dirs
        .iter()
        .any(|scan_root| key(scan_root) == key(dir))
    {
        // custom_scan_dirs 本身视为多应用父目录；仅当目录内仅含本应用单文件时才允许退一步按单文件判定。
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut has_unrelated = false;
            for entry in entries.flatten() {
                let p = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if !entry_matches_app_tokens(&name, app_tokens)
                    && (p.is_dir() || looks_like_executable_entry(&p, host_os))
                {
                    has_unrelated = true;
                    break;
                }
            }
            if has_unrelated {
                return true;
            }
        } else {
            return true;
        }
    }

    // 真实目录存在时检查是否混放了其他无关可执行程序。
    if dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut unrelated_exes = 0usize;
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() && looks_like_executable_entry(&p, host_os) {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !entry_matches_app_tokens(&name, app_tokens) {
                        unrelated_exes += 1;
                    }
                }
            }
            if unrelated_exes > 0 {
                return true;
            }
        }
    }

    false
}

/// 从路径中提取 macOS `.app` 包边界（支持 `/Applications/Foo.app` 或 `/Applications/Foo.app/Contents/MacOS/Foo`）。
fn extract_mac_app_bundle(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let norm = path_to_slash(path);
    if norm.is_empty() {
        return None;
    }
    let parts: Vec<&str> = norm.split('/').collect();
    for (idx, part) in parts.iter().enumerate() {
        if part.len() > 4 && part.to_ascii_lowercase().ends_with(".app") {
            let bundle_str = parts[..=idx].join("/");
            let bundle_path = PathBuf::from(if bundle_str.is_empty() {
                "/"
            } else {
                &bundle_str
            });
            let parent_str = if idx == 0 {
                "/".to_string()
            } else {
                let p = parts[..idx].join("/");
                if p.is_empty() {
                    "/".to_string()
                } else {
                    p
                }
            };
            return Some((bundle_path, PathBuf::from(parent_str)));
        }
    }
    None
}

fn find_yezi_owned_app_dir(path: &Path, ctx: &LayoutProbeContext) -> Option<PathBuf> {
    for owned in &ctx.owned_portable_dirs {
        if dir_contains_path_cross(path, owned, ctx.host.os) {
            return Some(owned.clone());
        }
    }
    // 兼容历史 `yezi-apps/<owner-repo>`（用户之后修改过 `portable_dir` 设置仍能识别既有 yezi-apps 根）
    let raw = path.to_string_lossy();
    let trimmed = raw.trim().trim_matches('"');
    let norm_slashes = trimmed.replace('\\', "/");
    let norm = norm_slashes.trim_end_matches('/');
    let lower = norm.to_ascii_lowercase();
    if let Some(pos) = lower.find("/yezi-apps/") {
        let after = &norm[pos + "/yezi-apps/".len()..];
        if let Some(seg) = after.split('/').next().filter(|s| !s.is_empty()) {
            let end = pos + "/yezi-apps/".len() + seg.len();
            return Some(PathBuf::from(&trimmed[..end]));
        }
    }
    None
}

fn looks_like_file_path(path: &Path) -> bool {
    if path.is_file() {
        return true;
    }
    if path.is_dir() {
        return false;
    }
    let name = cross_file_name(path).unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".exe")
        || lower.ends_with(".appimage")
        || lower.ends_with(".bat")
        || lower.ends_with(".cmd")
        || !lower.contains('.')
}

/// 按确定性优先级判定现有安装实例的磁盘布局（优先级与各布局的更新落盘规则见 ADR-0035）。
pub fn inspect_existing_layout(
    existing: &InstalledApp,
    ctx: &LayoutProbeContext,
) -> InstalledLayout {
    let raw_path = existing.install_path.trim().trim_matches('"');
    if let Some(pm) = NodePm::from_method(&existing.install_method) {
        return InstalledLayout::NodeGlobal {
            pm,
            package_name: existing.asset_name.clone(),
            pkg_dir: PathBuf::from(raw_path),
        };
    }

    let path = PathBuf::from(raw_path);
    let resolved_symlink = if !raw_path.is_empty() {
        std::fs::symlink_metadata(&path)
            .ok()
            .filter(|m| m.file_type().is_symlink())
            .and_then(|_| std::fs::canonicalize(&path).ok())
    } else {
        None
    };

    if !raw_path.is_empty() {
        if let Some((manager, package_hint)) =
            detect_external_pm(&path, resolved_symlink.as_deref())
        {
            return InstalledLayout::ExternalPkgManager {
                manager,
                package_hint,
                path,
            };
        }
    }

    let method_kind = if existing.install_method == super::appx_receipt::IMPORTED {
        Some(AssetKind::SetupExe)
    } else {
        AssetKind::from_str_opt(&existing.install_method)
    };
    let is_system_import = existing
        .install_method
        .trim()
        .eq_ignore_ascii_case("system_import");
    let has_uninstaller = existing
        .uninstall_command
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());

    // 显式系统包（尤其是 macOS .pkg）优先于 .app 包判断，避免把 .pkg 安装的应用切到 DMG。
    if method_kind
        .as_ref()
        .is_some_and(AssetKind::is_system_package)
    {
        return InstalledLayout::SystemInstaller {
            kind_hint: method_kind,
            install_path: path,
            has_uninstaller,
        };
    }

    if !raw_path.is_empty()
        && (ctx.host.os == DetectedOs::MacOS || raw_path.to_ascii_lowercase().contains(".app"))
    {
        if let Some((bundle_path, parent_dir)) = extract_mac_app_bundle(&path) {
            let is_yezi_managed = existing.install_scope == Some(InstallScope::MacosApp)
                || find_yezi_owned_app_dir(&bundle_path, ctx).is_some();
            return InstalledLayout::MacAppBundle {
                bundle_path,
                parent_dir,
                is_yezi_managed,
            };
        }
    }

    if !raw_path.is_empty() && raw_path.to_ascii_lowercase().ends_with(".appimage") {
        // Location only discovers candidates; a directory name is never ownership.
        let is_yezi_managed = existing.install_scope == Some(InstallScope::YeziPortable);
        return InstalledLayout::LinuxAppImage {
            file_path: path,
            is_yezi_managed,
        };
    }

    if is_system_import {
        if has_uninstaller {
            return InstalledLayout::SystemInstaller {
                kind_hint: None,
                install_path: path,
                has_uninstaller: true,
            };
        }
        if let Some(ref kind_hint) = ctx.system_import_owner {
            return InstalledLayout::SystemInstaller {
                kind_hint: kind_hint.clone(),
                install_path: path,
                has_uninstaller: false,
            };
        }
    }

    if raw_path.is_empty() {
        return InstalledLayout::None;
    }

    // 共享目录可能恰好位于 yezi-apps 下。外部导入的单文件不能靠目录名取得整目录权限。
    if existing.install_scope == Some(InstallScope::ExternalInplace)
        && cross_parent(&path).is_some_and(|parent| ctx.is_shared_dir(&parent))
        && looks_like_file_path(&path)
    {
        return InstalledLayout::ExternalSingleBinary {
            binary_path: path,
            parent_is_shared: true,
        };
    }

    let portable = find_yezi_owned_app_dir(&path, ctx);
    // 重新纳管的单文件没有目录清单。位置只提示需要核对单个程序，
    // 不能凭目录名恢复目录权限，也不能把未知附件纳入升级。
    if existing.install_scope == Some(InstallScope::ExternalInplace)
        && is_system_import
        && looks_like_file_path(&path)
        && portable.as_ref().is_some_and(|root| {
            path.parent() == Some(root.as_path())
                && root
                    .join(yezi_model::path_utils::YEZI_MANIFEST_FILE)
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        })
    {
        return InstalledLayout::ExternalSingleBinary {
            binary_path: path,
            parent_is_shared: false,
        };
    }
    if existing.install_scope == Some(InstallScope::YeziPortable) || portable.is_some() {
        let app_dir = portable.unwrap_or_else(|| {
            if looks_like_file_path(&path) {
                cross_parent(&path).unwrap_or_else(|| path.clone())
            } else {
                path.clone()
            }
        });
        return InstalledLayout::YeziPortableDir {
            app_dir,
            entry_path: path,
            kind_hint: method_kind,
        };
    }

    if looks_like_file_path(&path) {
        if let Some(parent) = cross_parent(&path) {
            if ctx.is_shared_or_protected(&parent) {
                return InstalledLayout::ExternalSingleBinary {
                    binary_path: path,
                    parent_is_shared: true,
                };
            }
            return InstalledLayout::ExternalDedicatedDir {
                app_dir: parent,
                entry_path: path,
            };
        }
        return InstalledLayout::ExternalSingleBinary {
            binary_path: path,
            parent_is_shared: true,
        };
    }

    if !ctx.is_shared_or_protected(&path) {
        return InstalledLayout::ExternalDedicatedDir {
            app_dir: path.clone(),
            entry_path: path,
        };
    }

    InstalledLayout::None
}

/// 存量记录 `install_scope` 缺失时的无损兼容推导。
pub fn infer_legacy_scope(app: &InstalledApp, owned_portable_dirs: &[PathBuf]) -> InstallScope {
    if let Some(scope) = app.install_scope {
        return scope;
    }
    if NodePm::from_method(&app.install_method).is_some() {
        return InstallScope::NodePm;
    }
    let path = Path::new(app.install_path.trim().trim_matches('"'));
    let in_owned = !app.install_path.trim().is_empty()
        && owned_portable_dirs
            .iter()
            .any(|owned| dir_contains_path_cross(path, owned, TargetHost::current().os));
    let method_kind = AssetKind::from_str_opt(&app.install_method);
    if method_kind.as_ref().is_some_and(AssetKind::is_portable) {
        return if in_owned {
            InstallScope::YeziPortable
        } else {
            InstallScope::ExternalInplace
        };
    }
    if method_kind == Some(AssetKind::Dmg) {
        return InstallScope::MacosApp;
    }
    if path_to_slash(path).to_ascii_lowercase().ends_with(".app") {
        return InstallScope::ExternalInplace;
    }
    if method_kind == Some(AssetKind::AppImage) && in_owned {
        return InstallScope::YeziPortable;
    }
    if app
        .install_method
        .trim()
        .eq_ignore_ascii_case("system_import")
    {
        return InstallScope::for_system_import(app.uninstall_command.as_deref());
    }
    InstallScope::SystemInstaller
}

fn asset_matches_host_os(asset: &ReleaseAsset, host: TargetHost) -> bool {
    matches!(
        DetectedOs::parse_exact(&asset.os),
        Some(os) if os == host.os || os == DetectedOs::Unknown
    )
}

pub(super) fn is_explicit_mac_app_archive(name: &str, kind: &str, os: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    os == "macos"
        && match AssetKind::from_str_opt(kind) {
            Some(AssetKind::PortableZip) => lower.ends_with(".app.zip"),
            Some(AssetKind::PortableTarball) => is_app_bundle_tarball(&lower),
            _ => false,
        }
}

fn is_mac_app_archive(asset: &ReleaseAsset) -> bool {
    (AssetKind::from_str_opt(&asset.kind) == Some(AssetKind::PortableZip) && asset.os == "macos")
        || is_explicit_mac_app_archive(&asset.name, &asset.kind, &asset.os)
}

fn affinity_bonus_for_layout(
    asset: &ReleaseAsset,
    host: TargetHost,
    layout: &InstalledLayout,
) -> Option<i32> {
    let name_lower = asset.name.to_ascii_lowercase();
    let stem_lower = name_lower
        .strip_suffix(".exe")
        .unwrap_or(name_lower.as_str());
    let asset_kind = AssetKind::from_str_opt(&asset.kind)?;

    match layout {
        InstalledLayout::SystemInstaller { kind_hint, .. } => match host.os {
            DetectedOs::Windows => {
                if !matches!(asset_kind, AssetKind::Msi | AssetKind::SetupExe) {
                    return None;
                }
                // An MSI registration (or a Setup registration) is not evidence
                // for updating the same installed instance with the other installer.
                if kind_hint.as_ref().is_some_and(|kind| *kind != asset_kind) {
                    return None;
                }
                Some(if kind_hint.is_some() { 200 } else { 150 })
            }
            DetectedOs::MacOS => match asset_kind {
                AssetKind::Pkg => Some(200),
                AssetKind::Dmg if kind_hint.as_ref() == Some(&AssetKind::Pkg) => Some(150),
                _ => None,
            },
            DetectedOs::Linux => match (kind_hint, asset_kind) {
                (Some(AssetKind::Deb), AssetKind::Deb) | (Some(AssetKind::Rpm), AssetKind::Rpm) => {
                    Some(200)
                }
                _ => None,
            },
            _ => None,
        },
        InstalledLayout::ExternalSingleBinary { .. } => {
            match asset_kind {
                AssetKind::PortableBinary => Some(300),
                // Windows 未促销的裸 `.exe`（无 installer 关键词）允许入围，交由下载后 PE sniffer 裁决。
                AssetKind::SetupExe
                    if host.os == DetectedOs::Windows
                        && name_lower.ends_with(".exe")
                        && !has_explicit_installer_keyword(stem_lower) =>
                {
                    Some(280)
                }
                AssetKind::PortableZip => Some(200),
                AssetKind::PortableTarball => Some(150),
                _ => None,
            }
        }
        InstalledLayout::ExternalDedicatedDir { .. } | InstalledLayout::YeziPortableDir { .. } => {
            let kind_hint = match layout {
                InstalledLayout::YeziPortableDir { kind_hint, .. } => kind_hint.as_ref(),
                _ => None,
            };
            let same_kind = kind_hint == Some(&asset_kind);
            match asset_kind {
                AssetKind::PortableZip => Some(if same_kind { 250 } else { 200 }),
                AssetKind::PortableTarball => Some(if same_kind { 250 } else { 180 }),
                AssetKind::PortableBinary => Some(if same_kind { 250 } else { 160 }),
                AssetKind::SetupExe
                    if host.os == DetectedOs::Windows
                        && name_lower.ends_with(".exe")
                        && !has_explicit_installer_keyword(stem_lower) =>
                {
                    Some(150)
                }
                _ => None,
            }
        }
        InstalledLayout::MacAppBundle { .. } => {
            if asset_kind == AssetKind::Dmg {
                Some(300)
            } else if is_mac_app_archive(asset) {
                if name_lower.ends_with(".app.zip") || asset_kind == AssetKind::PortableZip {
                    Some(220)
                } else {
                    Some(200)
                }
            } else {
                None
            }
        }
        InstalledLayout::LinuxAppImage { .. } => {
            if asset_kind == AssetKind::AppImage {
                Some(300)
            } else {
                None
            }
        }
        InstalledLayout::None
        | InstalledLayout::NodeGlobal { .. }
        | InstalledLayout::ExternalPkgManager { .. } => None,
    }
}

fn layout_family_label(layout: &InstalledLayout) -> String {
    match layout {
        InstalledLayout::SystemInstaller { kind_hint, .. } => match kind_hint {
            Some(k) => format!("系统安装包 ({})", k.as_str()),
            None => "系统安装包".to_string(),
        },
        InstalledLayout::ExternalSingleBinary { .. } => "单文件便携程序".to_string(),
        InstalledLayout::ExternalDedicatedDir { .. } => "外部独立便携目录".to_string(),
        InstalledLayout::YeziPortableDir { .. } => "YeZi 便携目录".to_string(),
        InstalledLayout::MacAppBundle { .. } => "macOS .app 应用包".to_string(),
        InstalledLayout::LinuxAppImage { .. } => "Linux AppImage".to_string(),
        InstalledLayout::NodeGlobal { .. } => "Node 全局包".to_string(),
        InstalledLayout::ExternalPkgManager { manager, .. } => {
            format!("{} 托管", manager.display_name())
        }
        InstalledLayout::None => "未安装".to_string(),
    }
}

/// Choose the asset to download for the current layout.
///
/// An explicit choice of a file for this OS is honoured as is; only a file
/// for another OS is refused (it can still be downloaded). Automatic updates
/// rank layout-compatible assets and prefer `previous_asset` (the file the
/// installed build came from) without ever filtering on it.
pub fn select_asset_for_plan<'a>(
    assets: &'a [ReleaseAsset],
    repo: &str,
    host: TargetHost,
    mode: InstallMode,
    layout: &InstalledLayout,
    explicit_asset_name: Option<&str>,
    previous_asset: Option<&str>,
) -> Result<&'a ReleaseAsset, PlanError> {
    if let Some(target_name) = explicit_asset_name {
        let asset = assets
            .iter()
            .find(|a| a.name == target_name)
            .ok_or_else(|| PlanError::AssetNotFound(format!("未找到指定资产: {target_name}")))?;
        if mode == InstallMode::Update
            && !matches!(layout, InstalledLayout::None)
            && !asset_matches_host_os(asset, host)
        {
            return Err(PlanError::NoCompatibleAsset(format!(
                "所选文件（{}）不是当前操作系统的安装包，无法安装；仍可仅下载",
                asset.name
            )));
        }
        return Ok(asset);
    }

    if mode == InstallMode::Install || matches!(layout, InstalledLayout::None) {
        return yezi_assets::select_best_asset_for_repo_and_host(assets, repo, host).ok_or_else(
            || {
                PlanError::NoCompatibleAsset(
                    "该 Release 未提供适合当前设备的安装包；可在详情中选择文件仅下载".into(),
                )
            },
        );
    }

    let os_matches: Vec<&ReleaseAsset> = assets
        .iter()
        .filter(|a| asset_matches_host_os(a, host))
        .collect();
    if os_matches.is_empty() {
        return Err(PlanError::NoCompatibleAsset(
            "该 Release 未提供匹配当前操作系统的安装包资产".into(),
        ));
    }
    let os_candidates: Vec<&ReleaseAsset> = os_matches
        .iter()
        .copied()
        .filter(|a| {
            !matches!(layout, InstalledLayout::ExternalSingleBinary { .. })
                || yezi_assets::DetectedArch::parse_exact(&a.arch).is_some_and(|arch| {
                    arch == host.arch
                        || arch == yezi_assets::DetectedArch::Universal
                        || host.supports_guest(arch)
                })
        })
        .collect();
    if os_candidates.is_empty() {
        return Err(PlanError::NoCompatibleAsset(
            "该 Release 的本系统安装包不适配当前 CPU 架构；可在详情中选择文件仅下载".into(),
        ));
    }

    let compatible: Vec<(&ReleaseAsset, i32)> = os_candidates
        .iter()
        .filter_map(|&a| {
            let bonus = affinity_bonus_for_layout(a, host, layout)?;
            let base = yezi_assets::score_asset_for_repo_and_host(a, repo, host);
            Some((a, base + bonus))
        })
        .collect();

    if compatible.is_empty() {
        let mut available_kinds: Vec<String> = Vec::new();
        for a in &os_candidates {
            if !available_kinds.contains(&a.kind) {
                available_kinds.push(a.kind.clone());
            }
        }
        return Err(PlanError::IncompatibleUpdateFormat {
            current_family: layout_family_label(layout),
            available_kinds,
        });
    }

    yezi_assets::rank::choose_ranked_preferring(compatible, repo, previous_asset).ok_or_else(|| {
        PlanError::NoCompatibleAsset("无法确定与原安装匹配的构建，请在详情中选择文件".into())
    })
}

/// Windows `.exe` 下载后最终裁决（PE 安装器签名 + CUI 子系统 + 当前布局联合判定，参见 ADR-0035）。
pub fn resolve_exe_disposition(
    filename: &str,
    asset_kind: &AssetKind,
    inspection: &ExeInspection,
    mode: InstallMode,
    layout: &InstalledLayout,
) -> ExeDisposition {
    let lower = filename.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(lower.as_str());

    if inspection.has_installer_signature()
        || (has_explicit_installer_keyword(stem)
            && inspection.subsystem != super::pe_sniff::PeSubsystem::Cui)
    {
        return ExeDisposition::ExternalInstaller;
    }

    if *asset_kind == AssetKind::PortableBinary
        || inspection.subsystem == super::pe_sniff::PeSubsystem::Cui
    {
        return ExeDisposition::StandaloneBinary;
    }

    if mode == InstallMode::Update
        && matches!(
            layout,
            InstalledLayout::ExternalSingleBinary { .. }
                | InstalledLayout::ExternalDedicatedDir { .. }
                | InstalledLayout::YeziPortableDir { .. }
        )
    {
        return ExeDisposition::StandaloneBinary;
    }

    ExeDisposition::ExternalInstaller
}

/// 构建安装/更新计划所需输入参数。
#[derive(Debug, Clone, Copy)]
pub struct PlanInput<'a> {
    pub app_id: &'a str,
    pub mode: InstallMode,
    pub layout: &'a InstalledLayout,
    pub asset: &'a ReleaseAsset,
    pub exe_disposition: Option<ExeDisposition>,
    pub host: TargetHost,
    pub custom_install_dir: Option<&'a str>,
    pub portable_dir: Option<&'a str>,
    pub default_macos_apps_dir: Option<&'a Path>,
    pub explicit_asset_selected: bool,
}

/// 将 `InstallMode::Auto` 归一化为具体的 `Install` 或 `Update`。
pub fn resolve_effective_mode(
    mode: InstallMode,
    has_existing: bool,
    has_custom_install_dir: bool,
    explicit_asset_selected: bool,
) -> InstallMode {
    match mode {
        InstallMode::Auto => {
            if has_existing && !has_custom_install_dir && !explicit_asset_selected {
                InstallMode::Update
            } else {
                InstallMode::Install
            }
        }
        other => other,
    }
}

/// 下载前零网络门禁与分流：处理 `NodeGlobal` 原地升级与 `ExternalPkgManager` 受管拦截。
pub fn pre_download_plan(
    app_id: &str,
    effective_mode: InstallMode,
    layout: &InstalledLayout,
    _has_custom_install_dir: bool,
    explicit_asset_selected: bool,
) -> Result<Option<InstallPlan>, PlanError> {
    if effective_mode != InstallMode::Update {
        return Ok(None);
    }
    match layout {
        InstalledLayout::NodeGlobal { .. } if !explicit_asset_selected => Ok(Some(InstallPlan {
            mode: effective_mode,
            strategy: InstallStrategy::NodePmUpgrade,
            target_scope: InstallScope::NodePm,
            target_method: "node_pm".to_string(),
        })),
        InstalledLayout::ExternalPkgManager {
            manager,
            package_hint,
            ..
        } => {
            let fallback = app_id.rsplit('/').next().unwrap_or(app_id);
            Err(PlanError::BlockedByExternalPm {
                manager: *manager,
                suggested_command: manager
                    .suggested_upgrade_command(package_hint.as_deref(), fallback),
            })
        }
        _ => Ok(None),
    }
}

/// 综合模式、现有布局、所选资产与 `.exe` PE 嗅探结果生成可执行计划。
pub fn build_install_plan(input: PlanInput<'_>) -> Result<InstallPlan, PlanError> {
    let PlanInput {
        app_id,
        mode,
        layout,
        asset,
        exe_disposition,
        host,
        custom_install_dir,
        portable_dir,
        default_macos_apps_dir,
        explicit_asset_selected,
    } = input;

    let mut effective_mode = resolve_effective_mode(
        mode,
        !matches!(layout, InstalledLayout::None),
        custom_install_dir.is_some(),
        explicit_asset_selected,
    );

    if let Some(early_plan) = pre_download_plan(
        app_id,
        effective_mode,
        layout,
        custom_install_dir.is_some(),
        explicit_asset_selected,
    )? {
        return Ok(early_plan);
    }

    let raw_kind = AssetKind::from_str_opt(&asset.kind).unwrap_or(AssetKind::Other);
    let effective_kind =
        if host.os == DetectedOs::Windows && asset.name.to_ascii_lowercase().ends_with(".exe") {
            match exe_disposition {
                Some(ExeDisposition::StandaloneBinary) => AssetKind::PortableBinary,
                Some(ExeDisposition::ExternalInstaller) => AssetKind::SetupExe,
                None => raw_kind,
            }
        } else {
            raw_kind
        };

    // An explicitly chosen file of another packaging family is a new install
    // beside the old one, not an in-place replacement. Automatic updates of
    // an incompatible family still fail with a format mismatch below.
    if effective_mode == InstallMode::Update
        && !layout_accepts_update(layout, &effective_kind, host)
    {
        if explicit_asset_selected {
            effective_mode = InstallMode::Install;
        } else {
            return Err(PlanError::IncompatibleUpdateFormat {
                current_family: layout_family_label(layout),
                available_kinds: vec![effective_kind.as_str().into()],
            });
        }
    }

    if effective_mode == InstallMode::Update {
        match layout {
            InstalledLayout::ExternalSingleBinary { binary_path, .. } => {
                return match effective_kind {
                    AssetKind::PortableBinary => Ok(InstallPlan {
                        mode: effective_mode,
                        strategy: InstallStrategy::InPlaceSingleBinary {
                            target_file: binary_path.clone(),
                        },
                        target_scope: InstallScope::ExternalInplace,
                        target_method: AssetKind::PortableBinary.as_str().to_string(),
                    }),
                    AssetKind::PortableZip | AssetKind::PortableTarball => Ok(InstallPlan {
                        mode: effective_mode,
                        strategy: InstallStrategy::InPlaceSingleBinaryFromArchive {
                            target_file: binary_path.clone(),
                            archive_kind: effective_kind.clone(),
                        },
                        target_scope: InstallScope::ExternalInplace,
                        target_method: effective_kind.as_str().to_string(),
                    }),
                    _ => Err(PlanError::IncompatibleUpdateFormat {
                        current_family: layout_family_label(layout),
                        available_kinds: vec![effective_kind.as_str().to_string()],
                    }),
                };
            }
            InstalledLayout::ExternalDedicatedDir {
                app_dir,
                entry_path,
            } => {
                return match effective_kind {
                    AssetKind::PortableBinary => Ok(InstallPlan {
                        mode: effective_mode,
                        strategy: InstallStrategy::InPlaceSingleBinary {
                            target_file: entry_path.clone(),
                        },
                        target_scope: InstallScope::ExternalInplace,
                        target_method: AssetKind::PortableBinary.as_str().to_string(),
                    }),
                    AssetKind::PortableZip | AssetKind::PortableTarball => Ok(InstallPlan {
                        mode: effective_mode,
                        strategy: InstallStrategy::OverlayExternalDedicatedDir {
                            target_dir: app_dir.clone(),
                            existing_entry: entry_path.clone(),
                            archive_kind: effective_kind.clone(),
                        },
                        target_scope: InstallScope::ExternalInplace,
                        target_method: effective_kind.as_str().to_string(),
                    }),
                    _ => Err(PlanError::IncompatibleUpdateFormat {
                        current_family: layout_family_label(layout),
                        available_kinds: vec![effective_kind.as_str().to_string()],
                    }),
                };
            }
            InstalledLayout::YeziPortableDir { app_dir, .. } => {
                if effective_kind == AssetKind::AppImage {
                    let existing_file = match layout {
                        InstalledLayout::YeziPortableDir { entry_path, .. }
                            if entry_path
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("appimage")) =>
                        {
                            entry_path.clone()
                        }
                        _ => cross_join(app_dir, &clean_portable_binary_name(&asset.name)),
                    };
                    return Ok(InstallPlan {
                        mode: effective_mode,
                        strategy: InstallStrategy::LinuxAppImagePlace {
                            target_file: existing_file,
                            is_upgrade: true,
                        },
                        target_scope: InstallScope::YeziPortable,
                        target_method: AssetKind::AppImage.as_str().to_string(),
                    });
                }
                return Ok(InstallPlan {
                    mode: effective_mode,
                    strategy: InstallStrategy::YeziPortableDir {
                        app_dir: app_dir.clone(),
                        asset_kind: effective_kind.clone(),
                        create_shortcut: false,
                        is_upgrade: true,
                    },
                    target_scope: InstallScope::YeziPortable,
                    target_method: effective_kind.as_str().to_string(),
                });
            }
            InstalledLayout::MacAppBundle {
                bundle_path,
                parent_dir,
                is_yezi_managed,
            } => {
                let scope = if *is_yezi_managed {
                    InstallScope::MacosApp
                } else {
                    InstallScope::ExternalInplace
                };
                return Ok(InstallPlan {
                    mode: effective_mode,
                    strategy: InstallStrategy::MacAppBundleSwap {
                        target_parent_dir: parent_dir.clone(),
                        existing_bundle: Some(bundle_path.clone()),
                        source_kind: effective_kind.clone(),
                    },
                    target_scope: scope,
                    target_method: effective_kind.as_str().to_string(),
                });
            }
            InstalledLayout::LinuxAppImage {
                file_path,
                is_yezi_managed,
            } => {
                let scope = if *is_yezi_managed {
                    InstallScope::YeziPortable
                } else {
                    InstallScope::ExternalInplace
                };
                return Ok(InstallPlan {
                    mode: effective_mode,
                    strategy: InstallStrategy::LinuxAppImagePlace {
                        target_file: file_path.clone(),
                        is_upgrade: true,
                    },
                    target_scope: scope,
                    target_method: AssetKind::AppImage.as_str().to_string(),
                });
            }
            InstalledLayout::SystemInstaller { install_path, .. } => {
                if host.os == DetectedOs::MacOS && effective_kind == AssetKind::Dmg {
                    let (target_parent_dir, existing_bundle) =
                        if let Some((bundle_path, parent_dir)) =
                            extract_mac_app_bundle(install_path)
                        {
                            (parent_dir, Some(bundle_path))
                        } else {
                            let parent = default_macos_apps_dir
                                .map(Path::to_path_buf)
                                .unwrap_or_else(|| PathBuf::from("/Applications"));
                            (parent, None)
                        };
                    return Ok(InstallPlan {
                        mode: effective_mode,
                        strategy: InstallStrategy::MacAppBundleSwap {
                            target_parent_dir,
                            existing_bundle,
                            source_kind: AssetKind::Dmg,
                        },
                        target_scope: InstallScope::MacosApp,
                        target_method: AssetKind::Dmg.as_str().to_string(),
                    });
                }
                return Ok(InstallPlan {
                    mode: effective_mode,
                    strategy: InstallStrategy::ExternalInstaller {
                        kind: effective_kind.clone(),
                        existing_install_path: (!install_path.as_os_str().is_empty())
                            .then(|| install_path.clone()),
                        verify_static_version: true,
                    },
                    target_scope: InstallScope::SystemInstaller,
                    target_method: effective_kind.as_str().to_string(),
                });
            }
            InstalledLayout::None
            | InstalledLayout::NodeGlobal { .. }
            | InstalledLayout::ExternalPkgManager { .. } => {}
        }
    }

    // Fresh install (or explicit format/dir install)
    if host.os == DetectedOs::MacOS
        && (effective_kind == AssetKind::Dmg
            || is_explicit_mac_app_archive(&asset.name, &asset.kind, &asset.os))
    {
        let parent_dir = super::paths::macos_parent(custom_install_dir, default_macos_apps_dir);
        return Ok(InstallPlan {
            mode: effective_mode,
            strategy: InstallStrategy::MacAppBundleSwap {
                target_parent_dir: parent_dir,
                existing_bundle: None,
                source_kind: effective_kind.clone(),
            },
            target_scope: InstallScope::MacosApp,
            target_method: effective_kind.as_str().to_string(),
        });
    }

    let effective_base = custom_install_dir.or(portable_dir);
    let fresh_app_dir = super::paths::fresh_app_dir(app_id, effective_base);
    if effective_kind == AssetKind::AppImage {
        if !super::paths::vacant(&fresh_app_dir) {
            return Err(PlanError::InvalidState(
                "目标目录已存在其他内容，请选择其他便携父目录".into(),
            ));
        }
        let clean_name = clean_appimage_name(&asset.name);
        return Ok(InstallPlan {
            mode: effective_mode,
            strategy: InstallStrategy::LinuxAppImagePlace {
                target_file: cross_join(&fresh_app_dir, &clean_name),
                is_upgrade: false,
            },
            target_scope: InstallScope::YeziPortable,
            target_method: AssetKind::AppImage.as_str().to_string(),
        });
    }

    if effective_kind.is_portable() {
        let create_shortcut =
            host.os == DetectedOs::Windows && effective_kind != AssetKind::PortableBinary;
        return Ok(InstallPlan {
            mode: effective_mode,
            strategy: InstallStrategy::YeziPortableDir {
                app_dir: fresh_app_dir,
                asset_kind: effective_kind.clone(),
                create_shortcut,
                is_upgrade: false,
            },
            target_scope: InstallScope::YeziPortable,
            target_method: effective_kind.as_str().to_string(),
        });
    }

    Ok(InstallPlan {
        mode: effective_mode,
        strategy: InstallStrategy::ExternalInstaller {
            kind: effective_kind.clone(),
            existing_install_path: None,
            verify_static_version: false,
        },
        target_scope: InstallScope::SystemInstaller,
        target_method: effective_kind.as_str().to_string(),
    })
}

/// Whether an in-place update of `layout` can consume an asset of `kind`.
fn layout_accepts_update(layout: &InstalledLayout, kind: &AssetKind, host: TargetHost) -> bool {
    let installer = matches!(
        kind,
        AssetKind::Msi | AssetKind::SetupExe | AssetKind::Pkg | AssetKind::Deb | AssetKind::Rpm
    );
    match layout {
        InstalledLayout::SystemInstaller { .. } if host.os == DetectedOs::Windows => {
            matches!(kind, AssetKind::SetupExe | AssetKind::Msi)
        }
        InstalledLayout::ExternalSingleBinary { .. }
        | InstalledLayout::ExternalDedicatedDir { .. } => {
            matches!(
                kind,
                AssetKind::PortableBinary | AssetKind::PortableZip | AssetKind::PortableTarball
            )
        }
        InstalledLayout::YeziPortableDir { .. }
        | InstalledLayout::MacAppBundle { .. }
        | InstalledLayout::LinuxAppImage { .. } => !installer,
        _ => true,
    }
}

/// 清洗 AppImage 文件名，保留 `.AppImage` 扩展名（如 `Obsidian-1.7.0-x86_64.AppImage` -> `Obsidian.AppImage`）。
pub fn clean_appimage_name(raw_filename: &str) -> String {
    let base = Path::new(raw_filename.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("app.AppImage")
        .replace(['/', '\\'], "");
    if base.len() > 9 && base[base.len() - 9..].eq_ignore_ascii_case(".appimage") {
        let stem = &base[..base.len() - 9];
        let cleaned = clean_portable_binary_name(stem);
        format!("{cleaned}.AppImage")
    } else {
        format!("{}.AppImage", clean_portable_binary_name(&base))
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
