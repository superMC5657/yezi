use crate::models::{InstallScope, InstalledApp};
use crate::scanner::scan_dirs::{self, CustomScanDirEntry};
use crate::scanner::NodePm;
use crate::AppState;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 同一运行实例可以同时保留多轮扫描结果。旧版请求以及优先显示的系统来源
/// 可能没有共享标记。这些目录只用于拒绝过期请求，不能授予单文件操作权限。
#[derive(Default)]
pub(crate) struct SharedScanRoots(std::sync::Mutex<std::collections::BTreeSet<PathBuf>>);

impl SharedScanRoots {
    pub(super) fn remember(&self, dir: &Path) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(shared_key(dir));
    }

    fn scanned(&self, inputs: &ScanInputs) {
        let mut roots = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // A new custom scan makes this root available as an ordinary source.
        // Requests explicitly marked shared still have to match the live setting.
        for dir in &inputs.custom {
            roots.remove(&shared_key(dir));
        }
        roots.insert(shared_key(&inputs.shared));
    }

    fn contains(&self, dir: &Path) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&shared_key(dir))
    }
}

fn shared_key(dir: &Path) -> PathBuf {
    yezi_model::path_utils::shared_dir_key(dir, cfg!(windows))
}

/// 记录路径自身的父目录写法，避免 Windows 扩展盘符前缀在后续规划时失配。
pub(super) fn shared_parent<'a>(entry: &'a Path, dir: &Path) -> Option<&'a Path> {
    let parent = entry.parent()?;
    (parent == dir || shared_key(parent) == shared_key(dir)).then_some(parent)
}

fn stored_custom_scan_dirs(state: &AppState) -> crate::AppResult<Vec<String>> {
    let db = state.db()?;
    Ok(scan_dirs::parse_stored(
        db.get_setting("custom_scan_dirs")?.as_deref(),
    ))
}

pub(crate) fn list_custom_scan_dirs_inner(
    state: &AppState,
) -> crate::AppResult<Vec<CustomScanDirEntry>> {
    Ok(scan_dirs::entries_with_existence(&stored_custom_scan_dirs(
        state,
    )?))
}

/// 只应用界面本次增删的路径。读取最新列表与合并写入处在同一事务内，
/// 以免覆盖备份恢复、另一扇窗口或另一进程刚刚写入的目录。
pub fn save_custom_scan_dirs(
    state: &AppState,
    dirs: &[String],
    previous: &[String],
) -> crate::AppResult<Vec<CustomScanDirEntry>> {
    let normalized = {
        let db = state.db()?;
        db.with_immediate_app_transaction(|| {
            let raw = db.get_setting("custom_scan_dirs")?;
            let mut current: Vec<String> = serde_json::from_str(raw.as_deref().unwrap_or("[]"))?;
            current.retain(|path| !previous.contains(path) || dirs.contains(path));
            current.extend(dirs.iter().filter(|path| !previous.contains(path)).cloned());
            let normalized =
                scan_dirs::validate_and_normalize(&current).map_err(crate::AppError::new)?;
            db.set_setting("custom_scan_dirs", &serde_json::to_string(&normalized)?)?;
            Ok(normalized)
        })?
    };
    Ok(scan_dirs::entries_with_existence(&normalized))
}

pub fn list_custom_scan_dirs(state: &AppState) -> crate::AppResult<Vec<CustomScanDirEntry>> {
    list_custom_scan_dirs_inner(state)
}

/// 用户设置的便携根目录（未设置时为空）。
fn configured_portable_dir(state: &AppState) -> Option<String> {
    configured_dir(state, "portable_dir")
}

