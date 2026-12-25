//! Authorization for exactly one imported program. Binding an update target
//! never grants removal; consent is tied to the installation and object proof.
use super::{
    actions::LifecycleAction,
    blocking_io::FileAccess,
    engine::InstallLockGuard,
    plan,
    protected::{self, Files},
    single_file, InstallScope, InstallerHost,
};
use crate::AppResult;
use rusqlite::params;
use std::path::Path;
use yezi_db::lifecycle::Installation;
use yezi_model::models::InstalledApp;
use LifecycleAction::{AllowRemoval, BindFile, RevokeRemoval};

const DENIED: &str = "没有该文件的移除授权，请核对程序或选择「从列表移除」";

fn current(
    state: &dyn InstallerHost,
    id: &str,
    revoke: bool,
) -> AppResult<(InstallLockGuard, InstalledApp, Installation)> {
    let guard = state.install_locks().try_acquire(id)?;
    locked_installation(state, id, revoke, guard)
}

fn locked_installation(
    state: &dyn InstallerHost,
    id: &str,
    revoke: bool,
    guard: InstallLockGuard,
) -> AppResult<(InstallLockGuard, InstalledApp, Installation)> {
    let (app, instance) = read_installation(state, id, revoke)?;
    guard.lock_installed(&app)?;
    Ok((guard, app, instance))
}

fn read_installation(
    state: &(impl FileAccess + ?Sized),
    id: &str,
    revoke: bool,
) -> AppResult<(InstalledApp, Installation)> {
    let db = state.file_db()?;
    Ok((
        (if revoke {
            db.get_managed_record(id)?
        } else {
            db.get_installed_app(id)?
        })
        .ok_or("请刷新已安装列表")?,
        db.installation(id)?,
    ))
}

pub(super) fn reject_package_entry(
    state: &(impl FileAccess + ?Sized),
    app: &InstalledApp,
) -> AppResult<()> {
    let path = Path::new(&app.install_path);
    if plan::detect_external_pm(path, None).is_some()
        || (path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            && !matches!(std::fs::symlink_metadata(path.with_extension("shim")),Err(e) if e.kind()==std::io::ErrorKind::NotFound))
        || (state.file_package_probe())(&app.install_path).is_some()
    {
        return Err("文件存在包管理器归属或无法核实，请使用原安装器".into());
    }
    Ok(())
}
fn exact(state: &(impl FileAccess + ?Sized), app: &InstalledApp) -> AppResult<String> {
    protected::check_entry_owner(app)?;
    reject_package_entry(state, app)?;
    let path = Path::new(&app.install_path);
    if app
        .uninstall_command
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || ["deb", "rpm", "msi", "pkg", "setup_exe"].contains(&app.install_method.as_str())
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .is_none_or(|n| !single_file::safe_component(n) || n.starts_with(['.', '-']))
        || (app.install_scope == Some(InstallScope::YeziPortable)
            && path
                .parent()
                .is_none_or(|dir| single_file::trusted_location(dir).is_err()))
        || (app.install_scope != Some(InstallScope::YeziPortable)
            && [
                "/usr",
                "/bin",
                "/sbin",
                "/etc",
                "/var",
                "/lib",
                "/opt",
                "/Applications",
                "/System",
            ]
            .iter()
            .any(|p| path.starts_with(p)))
    {
        return Err("非独立程序，请使用原安装器或包管理器".into());
    }
    let proof = single_file::proof(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path
            .metadata()
            .map_err(|e| e.to_string())?
            .permissions()
            .mode()
            & 0o111
            == 0
        {
            return Err("文件不可执行".into());
        }
    }
    protected::owned(state, &app.app_id, path)?;
    single_file::validate_binary(path, super::local_target_host())?;
    Ok(proof)
}

pub(super) fn removal_files(
    state: &(impl FileAccess + ?Sized),
    app: &InstalledApp,
    instance: &Installation,
) -> AppResult<Files> {
    protected::check_entry_owner(app)?;
    let path = Path::new(&app.install_path);
    if external_file(app, instance) {
        let expected = instance.removal_grant.as_deref().ok_or(DENIED)?;
        let proof = standalone_proof(state, app)?;
        if expected != proof {
            return Err("程序身份已变化，请重新核对或选择「从列表移除」".into());
        }
        return Files::one(path, &proof);
    }
    instance.file_proof.as_deref().ok_or(DENIED)?;
    let owned =
        instance.ownership == "yezi" && app.install_scope == Some(InstallScope::YeziPortable);
    // YeZi placed this file at this path; a self-update since then does not
    // change who owns it. Verify ownership/existence now, and pass an empty
    // identity proof so `Files::remove` does not re-hash self-managed files.
    match instance.layout.as_str() {
        "appimage" if owned => {
            protected::owned(state, &app.app_id, path)?;
            single_file::proof(path)?;
        }
        "single_file" if owned => {
            exact(state, app)?;
        }
        _ => return Err(DENIED.into()),
    }
    Files::one(path, "")
}

pub(super) fn external_file(app: &InstalledApp, instance: &Installation) -> bool {
    app.install_scope == Some(InstallScope::ExternalInplace)
        && matches!(instance.layout.as_str(), "unknown" | "single_file")
        && matches!(instance.ownership.as_str(), "unknown" | "external")
}

/// Display hints only. Opening the panel never issues a permit, reconciles
/// PATH or re-hashes a portable directory. Launch and preview verify again.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ToolOptions {
    pub terminal: bool,
    pub actions: Vec<LifecycleAction>,
}

