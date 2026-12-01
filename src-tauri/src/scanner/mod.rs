pub mod custom_paths;
pub mod display_icon;
pub mod executable;
#[cfg(any(target_os = "linux", test))]
pub mod linux;
pub mod lnk_target;
#[cfg(any(target_os = "macos", test))]
pub mod macos;
pub mod matcher;
pub mod node_pm;
pub mod registry;
pub mod types;
pub mod version;

#[cfg(test)]
mod matcher_eval_tests;
#[cfg(test)]
mod tests;

pub use types::{
    AppMatchResult, ConfidenceTier, ImportAppRequest, MatchReason, MatchedSourceCandidate,
    ScanConfig, ScanOutcome, ScannedRawApp, SourceKind,
};

pub struct AppScanner;

impl AppScanner {
    /// 扫描系统已安装应用列表
    pub fn scan_system_apps() -> Vec<ScannedRawApp> {
        #[cfg(target_os = "windows")]
        {
            Self::scan_windows_registry()
        }
        #[cfg(target_os = "linux")]
        {
            Self::scan_linux_desktop()
        }
        #[cfg(target_os = "macos")]
        {
            Self::scan_macos_apps()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            Vec::new()
        }
    }

    /// 四源联合发现：系统原生源 + 内置 portable_dir + Node 全局包管理器 + 用户自定义扫描路径。
    pub fn scan_all_sources(
        portable_dir: Option<&std::path::Path>,
        custom_scan_dirs: &[std::path::PathBuf],
    ) -> Vec<ScannedRawApp> {
        let mut out = Self::scan_system_apps();
        let mut covered = registry::CoveredPaths::from_apps(&out);

        if let Some(p_dir) = portable_dir {
            for app in custom_paths::scan_portable_dir(p_dir) {
                let is_covered = app
                    .install_location
                    .as_deref()
                    .is_some_and(|loc| covered.covers(loc))
                    || app
                        .display_icon
                        .as_deref()
                        .is_some_and(|ico| covered.covers(ico));
                if !is_covered {
                    covered.insert(&app);
                    out.push(app);
                }
            }
        }

        // Node 全局包管理器保持与 Registry/PortableDir 独立，以便桌面版与 npm 版并存时供用户切换，
        // 仅在 Node 包管理器之间按规范包目录去重。
        let mut seen_node_pkg_dirs: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        for app in node_pm::scan_global_node_packages() {
            let key = app
                .install_location
                .as_deref()
                .map(version::normalize_path)
                .unwrap_or_default();
            if key.is_empty() || seen_node_pkg_dirs.insert(key) {
                out.push(app);
            }
        }

        for dir in custom_scan_dirs {
            for app in custom_paths::scan_custom_dir(dir) {
                let is_node_pm = matches!(
                    app.source_kind,
                    Some(
                        SourceKind::Npm
                            | SourceKind::Pnpm
                            | SourceKind::Yarn
                            | SourceKind::Bun
                    )
                );
                if is_node_pm {
                    let key = app
                        .install_location
                        .as_deref()
                        .map(version::normalize_path)
                        .unwrap_or_default();
                    if key.is_empty() || seen_node_pkg_dirs.insert(key) {
                        out.push(app);
                    }
                } else {
                    let is_covered = app
                        .install_location
                        .as_deref()
                        .is_some_and(|loc| covered.covers(loc))
                        || app
                            .display_icon
                            .as_deref()
                            .is_some_and(|ico| covered.covers(ico));
                    if !is_covered {
                        covered.insert(&app);
                        out.push(app);
                    }
                }
            }
        }

        out
    }

    /// 扫描全部四源已安装应用并过滤已纳管条目，剔除导入路径在磁盘上不存在的匹配。
    pub fn scan_unmanaged_with_sources(
        catalog: &[crate::github::CatalogItem],
        installed_ids: impl IntoIterator<Item = String>,
        portable_dir: Option<&std::path::Path>,
        custom_scan_dirs: &[std::path::PathBuf],
    ) -> ScanOutcome {
        let scanned = Self::scan_all_sources(portable_dir, custom_scan_dirs);
        let scanned_count = scanned.len();
        let unmanaged = Self::match_unmanaged(&scanned, catalog, installed_ids)
            .into_iter()
            .filter_map(Self::ensure_import_path)
            .collect();
        ScanOutcome {
            scanned_count,
            unmanaged,
        }
    }

    /// 扫描系统已安装应用并过滤已纳管条目，剔除导入路径在磁盘上不存在的匹配。
    pub fn scan_unmanaged(
        catalog: &[crate::github::CatalogItem],
        installed_ids: impl IntoIterator<Item = String>,
    ) -> ScanOutcome {
        Self::scan_unmanaged_with_sources(catalog, installed_ids, None, &[])
    }

    /// 确保匹配结果带有磁盘上存在的导入路径（保留已有或通过路径修复补齐，缺失返回 `None`）。
    fn ensure_import_path(mut m: AppMatchResult) -> Option<AppMatchResult> {
        let exists = |p: &str| {
            let p = version::unquote_path(p);
            !p.is_empty() && std::path::Path::new(p).exists()
        };
        m.alternative_sources.retain(|cand| {
            cand.resolved_executable_path.as_deref().is_some_and(exists)
                || cand.scanned.install_location.as_deref().is_some_and(exists)
        });
        let is_node_pm = matches!(
            m.scanned.source_kind,
            Some(SourceKind::Npm | SourceKind::Pnpm | SourceKind::Yarn | SourceKind::Bun)
        );
        if is_node_pm {
            if m.scanned.install_location.as_deref().is_some_and(exists) {
                return Some(m);
            }
            return None;
        }
        if m.resolved_executable_path.as_deref().is_some_and(exists) {
            return Some(m);
        }
        if m.scanned.install_location.as_deref().is_some_and(exists) {
            m.resolved_executable_path = None;
            return Some(m);
        }
        let repaired = Self::resolve_installed_app_path(&m.name, &m.catalog_id, Some(&m.repo))?;
        if m.local_version.trim().is_empty() {
            m.local_version = Self::read_exe_version(&repaired).unwrap_or_default();
        }
        m.resolved_executable_path = Some(repaired);
        Some(m)
    }
}