fn configured_dir(state: &AppState, key: &str) -> Option<String> {
    let db = state.db().ok()?;
    db.get_setting(key)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 本轮扫描读取的目录。
struct ScanInputs {
    /// 便携版目录与共享目录跟随设置，未设置时取默认位置
    portable: std::path::PathBuf,
    shared: std::path::PathBuf,
    /// 当前存在的自定义扫描路径
    custom: Vec<std::path::PathBuf>,
}

fn resolve_scan_inputs(state: &AppState) -> ScanInputs {
    let portable = configured_portable_dir(state);
    let shared =
        crate::installer::paths::shared_dir(configured_dir(state, "shared_dir").as_deref());
    let custom = stored_custom_scan_dirs(state)
        .map(|dirs| scan_dirs::existing_scan_roots(&dirs))
        .unwrap_or_default();
    ScanInputs {
        portable: crate::installer::paths::portable_base_dir(portable.as_deref()),
        shared,
        custom,
    }
}

/// 失效链接可单独取消管理，不进入安装列表或可勾选的扫描结果。
#[derive(Clone, Debug, serde::Serialize)]
pub struct UnavailableLink {
    pub app_id: String,
    pub app_name: String,
    pub install_path: String,
    pub installation_id: String,
}

pub fn list_unavailable_links(state: &AppState) -> crate::AppResult<Vec<UnavailableLink>> {
    let mut links = {
        let db = state.db()?;
        db.get_managed_records()?
            .into_iter()
            .filter(InstalledApp::is_self_managed)
            .map(|app| {
                let installation_id = db.installation(&app.app_id)?.installation_id;
                Ok(UnavailableLink {
                    app_id: app.app_id,
                    app_name: app.app_name,
                    install_path: app.install_path,
                    installation_id,
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    links.retain(|link| !link_available(&link.install_path));
    Ok(links)
}

fn link_available(path: &str) -> bool {
    crate::scanner::linked::resolve(Path::new(crate::scanner::version::unquote_path(path)))
        .is_some()
}

pub fn forget_unavailable_link(
    state: &AppState,
    app_id: &str,
    installation_id: &str,
) -> crate::AppResult<bool> {
    let id = super::require_app_id(app_id)?;
    let stale = "链接已恢复或管理记录已变化，请重新扫描";
    let guard = state.install_locks.try_acquire(&id)?;
    let app = state
        .db()?
        .get_managed_record(&id)?
        .filter(InstalledApp::is_self_managed)
        .ok_or(stale)?;
    // 只移除这一安装实例的数据库记录。锁定链接目标会让循环链接和
    // 不再可访问的目录永远无法取消管理。
    if link_available(&app.install_path) {
        return Err(stale.into());
    }
    let db = state.db()?;
    db.with_immediate_app_transaction(|| {
        if db.get_managed_record(&id)?.as_ref() != Some(&app)
            || db.installation(&id)?.installation_id != installation_id
        {
            return Err(stale.into());
        }
        guard.invalidate()?;
        Ok(crate::installer::managed::remove_managed(&db, &id)?)
    })
}

pub async fn scan_and_match_local_apps(
    state: Arc<AppState>,
) -> crate::AppResult<Vec<crate::scanner::AppMatchResult>> {
    // 注册表枚举 + 逐应用文件系统探测是慢 IO（冷盘秒级）：卸到 blocking 线程池，避免冻结主线程。
    let unmanaged = tokio::task::spawn_blocking(
        move || -> crate::AppResult<Vec<crate::scanner::AppMatchResult>> {
            let scan_start = std::time::Instant::now();
            let catalog_items = state.catalog.get_trusted_catalog_items();
            let installed_ids = state.db()?.reserved_import_ids()?;
            let dirs = resolve_scan_inputs(&state);

            let outcome = crate::scanner::AppScanner::scan_unmanaged(
                &catalog_items,
                installed_ids,
                Some(&dirs.portable),
                Some(&dirs.shared),
                &dirs.custom,
            );

            if dirs.shared
                == crate::installer::paths::shared_dir(
                    configured_dir(&state, "shared_dir").as_deref(),
                )
            {
                state.shared_scan_roots.scanned(&dirs);
            }
            let unmanaged = outcome.unmanaged;
            #[cfg(target_os = "linux")]
            let mut unmanaged = unmanaged;
            #[cfg(target_os = "linux")]
            for id in {
                let db = state.db()?;
                db.deb_entry_ids()?
            } {
                unmanaged.retain(|row| row.catalog_id != id);
                if state
                    .db()?
                    .get_managed_record(&id)?
                    .is_some_and(|row| row.is_self_managed())
                {
                    continue;
                }
                // One removed/unreadable package must not hide unrelated scan results.
                if let Ok(Some(row)) = crate::installer::deb_scanner_choices(state.as_ref(), &id) {
                    unmanaged.push(row);
                }
            }
            // 汇总一行 info：只记数量，不记路径/名称原文。
            let mut ev =
                crate::z_log::WideEvent::new("scanner", "scan done").with_started(scan_start);
            ev.field("scanned", outcome.scanned_count)
                .field("unmanaged", unmanaged.len());
            ev.info();

            Ok(unmanaged)
        },
    )
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))??;
    Ok(unmanaged)
}

/// 导入记录的纳管方式（决定 `install_method` / `asset_name` / 卸载命令的落库口径）。
enum ImportKind {
    NodePm { pm: NodePm, pkg: String },
    Portable,
    System,
}

impl ImportKind {
    /// 解析导入请求：Node 包管理器须带合法包名；`portable_zip` 只在路径确实落在 YeZi 自有便携隔离目录内时保留，
    /// 否则卸载时的便携清理会触及外部文件；其余一律按 `system_import` 纳管。
    fn resolve(
        req: &crate::scanner::ImportAppRequest,
        app_id: &str,
        portable_dir: Option<&str>,
    ) -> Result<Self, String> {
        let raw = req.install_method.as_deref().map(str::trim).unwrap_or("");
        if let Some(pm) = NodePm::from_method(raw) {
            let raw_pkg = req
                .package_name
                .as_deref()
                .ok_or_else(|| format!("{} 纳管导入缺少 package_name", app_id))?;
            let pkg = crate::scanner::node_pm::validate_npm_package_name(raw_pkg)?.to_string();
            return Ok(Self::NodePm { pm, pkg });
        }
        if raw.eq_ignore_ascii_case("portable_zip") {
            let install_path = req.install_path.as_deref().unwrap_or("");
            let path = std::path::Path::new(install_path.trim().trim_matches('"'));
            // A discovered AppImage is a user file even when it sits in a
            // directory YeZi would use for a managed portable installation.
            if cfg!(target_os = "linux")
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("appimage"))
            {
                return Ok(Self::System);
            }
            // 重新核对磁盘上的完整 ID，不能由前端传入的来源或目录名推断归属。
            let in_owned_dir =
                crate::installer::paths::resolve_id_bound_portable_dirs(app_id, portable_dir)
                    .iter()
                    .any(|owned| crate::installer::paths::is_owned_portable_dir(path, owned));
            if in_owned_dir {
                return Ok(Self::Portable);
            }
        }
        Ok(Self::System)
    }
}

fn normalize_node_pm_install_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let p = std::path::Path::new(trimmed);
    if p.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("package.json"))
    {
        if let Some(parent) = p.parent() {
            return parent.to_string_lossy().to_string();
        }
    }
    trimmed.to_string()
}

/// 按纳管来源确定的安装记录字段。
struct ImportedFields {
    install_method: String,
    install_scope: InstallScope,
    install_path: String,
    asset_name: String,
    asset_sha256: String,
    uninstall_command: Option<String>,
}

/// 预校验全部入站 `app_id` 并在未持有 SQLite 锁的前提下完成目录元数据查询与
/// 文件系统/注册表 `installed_at` 探测；任意 ID 非法立即中止，不产生部分写入。
fn prepare_import_records(
    apps: Vec<crate::scanner::ImportAppRequest>,
    now: i64,
    portable_dir: Option<&str>,
    mut lookup_icon: impl FnMut(&str) -> (Option<String>, Option<String>),
    mut resolve_installed_at: impl FnMut(&str, &str, &str) -> Option<i64>,
) -> Result<Vec<InstalledApp>, String> {
    // 1. 全量前置校验：任一 ID 或 Node PM 包名非法直接拒绝整批，避免慢 IO 探测与部分落库。
    let mut validated = Vec::with_capacity(apps.len());
    for req in apps {
        let app_id = super::require_app_id(&req.app_id)?;
        let kind = ImportKind::resolve(&req, &app_id, portable_dir)?;
        validated.push((app_id, kind, req));
    }

    // 2. 锁外构造待写入记录（含慢 IO 的 installed_at 回溯）。
    let mut records = Vec::with_capacity(validated.len());
    for (app_id, kind, req) in validated {
        let (icon, icon_bg) = lookup_icon(&app_id);
        let raw_install_path = req.install_path.unwrap_or_default();
        let fields = match kind {
            ImportKind::NodePm { pm, pkg } => {
                let uninst = req
                    .uninstall_command
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| pm.manual_uninstall_command(&pkg));
                ImportedFields {
                    install_method: pm.as_method().to_string(),
                    install_scope: InstallScope::NodePm,
                    install_path: normalize_node_pm_install_path(&raw_install_path),
                    asset_name: pkg,
                    asset_sha256: "package_manager_managed".to_string(),
                    uninstall_command: Some(uninst),
                }
            }
            ImportKind::Portable => ImportedFields {
                install_method: "portable_zip".to_string(),
                install_scope: InstallScope::YeziPortable,
                install_path: raw_install_path,
                asset_name: "portable_detected".to_string(),
                asset_sha256: "system_verified".to_string(),
                uninstall_command: req.uninstall_command,
            },
            ImportKind::System => ImportedFields {
                install_method: "system_import".to_string(),
                install_scope: InstallScope::for_system_import(req.uninstall_command.as_deref()),
                install_path: raw_install_path,
                asset_name: "system_detected".to_string(),
                asset_sha256: "system_verified".to_string(),
                uninstall_command: req.uninstall_command,
            },
        };
        let installed_at = req
            .installed_at
            .or_else(|| {
                if fields.install_scope == InstallScope::NodePm {
                    crate::scanner::AppScanner::detect_path_installed_at(&fields.install_path)
                } else {
                    resolve_installed_at(&req.app_name, &app_id, &fields.install_path)
                }
            })
            .unwrap_or(now);

        let version_source =
            if fields.install_scope != InstallScope::NodePm && req.version.trim().is_empty() {
                crate::models::VersionSource::Manual
            } else {
                crate::models::VersionSource::Auto
            };

        records.push(InstalledApp {
            app_id,
            app_name: req.app_name,
            version: req.version,
            version_source,
            installed_at,
            install_method: fields.install_method,
            install_scope: Some(fields.install_scope),
            install_path: fields.install_path,
            asset_name: fields.asset_name,
            asset_sha256: fields.asset_sha256,
            uninstall_command: fields.uninstall_command,
            icon,
            icon_bg,
        });
    }

    Ok(records)
}