pub fn options(state: &dyn InstallerHost, id: &str) -> AppResult<ToolOptions> {
    let (_guard, app, instance) = current(state, id, true)?;
    let (installed, registered) = {
        let db = state.db()?;
        (
            db.get_installed_app(id)?.is_some(),
            has_command(&db, &instance)?,
        )
    };
    let node = yezi_scanner::NodePm::from_method(&app.install_method).is_some();
    let path = Path::new(&app.install_path);
    let mut actions = Vec::new();
    let entry = if external_file(&app, &instance) && !node {
        let proof = (installed && path.is_absolute())
            .then(|| standalone_proof(state, &app).ok())
            .flatten();
        let bound =
            instance.layout == "single_file" && proof.is_some() && proof == instance.file_proof;
        if proof.is_some() && !bound {
            actions.push(BindFile);
        }
        if instance.removal_grant.is_some() {
            actions.push(RevokeRemoval);
        }
        bound
    } else {
        installed
            && !node
            && instance.ownership == "yezi"
            && matches!(instance.layout.as_str(), "directory" | "single_file")
            && instance.file_proof.is_some()
            && path.is_absolute()
            && path.is_file()
    };
    #[cfg(windows)]
    let entry = entry
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"));
    #[cfg(windows)]
    let can_add = entry && command_path::installation_command_dir(id, &instance, path).is_ok();
    #[cfg(unix)]
    let can_add = entry;
    if registered {
        actions.push(LifecycleAction::PathRemove);
    } else if can_add {
        actions.push(LifecycleAction::PathAdd);
    }
    Ok(ToolOptions {
        terminal: (installed && node) || entry,
        actions,
    })
}

/// Recheck the surrounding layout even for a previously bound executable.
fn standalone_proof(state: &(impl FileAccess + ?Sized), app: &InstalledApp) -> AppResult<String> {
    if !standalone_candidate(state, app)? {
        return Err("此安装不是独立程序，请使用原安装方式管理".into());
    }
    exact(state, app)
}

pub(super) fn standalone_candidate(
    state: &(impl FileAccess + ?Sized),
    app: &InstalledApp,
) -> AppResult<bool> {
    let path = Path::new(&app.install_path);
    if !path.is_absolute() || !path.is_file() {
        return Ok(false);
    }
    let (portable, shared_dir, scan) = {
        let db = state.file_db()?;
        (
            db.get_setting("portable_dir")?,
            db.shared_dir_for_install(Some(&app.app_id))?,
            db.get_setting("custom_scan_dirs")?,
        )
    };
    let dirs = yezi_scanner::scan_dirs::parse_stored(scan.as_deref())
        .into_iter()
        .map(|s| super::paths::expand_env_path(&s))
        .collect();
    let ctx = plan::LayoutProbeContext::from_settings(
        &app.app_id,
        &app.app_name,
        app.app_id.rsplit('/').next().unwrap_or_default(),
        portable.as_deref(),
        shared_dir.as_deref(),
        dirs,
    );
    let layout = plan::inspect_existing_layout(app, &ctx);
    if !matches!(
        layout,
        plan::InstalledLayout::ExternalSingleBinary { .. }
            | plan::InstalledLayout::ExternalDedicatedDir { .. }
    ) {
        return Ok(false);
    }
    let Some(parent) = path.parent() else {
        return Ok(false);
    };
    // A sibling helper executable alone cannot establish that a product directory is a shared bin.
    let shared = parent
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| {
            ["bin", "sbin", "tools", "scripts"]
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n))
        })
        || (matches!(layout, plan::InstalledLayout::ExternalSingleBinary { .. })
            && (ctx.is_shared_dir(parent)
                || ctx.custom_scan_dirs.iter().any(|root| root == parent)));
    Ok(shared
        || std::fs::read_dir(parent).is_ok_and(|mut entries| {
            matches!(entries.next(), Some(Ok(entry)) if entry.path() == path)
                && entries.next().is_none()
        }))
}

/// Bind an imported image to its original location for updates only.
/// Neither the binding nor a later successful update authorizes removal.
fn image_layout(
    state: &(impl FileAccess + ?Sized),
    app: &InstalledApp,
    instance: &Installation,
) -> Option<&'static str> {
    if app.install_scope != Some(InstallScope::ExternalInplace)
        || !matches!(instance.ownership.as_str(), "unknown" | "external")
        || app
            .uninstall_command
            .as_deref()
            .is_some_and(|cmd| !cmd.trim().is_empty())
        || super::AssetKind::from_str_opt(&app.install_method)
            .is_some_and(|kind| kind.is_system_package())
    {
        return None;
    }
    let extension = Path::new(&app.install_path).extension()?;
    let layout = if cfg!(target_os = "linux") && extension.eq_ignore_ascii_case("appimage") {
        "appimage"
    } else if state.file_supports_bundles() && extension.eq_ignore_ascii_case("app") {
        "bundle"
    } else {
        return None;
    };
    (instance.layout == "unknown" || instance.layout == layout).then_some(layout)
}

/// Older scanner versions stored Contents/MacOS/<main> rather than the
/// bundle root. Resolve that exact main entry only for an unbound external
/// macOS app; defer database changes to the ordinary confirmed update.
fn binding_record(
    state: &(impl FileAccess + ?Sized),
    guard: &InstallLockGuard,
    app: &InstalledApp,
    instance: &Installation,
    action: LifecycleAction,
) -> AppResult<Option<InstalledApp>> {
    if state.file_supports_bundles()
        && action == BindFile
        && app.install_method == "system_import"
        && app.install_scope == Some(InstallScope::ExternalInplace)
        && instance.layout == "unknown"
        && instance.ownership == "unknown"
        && instance.file_proof.is_none()
        && instance.removal_grant.is_none()
        && app.uninstall_command.as_deref().is_none_or(str::is_empty)
    {
        let path = Path::new(&app.install_path);
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
            && path.ancestors().any(|p| {
                p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
            })
        {
            reject_package_entry(state, app)?;
            let bundle = yezi_scanner::macos::verified_scanned_bundle(path)
                .ok_or("原路径不是应用包中声明的主程序，请重新核对")?;
            guard.lock_path(&bundle)?;
            let mut bound = app.clone();
            bound.install_path = bundle.to_str().ok_or("应用包路径不能用于绑定")?.to_owned();
            return Ok(Some(bound));
        }
    }
    Ok(None)
}

