pub mod custom_paths;
pub mod display_icon;
pub mod executable;
pub mod linked;
#[cfg(any(target_os = "linux", test))]
pub mod linux;
pub mod lnk_target;
pub mod macos;
pub mod matcher;
pub mod node_pm;
#[cfg(target_os = "linux")]
mod package_query;
pub mod paths;
pub mod registry;
pub mod scan_dirs;
mod scan_io;
pub mod types;
pub mod version;

#[cfg(test)]
mod matcher_eval_tests;
#[cfg(test)]
mod tests;

pub use types::{
    AppMatchResult, ConfidenceTier, ImportAppRequest, MatchReason, MatchedSourceCandidate, NodePm,
    ScanConfig, ScanOutcome, ScannedRawApp, SourceKind,
};

use yezi_model::path_utils;

pub struct AppScanner;

impl AppScanner {
    /// 扫描系统已安装应用列表
    pub fn scan_system_apps() -> Vec<ScannedRawApp> {
        Self::system_with(&executable::ScanContext::default())
    }
    fn system_with(ctx: &executable::ScanContext) -> Vec<ScannedRawApp> {
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = ctx;
        #[cfg(target_os = "windows")]
        {
            Self::scan_windows_registry(ctx)
        }
        #[cfg(target_os = "linux")]
        {
            Self::scan_linux_with(ctx)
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

    /// 联合发现：系统原生源 + 内置 `portable_dir` 与 `shared_dir` + Node 全局包管理器 + 用户自定义扫描路径。
    /// 非 Node 来源之间按 `CoveredPaths` 去重；Node 包管理器条目只在彼此之间按包目录去重，
    /// 以便桌面版与 npm 版并存时都进入多源合并、供用户切换。
    /// `shared_dir` 里的链接最后处理：本体已由其他来源识别时不重复列出。
    pub fn scan_all_sources(
        portable_dir: Option<&std::path::Path>,
        shared_dir: Option<&std::path::Path>,
        custom_scan_dirs: &[std::path::PathBuf],
    ) -> Vec<ScannedRawApp> {
        Self::sources_with(
            portable_dir,
            shared_dir,
            custom_scan_dirs,
            Some(&executable::ScanContext::default()),
        )
    }
    fn sources_with(
        portable_dir: Option<&std::path::Path>,
        shared_dir: Option<&std::path::Path>,
        custom_scan_dirs: &[std::path::PathBuf],
        system: Option<&executable::ScanContext>,
    ) -> Vec<ScannedRawApp> {
        let mut sources = SourceAccumulator::new(system.map(Self::system_with).unwrap_or_default());
        sources.extend_placements(portable_dir, shared_dir);
        if system.is_some() {
            sources.extend(node_pm::scan_global_node_packages());
        }
        for dir in custom_scan_dirs {
            sources.extend(custom_paths::scan_custom_dir(dir));
        }
        if let Some(dir) = shared_dir {
            sources.extend_links(custom_paths::scan_shared_links(dir));
        }
        sources.out
    }

    /// 扫描全部来源的已安装应用并过滤已纳管条目，剔除导入路径在磁盘上不存在的来源。
    pub fn scan_unmanaged(
        catalog: &[yezi_model::CatalogItem],
        installed_ids: impl IntoIterator<Item = String>,
        portable_dir: Option<&std::path::Path>,
        shared_dir: Option<&std::path::Path>,
        custom_scan_dirs: &[std::path::PathBuf],
    ) -> ScanOutcome {
        let ctx = executable::ScanContext::default();
        // 壳层隔离测试只发现夹具目录，避免枚举宿主注册表和全局 Node 包。
        let system = (!cfg!(feature = "test-isolated-config")).then_some(&ctx);
        let scanned = Self::sources_with(portable_dir, shared_dir, custom_scan_dirs, system);
        let scanned_count = scanned.len();
        let unmanaged = Self::match_unmanaged_with(&scanned, catalog, installed_ids, &ctx)
            .into_iter()
            .filter_map(|m| Self::ensure_import_path(m, &ctx))
            .collect();
        ScanOutcome {
            scanned_count,
            unmanaged,
        }
    }

    /// 确保匹配结果的每个来源都带有磁盘上存在的导入路径：路径失效的来源被剔除，
    /// 主来源失效时由下一个有效来源顶上；全部失效返回 `None`。
    fn ensure_import_path(
        mut m: AppMatchResult,
        ctx: &executable::ScanContext,
    ) -> Option<AppMatchResult> {
        let alternatives = std::mem::take(&mut m.alternative_sources);
        let primary = m.primary_candidate();
        let repaired_primary = Self::ensure_candidate_import_path(primary, || {
            Self::resolve_installed_app_path_with_ctx(&m.name, &m.catalog_id, Some(&m.repo), ctx)
        });
        let mut valid: Vec<MatchedSourceCandidate> = repaired_primary
            .into_iter()
            .chain(
                alternatives
                    .into_iter()
                    .filter_map(|c| Self::ensure_candidate_import_path(c, || None)),
            )
            .collect();
        if valid.is_empty() {
            return None;
        }
        m.set_primary(valid.remove(0));
        m.alternative_sources = valid;
        Some(m)
    }

    /// 单个来源的导入路径校验：主程序或安装目录存在即保留；Node 包要求包目录存在；
    /// 其余来源在两者都失效时尝试 `repair` 定位真实主程序。
    fn ensure_candidate_import_path(
        mut c: MatchedSourceCandidate,
        repair: impl FnOnce() -> Option<String>,
    ) -> Option<MatchedSourceCandidate> {
        let exists = |p: &str| {
            let p = version::unquote_path(p);
            !p.is_empty() && std::path::Path::new(p).exists()
        };
        let location_exists = c.scanned.install_location.as_deref().is_some_and(exists);
        if c.scanned.source_kind == Some(SourceKind::SharedDir)
            || c.scanned.source_kind.is_some_and(SourceKind::is_node_pm)
        {
            return location_exists.then_some(c);
        }
        if c.resolved_executable_path.as_deref().is_some_and(exists) {
            return Some(c);
        }
        if location_exists {
            c.resolved_executable_path = None;
            return Some(c);
        }
        let repaired = repair()?;
        if c.local_version.trim().is_empty() {
            c.local_version = Self::read_exe_version(&repaired).unwrap_or_default();
        }
        c.resolved_executable_path = Some(repaired);
        Some(c)
    }
}

/// 多源扫描结果的累加与去重。
struct SourceAccumulator {
    out: Vec<ScannedRawApp>,
    covered: registry::CoveredPaths,
    seen_node_pkg_dirs: std::collections::HashSet<String>,
}

impl SourceAccumulator {
    /// 共享目录的直属文件是独立候选，不能先把整个目录登记为一个便携应用。
    fn extend_placements(
        &mut self,
        portable: Option<&std::path::Path>,
        shared: Option<&std::path::Path>,
    ) {
        let shared = shared.filter(|dir| custom_paths::is_usable_shared_dir(dir));
        // 共享目录也可能在某个便携应用的子目录中。先登记准确的文件，避免
        // 祖先的覆盖索引吞掉整个子树，仍可收录父目录中另一独立的便携程序。
        if let Some(dir) = shared {
            self.extend(custom_paths::scan_shared_dir(dir));
        }
        if let Some(base) = portable {
            let key = |dir: &std::path::Path| path_utils::shared_dir_key(dir, cfg!(windows));
            let shared_root = shared.map(key);
            self.extend(
                custom_paths::scan_portable_dir(base)
                    .into_iter()
                    .filter(|app| {
                        !app.install_location
                            .as_deref()
                            .zip(shared_root.as_ref())
                            .is_some_and(|(dir, root)| key(std::path::Path::new(dir)) == *root)
                    }),
            );
        }
    }

    fn new(system_apps: Vec<ScannedRawApp>) -> Self {
        Self {
            covered: registry::CoveredPaths::from_apps(&system_apps),
            out: system_apps,
            seen_node_pkg_dirs: std::collections::HashSet::new(),
        }
    }

    fn extend(&mut self, apps: impl IntoIterator<Item = ScannedRawApp>) {
        for app in apps {
            self.push(app);
        }
    }

    /// 按本体的真实位置去重：其他来源登记的目录自己也可能是链接（如 Scoop 的 `current`）。
    fn extend_links(&mut self, links: Vec<ScannedRawApp>) {
        if links.is_empty() {
            return;
        }
        let real = |path: &Option<String>| {
            let path = std::fs::canonicalize(version::unquote_path(path.as_deref()?)).ok()?;
            Some(path_utils::strip_verbatim_drive(path).display().to_string())
        };
        let mut covered = registry::CoveredPaths::default();
        for app in &self.out {
            covered.insert(&ScannedRawApp {
                install_location: real(&app.install_location),
                display_icon: app
                    .display_icon
                    .as_deref()
                    .and_then(AppScanner::clean_display_icon)
                    .and_then(|icon| real(&Some(icon.display().to_string()))),
                ..Default::default()
            });
        }
        self.out.extend(links.into_iter().filter(|app| {
            !app.link_target
                .as_deref()
                .is_some_and(|target| covered.covers(target))
        }));
    }

    fn push(&mut self, app: ScannedRawApp) {
        if app.source_kind.is_some_and(SourceKind::is_node_pm) {
            let key = app
                .install_location
                .as_deref()
                .map(version::normalize_path)
                .unwrap_or_default();
            if key.is_empty() || self.seen_node_pkg_dirs.insert(key) {
                self.out.push(app);
            }
            return;
        }
        let covered = |p: Option<&str>| p.is_some_and(|p| self.covered.covers(p));
        if !covered(app.install_location.as_deref()) && !covered(app.display_icon.as_deref()) {
            self.covered.insert(&app);
            self.out.push(app);
        }
    }
}