/// 归属只看磁盘，扫描时的目标仅用来发现弹窗打开期间发生的变化。
fn mark_self_managed(
    app: &mut InstalledApp,
    shared_dir: &std::path::Path,
    scanned_shared: bool,
    expected_target: Option<&str>,
) -> Result<(), String> {
    let stale = "程序链接已失效或目标已变更，请重新扫描";
    let link = std::path::Path::new(crate::scanner::version::unquote_path(&app.install_path));
    let shared = app.install_method == "system_import" && shared_parent(link, shared_dir).is_some();
    if scanned_shared
        && (!shared
            || (expected_target.is_none()
                && !crate::scanner::custom_paths::is_shared_program(shared_dir, link)))
    {
        return Err("共享目录或程序已变更，请重新扫描".into());
    }
    let Some(program) = shared
        .then(|| crate::scanner::linked::resolve(link))
        .flatten()
    else {
        if expected_target.is_some() || (shared && link.is_symlink()) {
            return Err(stale.into());
        }
        return Ok(());
    };
    if expected_target.is_some_and(|expected| program.target != std::path::Path::new(expected)) {
        return Err(stale.into());
    }
    if !program.version.is_empty() {
        app.version = program.version;
        app.version_source = crate::models::VersionSource::Auto;
    }
    app.install_method = InstallScope::SelfManaged.as_str().to_string();
    app.install_scope = Some(InstallScope::SelfManaged);
    app.asset_sha256 = String::new();
    app.uninstall_command = None;
    Ok(())
}