/// A removal grant still requires a separate uninstall preview and confirmation.
pub fn preview_file_consent(
    state: &dyn InstallerHost,
    id: String,
    action: LifecycleAction,
) -> AppResult<Option<super::actions::ActionPreview>> {
    if !matches!(action, BindFile | AllowRemoval) {
        return Err("无效的文件授权请求".into());
    }
    let guard = state.install_locks().try_acquire(&id)?;
    let (app, instance) = read_installation(state, &id, false)?;
    let rebound = binding_record(state, &guard, &app, &instance, action)?;
    guard.lock_installed(&app)?;
    let binding = rebound.as_ref().unwrap_or(&app);
    let image = action == BindFile && image_layout(state, binding, &instance).is_some();
    if (!image && !external_file(&app, &instance))
        || yezi_scanner::NodePm::from_method(&app.install_method).is_some()
        || (!image
            && instance.layout == "unknown"
            && instance.removal_grant.is_none()
            && (app
                .uninstall_command
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
                || ["deb", "rpm", "msi", "pkg", "setup_exe"]
                    .contains(&app.install_method.as_str())))
    {
        return Ok(None);
    }
    if action == AllowRemoval {
        let db = state.db()?;
        require_no_pending_path(&db, &instance)?;
    }
    if !image
        && instance.layout == "unknown"
        && instance.removal_grant.is_none()
        && !standalone_candidate(state, &app)?
    {
        return Ok(None);
    }
    let (target, detail, proof) = match review_file(state, binding, &instance, action) {
        // Package-owned imports stay with the system planner. A failed file
        // check must not fall through to installer discovery by display name.
        Err(_)
            if instance.layout == "unknown"
                && instance.removal_grant.is_none()
                && app.install_method == "system_import"
                && (state.package_probe())(&app.install_path).is_some() =>
        {
            return Ok(None)
        }
        result => result?,
    };
    let bound = instance.layout != "unknown" && instance.file_proof.as_ref() == Some(&proof);
    if (action == BindFile && bound)
        || (action == AllowRemoval && instance.removal_grant.as_ref() == Some(&proof))
    {
        return Ok(None);
    }
    let detail = if instance
        .file_proof
        .as_ref()
        .or(instance.removal_grant.as_ref())
        .is_some_and(|p| p != &proof)
    {
        format!("文件与上次核对时不同，请确认当前文件的来源。{detail}")
    } else {
        detail
    };
    let plan = (
        format!("app:{}", app.app_id),
        target,
        detail,
        identity(&guard, &app, &instance, &proof)?,
    );
    super::actions::issue(state, id, action, plan, action == BindFile).map(Some)
}

fn review_file(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    instance: &Installation,
    action: LifecycleAction,
) -> AppResult<(String, String, String)> {
    if matches!(
        action,
        LifecycleAction::PathAdd | LifecycleAction::PathRemove
    ) {
        let remove = action == LifecycleAction::PathRemove;
        if !remove {
            verify_entry(state, app, instance)?;
        }
        return command_path::preview(state, instance, Path::new(&app.install_path), remove);
    }
    review_grant(state, app, instance, action)
}

fn review_grant(
    state: &(impl FileAccess + ?Sized),
    app: &InstalledApp,
    instance: &Installation,
    action: LifecycleAction,
) -> AppResult<(String, String, String)> {
    #[cfg(any(target_os = "linux", target_os = "macos", all(test, unix)))]
    if let Some(layout) = (action == BindFile)
        .then(|| image_layout(state, app, instance))
        .flatten()
    {
        reject_package_entry(state, app)?;
        let path = Path::new(&app.install_path);
        protected::owned(state, &app.app_id, path)?;
        let proof = match layout {
            #[cfg(target_os = "linux")]
            "appimage" => {
                let proof = single_file::proof(path)?;
                super::platform::linux::check_appimage_header(&mut std::fs::File::open(path)?)?;
                proof
            }
            #[cfg(any(target_os = "macos", all(unix, test)))]
            "bundle" => {
                let proof = super::bundle::prove_for_installer(state, app)?;
                super::bundle::check_update_parent(path)?;
                proof
            }
            _ => return Err("当前环境不支持核对该应用包".into()),
        };
        return Ok((
            app.install_path.clone(),
            "仅允许在此位置更新应用，不授权移除。".into(),
            proof,
        ));
    }
    if !external_file(app, instance) {
        return Err("仅可为纳管的外部独立程序设置权限".into());
    }
    let (detail, proof) = match action {
        RevokeRemoval if instance.removal_grant.is_some() => {
            ("撤销移除授权；保留程序文件和管理记录。", String::new())
        }
        BindFile => (
            "仅绑定此文件用于升级，不允许移除，并撤销旧授权。",
            standalone_proof(state, app)?,
        ),
        AllowRemoval => (
            "仅授权移除此文件，不绑定升级。卸载时会自动解除 YeZi 添加的 PATH 入口；取消卸载后可在工具选项中撤销授权。",
            standalone_proof(state, app)?,
        ),
        _ => return Err("没有可撤销的授权".into()),
    };
    Ok((
        app.install_path.clone(),
        format!(
            "{} {} · {} · {detail}",
            app.app_name, app.version, app.install_method
        ),
        proof,
    ))
}

fn identity(
    guard: &InstallLockGuard,
    app: &InstalledApp,
    instance: &Installation,
    proof: &str,
) -> AppResult<String> {
    Ok(serde_json::to_string(&(
        &app.install_path,
        &instance.installation_id,
        instance.generation,
        instance.preview_epoch,
        guard.revision()?,
        proof,
    ))
    .map_err(|e| e.to_string())?)
}

pub(super) fn preview(
    state: &dyn InstallerHost,
    id: &str,
    action: LifecycleAction,
) -> AppResult<(String, String, String, String)> {
    let (guard, app, instance) = current(
        state,
        id,
        matches!(action, RevokeRemoval | LifecycleAction::PathRemove),
    )?;
    let (target, detail, proof) = review_file(state, &app, &instance, action)?;
    Ok((
        format!("app:{}", app.app_id),
        target,
        detail,
        identity(&guard, &app, &instance, &proof)?,
    ))
}

pub(super) fn apply(
    state: &dyn InstallerHost,
    id: &str,
    action: LifecycleAction,
    expected: &str,
) -> AppResult<()> {
    apply_locked(
        state,
        id,
        action,
        expected,
        state.install_locks().try_acquire(id)?,
    )
}