/// 在单一 `IMMEDIATE` 事务内原子提交全部导入记录。
#[cfg(test)]
fn commit_imported_apps(
    db: &crate::db::Database,
    records: &[InstalledApp],
    expected: &std::collections::BTreeMap<String, i64>,
) -> rusqlite::Result<usize> {
    let shared = crate::installer::paths::shared_dir(db.get_setting("shared_dir")?.as_deref());
    commit_imported_with_evidence(
        db,
        records,
        expected,
        &shared,
        &Default::default(),
        |_, _| Ok(()),
    )
}
fn commit_imported_with_evidence(
    db: &crate::db::Database,
    records: &[InstalledApp],
    expected: &std::collections::BTreeMap<String, i64>,
    shared_dir: &std::path::Path,
    evidence: &std::collections::BTreeMap<String, String>,
    after: impl Fn(&crate::db::Database, &InstalledApp) -> rusqlite::Result<()>,
) -> rusqlite::Result<usize> {
    if records.is_empty() {
        return Ok(0);
    }
    db.with_immediate_transaction(|| {
        // 文件探测和包凭据准备在事务外完成，设置页或另一实例可能已经切换目录。
        if crate::installer::paths::shared_dir(db.get_setting("shared_dir")?.as_deref())
            != shared_dir
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        for app in records {
            let revision = db.installation_revision(&app.app_id)?;
            if expected.get(&app.app_id) != Some(&revision)
                || db
                    .get_managed_record(&app.app_id)?
                    .is_some_and(|row| row.is_self_managed())
            {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }
        let mut count = 0usize;
        for installed in records {
            crate::installer::managed::record_installed(db, installed)?;
            let entry = std::path::Path::new(crate::scanner::version::unquote_path(
                &installed.install_path,
            ));
            if installed.install_method == "system_import"
                && installed.install_scope == Some(InstallScope::ExternalInplace)
                && !evidence.contains_key(&installed.app_id)
            {
                if let Some(parent) = shared_parent(entry, shared_dir) {
                    // 写来源会推进安装代次，包凭据只能绑定到最终代次。
                    db.record_shared_import_dir(&installed.app_id, &parent.to_string_lossy())?;
                }
            }
            #[cfg(target_os = "linux")]
            if let Some(proof) = evidence.get(&installed.app_id) {
                crate::installer::managed::save_receipt(db, installed, proof)?;
            }
            after(db, installed)?;
            count += 1;
        }
        Ok(count)
    })
}

pub async fn import_matched_apps(
    state: Arc<AppState>,
    apps: Vec<crate::scanner::ImportAppRequest>,
) -> crate::AppResult<usize> {
    import_matched_apps_on(state, apps, cfg!(target_os = "macos")).await
}

pub(crate) async fn import_matched_apps_on(
    state: Arc<AppState>,
    apps: Vec<crate::scanner::ImportAppRequest>,
    normalize_macos_bundles: bool,
) -> crate::AppResult<usize> {
    #[cfg(target_os = "linux")]
    {
        use crate::installer::InstallerHost;
        let probe = state.package_probe();
        import_matched_apps_impl(
            state,
            apps,
            normalize_macos_bundles,
            Default::default(),
            probe,
        )
        .await
    }
    #[cfg(not(target_os = "linux"))]
    import_matched_apps_impl(state, apps, normalize_macos_bundles).await
}

pub(crate) async fn import_matched_apps_impl(
    state: Arc<AppState>,
    mut apps: Vec<crate::scanner::ImportAppRequest>,
    normalize_macos_bundles: bool,
    #[cfg(target_os = "linux")] rpm_reader: crate::installer::engine::ExternalEvidenceReader,
    #[cfg(target_os = "linux")] rpm_probe: fn(&str) -> Option<Option<crate::installer::AssetKind>>,
) -> crate::AppResult<usize> {
    // 逐应用文件系统探测（installed_at 回溯）是慢 IO：与扫描同姿势卸 blocking 线程池，
    // 并在获取全局 SQLite 锁之前完成全部校验与探测，最后在单事务内原子落库。
    let imported_count = tokio::task::spawn_blocking(move || -> crate::AppResult<usize> {
        if apps.is_empty() {
            return Ok(0);
        }
        let shared_dir =
            crate::installer::paths::shared_dir(state.db()?.get_setting("shared_dir")?.as_deref());
        // Normalize before snapshotting and locking, so persistence and lock identity agree.
        if normalize_macos_bundles {
            for app in &mut apps {
                if let Some(path) = app.install_path.as_deref().map(std::path::Path::new) {
                    if path.ancestors().any(|p| {
                        p.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                    }) {
                        app.install_path = Some(
                            yezi_scanner::macos::verified_scanned_bundle(path)
                                .ok_or("应用包的主程序与描述不符，请重新扫描")?
                                .to_string_lossy()
                                .into_owned(),
                        );
                        // The actual macOS scanner discovers a bundle, not an
                        // uninstall program. Keep this record update-only.
                        app.uninstall_command = None;
                    }
                }
            }
        }
        let now = crate::now_secs();
        // Snapshot before any slow source/metadata lookup. A tombstone also
        // distinguishes absent -> installed -> absent in another runtime.
        struct Source {
            path: String,
            shared: bool,
            expected_target: Option<String>,
        }
        let mut sources = std::collections::BTreeMap::new();
        for req in &apps {
            let id = super::require_app_id(&req.app_id)?;
            let path = req.install_path.clone().unwrap_or_default();
            let shared = req
                .install_method
                .as_deref()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("shared_dir"));
            let source = Source {
                path,
                shared,
                expected_target: req.expected_link_target.clone(),
            };
            if sources.insert(id, source).is_some() {
                return Err("不能重复导入同一应用".into());
            }
        }
        let expected = {
            let db = state.db()?;
            let mut expected = std::collections::BTreeMap::new();
            for id in sources.keys() {
                let revision = db.installation_revision(id)?;
                if db
                    .get_managed_record(id)?
                    .is_some_and(|row| row.is_self_managed())
                {
                    return Err("已有自行更新的管理记录，请先取消管理后再重新扫描".into());
                }
                expected.insert(id.clone(), revision);
            }
            expected
        };
        let acquire = || -> Result<_, String> {
            let guard = state
                .install_locks
                .try_acquire(sources.keys().next().ok_or("未选择应用")?)?;
            for (id, source) in &sources {
                guard.lock_app(id)?;
                guard.lock_path(std::path::Path::new(crate::scanner::version::unquote_path(
                    &source.path,
                )))?;
            }
            Ok(guard)
        };
        let before = acquire()?.revision()?;
        let portable_dir = configured_portable_dir(&state);
        #[cfg(target_os = "linux")]
        let selections = apps
            .iter()
            .map(|app| {
                (
                    app.app_id.clone(),
                    (app.package_name.clone(), app.deb_entry_choice.clone()),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut records = prepare_import_records(
            apps,
            now,
            portable_dir.as_deref(),
            |app_id| {
                state
                    .catalog
                    .get_catalog_item(app_id)
                    .map(|cat| (Some(cat.icon), Some(cat.icon_bg)))
                    .unwrap_or((None, None))
            },
            crate::scanner::AppScanner::resolve_app_installed_at,
        )?;
        let guard = acquire()?;
        let stale = "准备导入时安装状态已变更，请重新扫描";
        if guard.revision()? != before {
            return Err(stale.into());
        }
        for app in &mut records {
            guard.lock_installed(app)?;
            let source = sources.get(&app.app_id).ok_or(stale)?;
            let entry = std::path::Path::new(crate::scanner::version::unquote_path(&source.path));
            if app.install_method == "system_import"
                && crate::scanner::custom_paths::is_uv_launcher(entry)
            {
                return Err("这是 uv 工具启动器，请用 uv 管理该工具".into());
            }
            // 同路径的注册表等来源可能优先显示，也兼容未标记来源的旧请求。
            if app.install_method == "system_import"
                && shared_parent(entry, &shared_dir).is_none()
                && entry
                    .parent()
                    .is_some_and(|parent| state.shared_scan_roots.contains(parent))
            {
                return Err("程序来自先前的共享目录，请核对共享目录设置后重新扫描".into());
            }
            mark_self_managed(
                app,
                &shared_dir,
                source.shared,
                source.expected_target.as_deref(),
            )?;
        }
        guard.invalidate()?;
        #[allow(unused_mut)]
        let mut evidence = std::collections::BTreeMap::new();
        #[cfg(target_os = "linux")]
        let mut choices = std::collections::BTreeMap::new();
        #[cfg(target_os = "linux")]
        let mut rpm_bindings = std::collections::BTreeMap::new();
        #[cfg(target_os = "linux")]
        for app in &mut records {
            let (package, selector) = selections
                .get(&app.app_id)
                .map(|(name, key)| (name.as_deref(), key.as_deref()))
                .unwrap_or_default();
            if package.is_none() && selector.is_none() {
                if let Some(binding) =
                    crate::installer::rpm_deployment::InventoryBinding::prepare_import(
                        rpm_reader, rpm_probe, app,
                    )
                {
                    rpm_bindings.insert(app.app_id.clone(), binding);
                    continue;
                }
            }
            if let Some((selection, proof)) = crate::installer::prepare_deb_entry_selection(
                state.as_ref(),
                &guard,
                app,
                package,
                selector,
            )? {
                choices.insert(app.app_id.clone(), selection);
                evidence.insert(app.app_id.clone(), proof);
                continue;
            }
            if let Some(proof) =
                crate::installer::deb_import_evidence(state.as_ref(), app, package)?
            {
                evidence.insert(app.app_id.clone(), proof);
            }
        }
        let db = state.db()?;
        let imported_count = commit_imported_with_evidence(
            &db,
            &records,
            &expected,
            &shared_dir,
            &evidence,
            |_db, _app| {
                #[cfg(target_os = "linux")]
                if let Some(choice) = choices.get(&_app.app_id) {
                    choice.finish(_db)?;
                }
                #[cfg(target_os = "linux")]
                if let Some(binding) = rpm_bindings.get(&_app.app_id) {
                    binding.save(_db, _app)?;
                }
                Ok(())
            },
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => stale.to_string(),
            _ => e.to_string(),
        })?;
        Ok(imported_count)
    })
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))??;
    Ok(imported_count)
}

#[cfg(test)]
mod import_matched_apps_tests {
    use super::{commit_imported_apps, prepare_import_records};
    use crate::db::Database;
    use crate::scanner::ImportAppRequest;

    fn sample_req(app_id: &str, app_name: &str, installed_at: Option<i64>) -> ImportAppRequest {
        ImportAppRequest {
            deb_entry_choice: None,
            expected_link_target: None,
            app_id: app_id.to_string(),
            app_name: app_name.to_string(),
            version: "1.0.0".to_string(),
            install_path: Some(r"C:\Apps\Sample\app.exe".to_string()),
            uninstall_command: None,
            installed_at,
            install_method: None,
            package_name: None,
        }
    }

    #[test]
    fn invalid_id_in_batch_fails_before_probing_and_leaves_db_untouched() {
        let db = Database::open_in_memory().unwrap();
        let mut probed = 0usize;
        let apps = vec![
            sample_req("Owner/ValidApp", "ValidApp", None),
            sample_req("not valid !!!", "BadApp", None),
        ];

        let err = prepare_import_records(
            apps,
            1_700_000_000,
            None,
            |_| (None, None),
            |_, _, _| {
                probed += 1;
                Some(1_600_000_000)
            },
        )
        .expect_err("invalid app_id must fail entire batch");

        assert!(!err.is_empty());
        assert_eq!(
            probed, 0,
            "ID validation must run before any filesystem/registry probing"
        );
        assert!(db.get_installed_apps().unwrap().is_empty());
    }