fn apply_locked(
    state: &dyn InstallerHost,
    id: &str,
    action: LifecycleAction,
    expected: &str,
    guard: InstallLockGuard,
) -> AppResult<()> {
    if !matches!(
        action,
        LifecycleAction::PathAdd | LifecycleAction::PathRemove
    ) {
        return apply_grant_locked(state, id, action, expected, &guard);
    }
    let remove = action == LifecycleAction::PathRemove;
    let (app, instance) = read_installation(state, id, remove)?;
    guard.lock_installed(&app)?;
    let (_, _, proof) = review_file(state, &app, &instance, action)?;
    if identity(&guard, &app, &instance, &proof)? != expected {
        return Err("程序、权限或安装记录已变化，请重新确认".into());
    }
    guard.invalidate()?;
    command_path::apply(
        state,
        &instance,
        Path::new(&app.install_path),
        remove,
        &proof,
    )
}

pub(super) fn apply_grant_locked(
    state: &(impl FileAccess + ?Sized),
    id: &str,
    action: LifecycleAction,
    expected: &str,
    guard: &InstallLockGuard,
) -> AppResult<()> {
    let (app, instance) = read_installation(state, id, action == RevokeRemoval)?;
    let rebound = binding_record(state, guard, &app, &instance, action)?;
    guard.lock_installed(&app)?;
    let binding = rebound.as_ref().unwrap_or(&app);
    let (_, _, proof) = review_grant(state, binding, &instance, action)?;
    if identity(guard, &app, &instance, &proof)? != expected {
        return Err("程序、权限或安装记录已变化，请重新确认".into());
    }
    guard.invalidate()?;
    let db = state.file_db()?;
    db.durable(|| {
        db.advance_preview(&instance)?;
        if let Some(bound) = rebound.as_ref() {
            let live = db
                .get_installed_app(id)?
                .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            if live.install_path != app.install_path || live.install_method != app.install_method {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            db.save_installed_app(bound)?;
        }
        // The grant carries its own proof. It never changes the upgrade target.
        let count = if action == BindFile {
            db.exec_write(
                "UPDATE installation_instances SET layout=?3,ownership='external',
                 file_proof=?1,removal_grant=NULL WHERE installation_id=?2",
                params![
                    proof,
                    instance.installation_id,
                    image_layout(state, binding, &instance).unwrap_or("single_file")
                ],
            )?
        } else {
            db.exec_write(
                "UPDATE installation_instances SET removal_grant=?1 WHERE installation_id=?2",
                params![
                    (action == AllowRemoval).then_some(&proof),
                    instance.installation_id
                ],
            )?
        };
        if count != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    })?;
    Ok(())
}

#[cfg(unix)]
use super::terminal as command_path;
#[cfg(windows)]
use super::windows_path as command_path;

fn verify_entry(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    instance: &Installation,
) -> AppResult<()> {
    let target = Path::new(&app.install_path);
    match instance.layout.as_str() {
        "single_file" => {
            // Opening a terminal beside the program needs a standalone
            // program at the bound path, not the exact bytes last recorded.
            if external_file(app, instance) {
                standalone_proof(state, app)?;
            } else if instance.ownership == "yezi" {
                exact(state, app)?;
            } else {
                return Err(DENIED.into());
            }
        }
        "directory" if instance.ownership == "yezi" => {
            let files = Files::listed(app, instance.file_proof.as_deref())?;
            protected::owned(state, &app.app_id, &files.root)?;
        }
        _ => return Err("无法核实程序，请先绑定独立文件或重新安装".into()),
    }
    if !target.is_absolute() || !target.is_file() {
        return Err("无有效程序入口".into());
    }
    Ok(())
}

pub fn launch_terminal(
    state: &dyn InstallerHost,
    id: &str,
    work_dir: Option<String>,
) -> AppResult<()> {
    let (_guard, app, instance) = current(state, id, false)?;
    if yezi_scanner::NodePm::from_method(&app.install_method).is_none() {
        verify_entry(state, &app, &instance)?;
    }
    super::terminal::launch(&app, work_dir)
}

fn has_command(db: &yezi_db::Database, instance: &Installation) -> AppResult<bool> {
    Ok(db.record_exists(
        "SELECT 1 FROM cli_paths WHERE installation_id=?1",
        [&instance.installation_id],
    )?)
}

/// Withdraw the command entry YeZi created for this installation, if any.
/// Only YeZi's own PATH entry or link is removed; nothing else in the user's
/// PATH or the program directory changes.
pub(super) fn detach_path(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    instance: &Installation,
) -> AppResult<()> {
    let attached = has_command(&*state.db()?, instance)?;
    if !attached {
        return Ok(());
    }
    let path = Path::new(&app.install_path);
    let (_, _, proof) = command_path::preview(state, instance, path, true)?;
    command_path::apply(state, instance, path, true, &proof)
        .map_err(|e| format!("无法撤销此程序的命令入口：{e}").into())
}

fn require_no_pending_path(db: &yezi_db::Database, instance: &Installation) -> AppResult<()> {
    if db.record_exists(
        "SELECT 1 FROM cli_paths WHERE installation_id=?1 AND proof='pending'",
        [&instance.installation_id],
    )? {
        return Err(
            "此程序的命令入口存在未完成的变更记录，请先在程序操作中核对或撤销 PATH。".into(),
        );
    }
    Ok(())
}

pub fn require_path_detached(db: &yezi_db::Database, instance: &Installation) -> AppResult<()> {
    if has_command(db, instance)? {
        return Err(
            "此程序有单独创建的命令入口，请先在程序操作中撤销用户 PATH，再移除程序。".into(),
        );
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::installer::{
        actions,
        leftovers::{self, Outcome},
        InstallEngine, TestInstallerHost,
    };
    use actions::LifecycleAction::*;
    use std::fs;

    const ID: &str = "owner/jbgit";
    async fn choose(host: &TestInstallerHost, action: actions::LifecycleAction) {
        let plan = actions::preview(host, ID.into(), action).unwrap();
        assert!(plan.target.ends_with("/jbgit"));
        actions::apply(host, plan.token.clone()).await.unwrap();
        assert!(actions::apply(host, plan.token).await.is_err());
    }
    async fn remove(host: &TestInstallerHost, token: Option<String>) -> crate::AppResult<Outcome> {
        InstallEngine::uninstall_reviewed(host, ID, token, false).await
    }
    fn fixture(root: &std::path::Path) -> TestInstallerHost {
        let mut host = TestInstallerHost::new(yezi_db::Database::open(root.join("db")).unwrap());
        host.data_dir = Some(root.into());
        host.uninstaller_source =
            |_, _, _, _| panic!("external file must never be matched by display name");
        fs::create_dir(root.join("bin")).unwrap();
        for name in ["rg", "fd", ".gitconfig"] {
            fs::write(root.join("bin").join(name), b"original").unwrap();
        }
        let target = root.join("bin/jbgit");
        fs::copy("/usr/bin/true", &target).unwrap();
        let app:yezi_model::models::InstalledApp=serde_json::from_value(serde_json::json!({
            "app_id":ID,"app_name":"jbgit","install_path":target,"version":"1","installed_at":1,
            "install_method":"system_import","install_scope":"external_inplace","asset_name":"","asset_sha256":""
        })).unwrap();
        host.db().unwrap().save_installed_app(&app).unwrap();
        host
    }
    #[tokio::test]
    async fn rpm_import_and_ambiguous_owners_never_begin_a_debian_or_file_removal() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = fixture(dir.path());
        let original = fs::read(dir.path().join("bin/jbgit")).unwrap();
        let before = host.db().unwrap().installation(ID).unwrap();
        host.package_probe = |_| Some(Some(crate::installer::AssetKind::Rpm));
        let error = remove(&host, None).await.unwrap_err();
        assert!(error.to_string().contains("RPM"), "{error}");
        host.package_probe = |_| Some(None);
        let error = remove(&host, None).await.unwrap_err();
        assert!(error.to_string().contains("归属不明确"), "{error}");
        assert_eq!(before, host.db().unwrap().installation(ID).unwrap());
        assert_eq!(fs::read(dir.path().join("bin/jbgit")).unwrap(), original);
    }

    #[tokio::test]
    async fn imported_appimage_binds_updates_in_place_and_never_grants_removal() {
        use crate::installer::{managed, InstallMode, InstallRequest};
        use yezi_net::test_support::{serve, Reply};
        let dir = tempfile::tempdir().unwrap();
        let mut host = fixture(dir.path());
        let bin = dir.path().join("bin");
        let path = bin.join("My.AppImage");
        let mut image = crate::installer::platform::linux::image_fixture(0);
        fs::write(&path, &image).unwrap();
        let mut app = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        app.install_path = path.to_string_lossy().into_owned();
        managed::record_installed(&host.db().unwrap(), &app).unwrap();
        let stale = preview_file_consent(&host, ID.into(), BindFile)
            .unwrap()
            .unwrap();
        *image.last_mut().unwrap() = 1;
        fs::write(&path, &image).unwrap();
        assert!(actions::apply(&host, stale.token).await.is_err());
        let plan = preview_file_consent(&host, ID.into(), BindFile)
            .unwrap()
            .unwrap();
        assert_eq!(Path::new(&plan.target), path);
        *image.last_mut().unwrap() = 2;
        let sha = yezi_model::sha256_digest_hex(&image);
        let payload = image.clone();
        let server = serve(move |_| Reply::ok(payload.clone())).await;
        let detail=serde_json::from_value(serde_json::json!({
            "id":ID,"name":"jbgit","repo":"jbgit","owner":"owner","icon":"","icon_bg":"","description":"",
            "stars":0,"forks":0,"license":"MIT","category":"","category_name":"","platforms":["linux"],
            "latest_version":"2.0.0","is_verified":true,"readme_markdown":"","changelog":"",
            "releases":[{"name":"upstream.AppImage","download_url":format!("{}/file",server.base),
            "size_bytes":5000000,"kind":"appimage","os":"linux","arch":"universal","sha256":sha}]
        })).unwrap();
        host.db().unwrap().save_app_detail(ID, &detail).unwrap();
        let installed = InstallEngine::install_or_update_with_env(
            None,
            &host,
            InstallRequest {
                app_id: ID.into(),
                mode: InstallMode::Update,
                binding_token: Some(plan.token),
                ..Default::default()
            },
            yezi_assets::TargetHost::current(),
        )
        .await
        .unwrap();
        assert_eq!(installed.install_scope, Some(InstallScope::ExternalInplace));
        assert_eq!(installed.install_path, app.install_path);
        assert_eq!(installed.version, "2.0.0");
        assert_eq!(fs::read(&path).unwrap(), image);
        assert!(preview_file_consent(&host, ID.into(), BindFile)
            .unwrap()
            .is_none());
        let confirmed = host.db().unwrap().installation(ID).unwrap();
        assert_eq!(confirmed.ownership, "external");
        assert!(confirmed.removal_grant.is_none());
        // A normal subsequent update needs no new consent for the same bound file.
        InstallEngine::install_or_update_with_env(
            None,
            &host,
            InstallRequest {
                app_id: ID.into(),
                mode: InstallMode::Update,
                ..Default::default()
            },
            yezi_assets::TargetHost::current(),
        )
        .await
        .unwrap();
        let observed = host.db().unwrap().installation(ID).unwrap();
        assert_eq!(observed.ownership, "external");
        assert_eq!(observed.installation_id, confirmed.installation_id);
        assert!(observed.removal_grant.is_none());
        assert!(remove(&host, None).await.is_err());
        assert!(path.is_file());
        assert_eq!(fs::read(dir.path().join("bin/rg")).unwrap(), b"original");

        // A package manager may take over the same path independently.
        // The old binding does not give YeZi authority over that operation.
        let recorded = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        host.package_probe = |_| Some(Some(crate::installer::AssetKind::Rpm));
        let error = InstallEngine::install_or_update_with_env(
            None,
            &host,
            InstallRequest {
                app_id: ID.into(),
                mode: InstallMode::Update,
                ..Default::default()
            },
            yezi_assets::TargetHost::current(),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("包管理器归属"), "{error}");
        assert_eq!(host.db().unwrap().installation(ID).unwrap(), observed);
        let after = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        assert_eq!(after.version, recorded.version);
        assert_eq!(after.asset_sha256, recorded.asset_sha256);
        assert_eq!(fs::read(&path).unwrap(), image);
        assert_eq!(fs::read(bin.join("rg")).unwrap(), b"original");
    }

    fn seed_legacy_quarantine(
        host: &TestInstallerHost,
        id: &str,
        bytes: &[u8],
    ) -> std::path::PathBuf {
        let backup_dir = host
            .installer_data_dir()
            .unwrap()
            .join("quarantine")
            .join(id);
        fs::create_dir_all(&backup_dir).unwrap();
        let backup_file = backup_dir.join("jbgit");
        fs::write(&backup_file, bytes).unwrap();
        let identity = single_file::proof(&backup_file).unwrap();
        let db = host.db().unwrap();
        let raw = db.uninstall_detail(id, "operation").unwrap().unwrap();
        let mut row: leftovers::History = serde_json::from_str(&raw).unwrap();
        let original = Files::one(Path::new(&row.target), &identity).unwrap();
        let sealed = serde_json::to_string(&original).unwrap();
        row.backup = Some(backup_dir.to_str().unwrap().to_owned());
        row.digest = Some(sealed.clone());
        db.save_uninstall_history(id, "operation", &serde_json::to_string(&row).unwrap())
            .unwrap();
        let snap_raw: String = db
            .query_scalar_opt(
                "SELECT snapshot FROM lifecycle_operations WHERE id=?1",
                [id],
            )
            .unwrap()
            .unwrap();
        let (app, receipt, _): (InstalledApp, Option<String>, Option<String>) =
            serde_json::from_str(&snap_raw).unwrap();
        let updated_snap = serde_json::to_string(&(app, receipt, Some(sealed))).unwrap();
        db.exec_write(
            "UPDATE lifecycle_operations SET snapshot=?1 WHERE id=?2",
            params![updated_snap, id],
        )
        .unwrap();
        backup_file
    }

    #[tokio::test]
    async fn external_binding_does_not_grant_removal_and_restore_never_clobbers() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let bin = dir.path().join("bin");
        let target = bin.join("jbgit");
        let before = host.db().unwrap().installation(ID).unwrap();
        let plan = preview_file_consent(&host, ID.into(), BindFile)
            .unwrap()
            .unwrap();
        assert_eq!(host.db().unwrap().installation(ID).unwrap(), before);
        actions::apply(&host, plan.token).await.unwrap();
        assert!(preview_file_consent(&host, ID.into(), BindFile)
            .unwrap()
            .is_none());
        assert!(remove(&host, None).await.is_err());
        let plan = preview_file_consent(&host, ID.into(), AllowRemoval)
            .unwrap()
            .unwrap();
        actions::apply(&host, plan.token).await.unwrap();
        assert!(preview_file_consent(&host, ID.into(), AllowRemoval)
            .unwrap()
            .is_none());
        let Outcome::Confirm {
            token,
            external_single_file: true,
            ..
        } = remove(&host, None).await.unwrap()
        else {
            panic!()
        };
        choose(&host, RevokeRemoval).await;
        assert!(remove(&host, Some(token)).await.is_err());
        assert!(target.is_file());
        choose(&host, AllowRemoval).await;
        let Outcome::Confirm { token, .. } = remove(&host, None).await.unwrap() else {
            panic!()
        };
        assert!(target.is_file());
        assert!(matches!(
            remove(&host, Some(token)).await.unwrap(),
            Outcome::Done { .. }
        ));
        assert!(!target.exists() && host.db().unwrap().get_installed_app(ID).unwrap().is_none());
        for name in ["rg", "fd", ".gitconfig"] {
            assert_eq!(fs::read(bin.join(name)).unwrap(), b"original");
        }
        let row = leftovers::history(&host).unwrap().remove(0);
        assert_eq!(row.status, "removed");
        assert!(row.backup.is_none() && !row.can_restore && !row.can_delete);
        // Legacy quarantined backups created by earlier versions remain restorable
        // without clobbering any file created at the original path.
        seed_legacy_quarantine(&host, &row.id, &fs::read("/usr/bin/true").unwrap());
        let row = leftovers::history(&host).unwrap().remove(0);
        assert!(row.can_restore && !row.can_delete);
        let plan = actions::preview(&host, row.id.clone(), Restore).unwrap();
        fs::write(&target, b"user").unwrap();
        assert!(!leftovers::history(&host).unwrap()[0].can_restore);
        assert!(actions::apply(&host, plan.token).await.is_err());
        assert_eq!(fs::read(&target).unwrap(), b"user");
        fs::remove_file(&target).unwrap();
        let plan = actions::preview(&host, row.id, Restore).unwrap();
        actions::apply(&host, plan.token).await.unwrap();
        assert_eq!(
            fs::read(&target).unwrap(),
            fs::read("/usr/bin/true").unwrap()
        );
        assert_eq!(leftovers::history(&host).unwrap()[0].status, "restored");
    }

    #[tokio::test]
    async fn grant_never_follows_a_replacement_link_or_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let target = dir.path().join("bin/jbgit");
        choose(&host, AllowRemoval).await;
        let Outcome::Confirm { token, .. } = remove(&host, None).await.unwrap() else {
            panic!()
        };
        fs::rename(&target, dir.path().join("old")).unwrap();
        assert!(remove(&host, None).await.is_err());
        fs::copy("/usr/bin/true", &target).unwrap();
        assert!(remove(&host, Some(token)).await.is_err());
        assert!(remove(&host, None).await.is_err());
        fs::hard_link(&target, dir.path().join("alias")).unwrap();
        assert!(actions::preview(&host, ID.into(), AllowRemoval).is_err());
        assert!(target.exists() && host.db().unwrap().get_installed_app(ID).unwrap().is_some());
    }

    #[tokio::test]
    async fn interrupted_restore_reconciles_without_replaying_file_operations() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let target = dir.path().join("bin/jbgit");
        choose(&host, AllowRemoval).await;
        let Outcome::Confirm { token, .. } = remove(&host, None).await.unwrap() else {
            panic!()
        };
        remove(&host, Some(token)).await.unwrap();
        let id = leftovers::history(&host).unwrap().remove(0).id;
        let backup = seed_legacy_quarantine(&host, &id, &fs::read("/usr/bin/true").unwrap());
        let db = host.db().unwrap();
        let raw = db.uninstall_detail(&id, "operation").unwrap().unwrap();
        let mut row: leftovers::History = serde_json::from_str(&raw).unwrap();
        row.status = "restoring".into();
        db.save_uninstall_history(&id, "operation", &serde_json::to_string(&row).unwrap())
            .unwrap();
        db.exec_write(
            "UPDATE lifecycle_operations SET status='restoring' WHERE id=?1",
            [&id],
        )
        .unwrap();
        drop(db);
        let busy = host.install_locks().try_acquire(ID).unwrap();
        crate::installer::startup::reconcile(&host).unwrap();
        assert_eq!(leftovers::history(&host).unwrap()[0].status, "restoring");
        drop(busy);
        crate::installer::startup::reconcile(&host).unwrap();
        assert_eq!(leftovers::history(&host).unwrap()[0].status, "needs_review");
        assert!(!target.exists() && backup.is_file());
    }

    #[test]
    fn scoop_shims_never_receive_standalone_removal_permission() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let shims = dir.path().join("scoop/shims");
        fs::create_dir_all(&shims).unwrap();
        let target = shims.join("jbgit");
        fs::rename(dir.path().join("bin/jbgit"), &target).unwrap();
        let mut app = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        app.install_path = target.to_str().unwrap().into();
        host.db().unwrap().save_installed_app(&app).unwrap();
        assert!(actions::preview(&host, ID.into(), AllowRemoval).is_err());
        assert_eq!(
            fs::read(target).unwrap(),
            fs::read("/usr/bin/true").unwrap()
        );
        assert!(host
            .db()
            .unwrap()
            .installation(ID)
            .unwrap()
            .removal_grant
            .is_none());
    }

    #[test]
    fn committed_upgrade_reports_leftover_previous_without_mutating_it() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let backup = dir.path().join("previous");
        fs::write(&backup, b"original program").unwrap();
        let db = host.db().unwrap();
        let app = db.get_installed_app(ID).unwrap().unwrap();
        let snapshot=serde_json::json!({"app":app,"backup":backup,"old_proof":single_file::proof(&backup).unwrap(),"new_proof":single_file::proof(Path::new(&app.install_path)).unwrap()}).to_string();
        db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status) VALUES('upgrade',?1,?2,1,'single_upgrade',?3,'committed')",
            params![ID,db.installation(ID).unwrap().installation_id,snapshot]).unwrap();
        drop(db);
        crate::installer::startup::reconcile(&host).unwrap();
        crate::installer::startup::reconcile(&host).unwrap();
        let history = leftovers::history(&host).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].status, "needs_review");
        assert_eq!(history[0].backup.as_deref(), backup.to_str());
        assert_eq!(history[0].size_bytes, Some(16));
        assert_eq!(fs::read(backup).unwrap(), b"original program");
        assert_eq!(
            fs::read(app.install_path).unwrap(),
            fs::read("/usr/bin/true").unwrap()
        );
    }

    #[test]
    fn committed_single_file_reconciles_only_exact_live_generation_and_proofs() {
        for (case, expected) in [
            ("upgrade-kept", "available"),
            ("upgrade-cleaned", "completed"),
            ("fresh", "completed"),
            ("later-generation", "needs_review"),
            ("wrong-db-proof", "needs_review"),
            ("replaced-previous", "needs_review"),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let host = fixture(temp.path());
            let bin = temp.path().join("bin");
            let dir = bin.join(".yezi-Testing");
            let backup = dir.join("previous");
            let stage = dir.join("program");
            let fresh = case == "fresh";
            fs::create_dir(&dir).unwrap();
            let old_proof = if fresh {
                None
            } else {
                fs::write(&backup, b"previous binary").unwrap();
                Some(single_file::proof(&backup).unwrap())
            };
            let db = host.db().unwrap();
            let prior = db.installation(ID).unwrap();
            let mut app = db.get_managed_record(ID).unwrap().unwrap();
            let previous = (!fresh).then(|| app.clone());
            if !fresh {
                app.version = "2".into();
                db.save_installed_app(&app).unwrap();
            }
            let target = Path::new(&app.install_path);
            let sealed = single_file::proof(target).unwrap();
            let operation = "0123456789abcdef0123456789abcdef";
            let instance: &str = if fresh {
                operation
            } else {
                &prior.installation_id
            };
            let bound: &str = if case == "wrong-db-proof" {
                "foreign binding"
            } else {
                &sealed
            };
            db.exec_write(
                "UPDATE installation_instances SET installation_id=?2,layout='single_file',file_proof=?3 WHERE app_id=?1",
                params![ID,instance,bound],
            ).unwrap();
            let snapshot = serde_json::json!({
                "app":app, "previous":previous, "old_proof":old_proof, "backup":backup,
                "stage":stage,"new_proof":sealed
            })
            .to_string();
            db.exec_write(
                "INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status)
                 VALUES(?1,?2,?3,?4,?5,?6,'committed')",
                params![operation,ID,instance,prior.generation,if fresh{"single_install"}else{"single_upgrade"},snapshot],
            ).unwrap();
            if case == "later-generation" {
                // An unchanged-looking application can still be a later generation.
                db.save_installed_app(&app).unwrap();
            }
            drop(db);
            if case == "upgrade-cleaned" {
                fs::remove_file(&backup).unwrap();
                fs::remove_dir(&dir).unwrap();
            } else if case == "replaced-previous" {
                // Keep the original inode alive: identical replacement bytes
                // still do not confer authority to report a verified backup.
                fs::rename(&backup, temp.path().join("old")).unwrap();
                fs::write(&backup, b"previous binary").unwrap();
            }
            let backup_before = fs::read(&backup).ok();
            let target_before = fs::read(target).unwrap();
            let dir_existed = dir.is_dir();
            crate::installer::startup::reconcile(&host).unwrap();
            crate::installer::startup::reconcile(&host).unwrap();
            let history = leftovers::history(&host).unwrap();
            assert_eq!(history.len(), 1, "{case}");
            let row = &history[0];
            assert_eq!(row.status, expected, "{case}");
            let verified_upgrade = !fresh && expected != "needs_review";
            assert_eq!(
                row.previous_version.as_deref(),
                verified_upgrade.then_some("1"),
                "{case}"
            );
            if verified_upgrade {
                assert_eq!(row.version.as_deref(), Some("2"));
                assert_eq!(row.action, Some(leftovers::HistoryAction::Update));
            }
            assert_eq!(
                row.backup.as_deref(),
                if expected == "completed" {
                    None
                } else {
                    backup.to_str()
                },
                "{case}"
            );
            assert!(!row.can_restore && !row.can_delete);
            assert_eq!(fs::read(target).unwrap(), target_before, "{case}");
            assert_eq!(fs::read(&backup).ok(), backup_before, "{case}");
            assert_eq!(dir.is_dir(), dir_existed, "{case}");
        }
    }

    #[tokio::test]
    async fn second_runtime_reinstall_invalidates_old_restore_even_if_unmanaged_again() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        choose(&host, AllowRemoval).await;
        let app = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        let Outcome::Confirm { token, .. } = remove(&host, None).await.unwrap() else {
            panic!()
        };
        remove(&host, Some(token)).await.unwrap();
        let id = leftovers::history(&host).unwrap().remove(0).id;
        let backup = seed_legacy_quarantine(&host, &id, &fs::read("/usr/bin/true").unwrap());
        let restore = actions::preview(&host, id, Restore).unwrap();
        let other = yezi_db::Database::open(dir.path().join("db")).unwrap();
        other.save_installed_app(&app).unwrap();
        other.remove_installed_app(ID).unwrap();
        assert!(actions::apply(&host, restore.token).await.is_err());
        assert!(!Path::new(&app.install_path).exists());
        assert!(backup.is_file());
    }

    #[test]
    fn sidecar_vetoes_both_initial_binding_and_managed_updates() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let mut app = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        app.install_path.push_str(".exe");
        assert!(super::reject_package_entry(&host, &app).is_ok());
        fs::write(
            Path::new(&app.install_path).with_extension("shim"),
            "managed",
        )
        .unwrap();
        assert!(super::reject_package_entry(&host, &app).is_err());
        assert!(super::exact(&host, &app).is_err());
    }
    #[test]
    fn interrupted_shortcut_is_checked_as_a_link_not_a_program_install() {
        for changed in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let host = fixture(dir.path());
            let src = dir.path().join("tool.lnk");
            let dest = dir.path().join("quarantine/shortcut-op/shortcut.lnk");
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            fs::write(&src, b"shortcut").unwrap();
            let snapshot =
                serde_json::json!([{"path":src,"proof":single_file::proof(&src).unwrap()},dest])
                    .to_string();
            fs::rename(&src, &dest).unwrap();
            if changed {
                fs::write(&src, b"user shortcut").unwrap();
            }
            let db = host.db().unwrap();
            db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status) VALUES('shortcut',?1,?2,1,'shortcut',?3,'pending')",
                params![ID,db.installation(ID).unwrap().installation_id,snapshot]).unwrap();
            drop(db);
            crate::installer::startup::reconcile(&host).unwrap();
            let row = leftovers::history(&host).unwrap().remove(0);
            assert_eq!(
                row.status,
                if changed { "needs_review" } else { "completed" }
            );
            assert!(!row.can_restore && !row.can_delete);
            assert_eq!(fs::read(&dest).unwrap(), b"shortcut");
            assert_eq!(src.exists(), changed);
            assert!(host.db().unwrap().get_installed_app(ID).unwrap().is_some());
        }
    }

    #[tokio::test]
    async fn scan_after_crash_uses_original_receipt_and_rejects_later_installation() {
        use crate::installer::review::removed_evidence;
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        choose(&host, AllowRemoval).await;
        let app = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        let Outcome::Confirm { token, .. } = remove(&host, None).await.unwrap() else {
            panic!()
        };
        remove(&host, Some(token)).await.unwrap();
        let row = leftovers::history(&host).unwrap().remove(0);
        let guard = host.install_locks().try_acquire(ID).unwrap();
        let stamp = guard.app_revision(ID).unwrap();
        assert!(removed_evidence(&host, &row, &stamp).unwrap().is_empty());
        assert!(removed_evidence(&host, &row, "different").is_err());
        let other = yezi_db::Database::open(dir.path().join("db")).unwrap();
        other.save_installed_app(&app).unwrap();
        other.remove_installed_app(ID).unwrap();
        assert!(removed_evidence(&host, &row, &stamp).is_err());
    }

    #[test]
    fn previous_location_is_durable_before_parking_and_not_final_on_commit_failure() {
        use crate::installer::review::Previous;
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let app = host.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        let backup = dir.path().join("previous");
        let journal = Previous::new(&host, Some(&app)).unwrap();
        assert!(Previous::default().prepare(&backup).is_err());
        journal.prepare(&backup).unwrap();
        let other = yezi_db::Database::open(dir.path().join("db")).unwrap();
        let visible = || {
            let row = other.installation_history_page(0, 1).unwrap().remove(0);
            serde_json::from_str::<leftovers::History>(&row.detail).unwrap()
        };
        assert!(Path::new(&app.install_path).exists() && !backup.exists());
        assert_eq!(visible().backup.as_deref(), backup.to_str());
        assert_eq!(visible().status, "needs_review");
        let db = host.db().unwrap();
        assert!(db
            .durable(|| {
                journal.finish(&db, &backup)?;
                Err::<(), _>(rusqlite::Error::InvalidQuery)
            })
            .is_err());
        assert_eq!(visible().status, "needs_review");
        assert!(db
            .durable(|| journal.finish(&db, &dir.path().join("other")))
            .is_err());
    }

    #[test]
    fn reimport_cannot_orphan_an_active_cli_entry() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let db = host.db().unwrap();
        let instance = db.installation(ID).unwrap();
        let app = db.get_installed_app(ID).unwrap().unwrap();
        db.exec_write(
            "INSERT INTO cli_paths VALUES(?1,'owned',?2,'stamp')",
            params![instance.installation_id, app.install_path],
        )
        .unwrap();
        assert!(crate::installer::managed::record_installed(&db, &app).is_err());
        assert_eq!(db.installation(ID).unwrap(), instance);
        assert!(db
            .record_exists(
                "SELECT 1 FROM cli_paths WHERE installation_id=?1",
                [&instance.installation_id]
            )
            .unwrap());
    }
}