    #[test]
    fn delayed_batch_cannot_revive_a_tombstone_in_another_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.db");
        let db = Database::open(&path).unwrap();
        let other = Database::open(&path).unwrap();
        let requests = vec![
            sample_req("owner/a", "A", None),
            sample_req("owner/b", "B", None),
        ];
        let records =
            prepare_import_records(requests, 1, None, |_| (None, None), |_, _, _| Some(1)).unwrap();
        let expected = records
            .iter()
            .map(|app| {
                (
                    app.app_id.clone(),
                    db.installation_revision(&app.app_id).unwrap(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let delayed = prepare_import_records(
            vec![
                sample_req("owner/a", "A", None),
                sample_req("owner/b", "B", None),
            ],
            1,
            None,
            |_| (None, None),
            |_, id, _| {
                if id == "owner/b" {
                    other.save_installed_app(&records[1]).unwrap();
                    other.remove_installed_app(id).unwrap();
                }
                Some(1)
            },
        )
        .unwrap();
        assert_eq!(expected["owner/b"], 0);
        assert!(commit_imported_apps(&db, &delayed, &expected).is_err());
        assert!(db.get_installed_apps().unwrap().is_empty());
    }

    #[test]
    fn commit_imported_apps_writes_all_rows_atomically() {
        let db = Database::open_in_memory().unwrap();
        let apps = vec![
            sample_req("Owner/AppOne", "AppOne", Some(1_650_000_000)),
            sample_req("Owner/AppTwo", "AppTwo", None),
        ];

        let mut probe_calls = Vec::new();
        let records = prepare_import_records(
            apps,
            1_700_000_000,
            None,
            |id| (Some(format!("icon:{id}")), Some("#111".to_string())),
            |name, id, path| {
                probe_calls.push((name.to_string(), id.to_string(), path.to_string()));
                Some(1_660_000_000)
            },
        )
        .unwrap();

        assert_eq!(records.len(), 2);
        assert_eq!(records[0].app_id, "owner/appone");
        assert_eq!(records[0].installed_at, 1_650_000_000);
        assert_eq!(records[1].app_id, "owner/apptwo");
        assert_eq!(records[1].installed_at, 1_660_000_000);
        assert_eq!(
            probe_calls.len(),
            1,
            "only apps missing installed_at should trigger probing"
        );

        let expected = records.iter().map(|app| (app.app_id.clone(), 0)).collect();
        let count = commit_imported_apps(&db, &records, &expected).unwrap();
        assert_eq!(count, 2);
        let stored = db.get_installed_apps().unwrap();
        assert_eq!(stored.len(), 2);
        assert!(stored.iter().any(|a| a.app_id == "owner/appone"));
        assert!(stored.iter().any(|a| a.app_id == "owner/apptwo"));
    }

    #[test]
    fn changes_to_the_shared_directory_between_validation_and_commit_abort_the_batch() {
        let db = Database::open_in_memory().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("shared");
        db.set_setting("shared_dir", &original.to_string_lossy())
            .unwrap();
        let mut app = sample_req("owner/tool", "Tool", Some(1));
        app.install_path = Some(original.join("tool.exe").display().to_string());
        let records = prepare_import_records(
            vec![sample_req("owner/other", "Other", Some(1)), app],
            2,
            None,
            |_| (None, None),
            |_, _, _| None,
        )
        .unwrap();
        let expected = records.iter().map(|app| (app.app_id.clone(), 0)).collect();
        db.set_setting("shared_dir", "").unwrap();
        assert!(super::commit_imported_with_evidence(
            &db,
            &records,
            &expected,
            &original,
            &Default::default(),
            |_, _| Ok(())
        )
        .is_err());
        assert!(db.get_managed_records().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_duplicate_source_without_the_shared_marker_cannot_expand_a_stale_scan() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("mine");
        std::fs::create_dir(&root).unwrap();
        let path = root.join("tool.exe");
        std::fs::write(&path, b"original").unwrap();
        let state = std::sync::Arc::new(crate::AppState::test_with_dir(
            Database::open_in_memory().unwrap(),
            crate::github::CatalogService::with_items(vec![]),
            temp.path().join("data"),
        ));
        state
            .db()
            .unwrap()
            .set_setting("shared_dir", &root.to_string_lossy())
            .unwrap();
        assert_eq!(super::resolve_scan_inputs(&state).shared, root);
        let mut req = sample_req("acme/tool", "Tool", Some(1));
        req.install_path = Some(path.display().to_string());
        let next = temp.path().join("another");
        crate::services::import_user_data(
            &state,
            serde_json::json!({"version": 1, "settings": {"shared_dir": next}}).to_string(),
        )
        .unwrap();
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_setting("shared_dir")
                .unwrap()
                .as_deref(),
            next.to_str()
        );
        // 另一轮扫描不能让尚未关闭的旧弹窗获得更大操作范围。
        assert_eq!(super::resolve_scan_inputs(&state).shared, next);
        let err = super::import_matched_apps(state.clone(), vec![req])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("重新扫描"), "{err}");
        assert!(state
            .db()
            .unwrap()
            .get_managed_records()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_rescan_releases_only_former_shared_roots_scanned_as_custom() {
        use super::{Path, PathBuf, ScanInputs, SharedScanRoots};
        let roots = SharedScanRoots::default();
        let old = PathBuf::from("old");
        let other = PathBuf::from("other");
        roots.remember(&old);
        roots.remember(&other);
        roots.scanned(&ScanInputs {
            shared: "new".into(),
            portable: "portable".into(),
            custom: vec![old.clone()],
        });
        assert!(!roots.contains(&old));
        assert!(roots.contains(&other));
        assert!(roots.contains(Path::new("new")));
    }

    #[test]
    fn scans_read_the_portable_and_shared_directories_from_the_settings() {
        let state = crate::AppState::test_with(
            Database::open_in_memory().unwrap(),
            crate::github::CatalogService::with_items(vec![]),
        );
        let defaults = super::resolve_scan_inputs(&state);
        assert_eq!(
            defaults.portable,
            crate::installer::paths::default_portable_base_dir()
        );
        assert_eq!(defaults.shared, crate::installer::paths::shared_dir(None));

        let temp = tempfile::tempdir().unwrap();
        for (key, name) in [("portable_dir", "apps"), ("shared_dir", "tools")] {
            state
                .db()
                .unwrap()
                .set_setting(key, &temp.path().join(name).to_string_lossy())
                .unwrap();
        }
        let dirs = super::resolve_scan_inputs(&state);
        assert_eq!(dirs.portable, temp.path().join("apps"));
        assert_eq!(dirs.shared, temp.path().join("tools"));
        assert!(dirs.custom.is_empty());
    }

    #[test]
    fn custom_scan_dirs_round_trip_and_exists_flags() {
        let state = crate::AppState::test_with(
            Database::open_in_memory().unwrap(),
            crate::github::CatalogService::with_items(vec![]),
        );
        let temp = tempfile::tempdir().unwrap();
        let present = temp.path().join("PresentTools");
        let missing = temp.path().join("MissingTools");
        std::fs::create_dir_all(&present).unwrap();

        let saved = super::save_custom_scan_dirs(
            &state,
            &[
                present.to_string_lossy().to_string(),
                missing.to_string_lossy().to_string(),
                present.to_string_lossy().to_string(),
            ],
            &[],
        )
        .unwrap();
        assert_eq!(saved.len(), 2);
        assert!(saved[0].exists);
        assert!(!saved[1].exists);

        let listed = super::list_custom_scan_dirs_inner(&state).unwrap();
        assert_eq!(listed, saved);

        let [a, b, c] = ["PresentTools", "MissingTools", "NewTools"]
            .map(|name| temp.path().join(name).display().to_string());
        let edit = |dirs: &[String], previous: &[String]| {
            super::save_custom_scan_dirs(&state, dirs, previous)
                .unwrap()
                .into_iter()
                .map(|e| e.path)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            edit(&[a.clone(), c.clone()], std::slice::from_ref(&a)),
            [a.clone(), b.clone(), c.clone()]
        );
        assert_eq!(edit(&[], std::slice::from_ref(&a)), [b.clone(), c.clone()]);
        assert_eq!(edit(&[a.clone(), c.clone()], &[a, b]), [c]);
    }

    #[test]
    fn a_colliding_short_name_is_not_a_portable_receipt() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("acme-cli-motrix");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("motrix.exe");
        std::fs::write(&path, b"original").unwrap();
        for metadata in [
            r#"{"schema":1,"files":["motrix.exe"]}"#,
            r#"{"schema":1,"app_id":"acme/cli-motrix","files":["motrix.exe"]}"#,
        ] {
            std::fs::write(dir.join(".yezi-manifest.json"), metadata).unwrap();
            let mut req = sample_req("acme-cli/motrix", "Motrix", Some(1));
            req.install_path = Some(path.display().to_string());
            req.install_method = Some("portable_zip".into());
            let result = prepare_import_records(
                vec![req],
                1,
                base.path().to_str(),
                |_| (None, None),
                |_, _, _| None,
            );
            assert!(!result.is_ok_and(|apps| apps[0].install_method == "portable_zip"));
        }
    }

    #[test]
    fn prepare_import_records_persists_node_pm_and_portable_zip_metadata() {
        let portable_base = tempfile::tempdir().unwrap();
        let owned_exe = portable_base
            .path()
            .join("anomalyco-opencode")
            .join("OpenCode.exe");
        std::fs::create_dir_all(owned_exe.parent().unwrap()).unwrap();
        std::fs::write(&owned_exe, b"fake").unwrap();
        std::fs::write(
            owned_exe.with_file_name(".yezi-manifest.json"),
            r#"{"schema":1,"app_id":"anomalyco/opencode","files":["OpenCode.exe"]}"#,
        )
        .unwrap();
        let external = tempfile::tempdir().unwrap();
        let external_exe = external.path().join("OpenCode.exe");
        std::fs::write(&external_exe, b"fake").unwrap();
        let apps = vec![
            ImportAppRequest {
                deb_entry_choice: None,
                expected_link_target: None,
                app_id: "openai/codex".to_string(),
                app_name: "Codex".to_string(),
                version: "0.9.0".to_string(),
                install_path: Some(r"D:\nodejs\node_modules\@openai\codex".to_string()),
                uninstall_command: None,
                installed_at: Some(1_700_000_001),
                install_method: Some("npm".to_string()),
                package_name: Some("@openai/codex".to_string()),
            },
            ImportAppRequest {
                deb_entry_choice: None,
                expected_link_target: None,
                app_id: "anomalyco/opencode".to_string(),
                app_name: "OpenCode".to_string(),
                version: "1.0.0".to_string(),
                install_path: Some(owned_exe.to_string_lossy().to_string()),
                uninstall_command: None,
                installed_at: Some(1_700_000_002),
                install_method: Some("portable_zip".to_string()),
                package_name: None,
            },
            ImportAppRequest {
                deb_entry_choice: None,
                expected_link_target: None,
                app_id: "anomalyco/opencode".to_string(),
                app_name: "OpenCode".to_string(),
                version: "1.0.0".to_string(),
                install_path: Some(external_exe.to_string_lossy().to_string()),
                uninstall_command: None,
                installed_at: Some(1_700_000_002),
                install_method: Some("portable_zip".to_string()),
                package_name: None,
            },
            ImportAppRequest {
                deb_entry_choice: None,
                expected_link_target: None,
                app_id: "videolan/vlc".to_string(),
                app_name: "VLC".to_string(),
                version: "3.0.21".to_string(),
                install_path: Some(r"D:\PortableApps\VLC".to_string()),
                uninstall_command: None,
                installed_at: Some(1_700_000_003),
                install_method: Some("unknown_evil_method".to_string()),
                package_name: None,
            },
        ];

        let base = portable_base.path().to_string_lossy().to_string();
        let records = prepare_import_records(
            apps,
            1_700_000_000,
            Some(&base),
            |_| (None, None),
            |_, _, _| None,
        )
        .expect("valid import requests should succeed");
        assert_eq!(records[0].install_method, "npm");
        assert_eq!(records[0].asset_name, "@openai/codex");
        assert_eq!(records[0].asset_sha256, "package_manager_managed");
        assert_eq!(
            records[0].uninstall_command.as_deref(),
            Some("npm uninstall -g @openai/codex")
        );

        assert_eq!(records[1].install_method, "portable_zip");
        assert_eq!(records[1].asset_name, "portable_detected");

        // portable_zip 指向 YeZi 便携目录之外：降级为 system_import，卸载时绝不删除外部文件
        assert_eq!(records[2].install_method, "system_import");
        assert_eq!(records[2].asset_name, "system_detected");

        assert_eq!(records[3].install_method, "system_import");
        assert_eq!(records[3].asset_name, "system_detected");

        let invalid_pkg = vec![ImportAppRequest {
            deb_entry_choice: None,
            expected_link_target: None,
            app_id: "openai/codex".to_string(),
            app_name: "Codex".to_string(),
            version: "0.9.0".to_string(),
            install_path: Some(r"D:\nodejs\node_modules\codex".to_string()),
            uninstall_command: None,
            installed_at: Some(1_700_000_001),
            install_method: Some("npm".to_string()),
            package_name: Some("bad; rm -rf /".to_string()),
        }];
        assert!(prepare_import_records(
            invalid_pkg,
            1_700_000_000,
            None,
            |_| (None, None),
            |_, _, _| None
        )
        .is_err());
    }
}
