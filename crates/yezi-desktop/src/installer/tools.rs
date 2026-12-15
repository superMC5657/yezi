//! Authorization for exactly one imported program. Binding an update target
//! never grants removal; consent is tied to the installation and object proof.
use super::{
    actions::LifecycleAction,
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
    let (app, instance) = {
        let db = state.db()?;
        (
            (if revoke {
                db.get_managed_record(id)?
            } else {
                db.get_installed_app(id)?
            })
            .ok_or("请刷新已安装列表")?,
            db.installation(id)?,
        )
    };
    guard.lock_installed(&app)?;
    Ok((guard, app, instance))
}

fn exact(state: &dyn InstallerHost, app: &InstalledApp) -> AppResult<String> {
    let path = Path::new(&app.install_path);
    if app
        .uninstall_command
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || plan::detect_external_pm(path, None).is_some()
        || ["deb", "rpm", "msi", "pkg", "setup_exe"].contains(&app.install_method.as_str())
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .is_none_or(|n| !single_file::safe_component(n) || n.starts_with(['.', '-']))
        || [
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
        .any(|p| path.starts_with(p))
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
    if (state.package_probe())(&app.install_path).is_some() {
        return Err("文件有系统安装记录，请使用原安装器".into());
    }
    single_file::validate_binary(path, yezi_assets::TargetHost::current())?;
    if single_file::proof(path)? != proof {
        return Err("文件已变化".into());
    }
    Ok(proof)
}

pub(super) fn removal_files(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    instance: &Installation,
) -> AppResult<Files> {
    let path = Path::new(&app.install_path);
    let expected = instance.file_proof.as_deref().ok_or(DENIED)?;
    let owned =
        instance.ownership == "yezi" && app.install_scope == Some(InstallScope::YeziPortable);
    let proof = match instance.layout.as_str() {
        "appimage" if owned => {
            protected::owned(state, &app.app_id, path)?;
            single_file::proof(path)?
        }
        "single_file"
            if owned
                || (instance.ownership == "external"
                    && app.install_scope == Some(InstallScope::ExternalInplace)
                    && instance.removal_grant.as_deref() == Some(expected)) =>
        {
            exact(state, app)?
        }
        _ => return Err(DENIED.into()),
    };
    if proof != expected {
        return Err("程序身份已变化，请重新核对或选择「从列表移除」".into());
    }
    Files::one(path, &proof)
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
    if app.install_scope != Some(InstallScope::ExternalInplace)
        || !matches!(instance.layout.as_str(), "unknown" | "single_file")
        || !matches!(instance.ownership.as_str(), "unknown" | "external")
    {
        return Err("仅可为纳管的外部独立程序设置权限".into());
    }
    let (detail, proof) = match action {
        RevokeRemoval if instance.removal_grant.is_some() => {
            ("撤销移除授权；保留程序文件和管理记录。", String::new())
        }
        BindFile => (
            "仅绑定此文件用于升级，不允许移除，并撤销旧授权。",
            exact(state, app)?,
        ),
        AllowRemoval => (
            "授权在下次确认卸载后仅隔离此文件，不移除配置或目录。可在卸载前撤销授权。",
            exact(state, app)?,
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

fn identity(guard: &InstallLockGuard, instance: &Installation, proof: &str) -> AppResult<String> {
    Ok(serde_json::to_string(&(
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
        identity(&guard, &instance, &proof)?,
    ))
}

pub(super) fn apply(
    state: &dyn InstallerHost,
    id: &str,
    action: LifecycleAction,
    expected: &str,
) -> AppResult<()> {
    let (guard, app, instance) = current(
        state,
        id,
        matches!(action, RevokeRemoval | LifecycleAction::PathRemove),
    )?;
    let (_, _, proof) = review_file(state, &app, &instance, action)?;
    if identity(&guard, &instance, &proof)? != expected {
        return Err("程序、权限或安装记录已变化，请重新确认".into());
    }
    guard.invalidate()?;
    if matches!(
        action,
        LifecycleAction::PathAdd | LifecycleAction::PathRemove
    ) {
        return command_path::apply(
            state,
            &instance,
            Path::new(&app.install_path),
            action == LifecycleAction::PathRemove,
            &proof,
        );
    }
    let db = state.db()?;
    db.durable(||{
        db.advance_preview(&instance)?;
        let count=if action==RevokeRemoval{
            db.exec_write("UPDATE installation_instances SET removal_grant=NULL WHERE installation_id=?1",[&instance.installation_id])?
        }else{
            db.exec_write("UPDATE installation_instances SET layout='single_file',ownership='external',file_proof=?1,removal_grant=?2 WHERE installation_id=?3",
                params![proof,(action==AllowRemoval).then_some(&proof),instance.installation_id])?
        };
        if count!=1 {return Err(rusqlite::Error::QueryReturnedNoRows);}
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
        "single_file" if instance.file_proof.as_deref() == Some(&exact(state, app)?) => (),
        "directory" if instance.ownership == "yezi" => {
            let files = Files::checked(app, instance.file_proof.as_deref())?;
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

pub fn require_path_detached(db: &yezi_db::Database, instance: &Installation) -> AppResult<()> {
    if db.record_exists(
        "SELECT 1 FROM cli_paths WHERE installation_id=?1",
        [&instance.installation_id],
    )? {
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
    async fn external_binding_does_not_grant_removal_and_restore_never_clobbers() {
        let dir = tempfile::tempdir().unwrap();
        let host = fixture(dir.path());
        let bin = dir.path().join("bin");
        let target = bin.join("jbgit");
        choose(&host, BindFile).await;
        assert!(remove(&host, None).await.is_err());
        choose(&host, AllowRemoval).await;
        let Outcome::Confirm { token, .. } = remove(&host, None).await.unwrap() else {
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
        assert!(row.can_restore && !row.can_delete);
        let plan = actions::preview(&host, row.id.clone(), Restore).unwrap();
        fs::write(&target, b"user").unwrap();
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
        let backup = std::path::PathBuf::from(row.backup.unwrap()).join("jbgit");
        let busy = host.install_locks().try_acquire(ID).unwrap();
        crate::installer::startup::reconcile(&host).unwrap();
        assert_eq!(leftovers::history(&host).unwrap()[0].status, "restoring");
        drop(busy);
        crate::installer::startup::reconcile(&host).unwrap();
        assert_eq!(leftovers::history(&host).unwrap()[0].status, "needs_review");
        assert!(!target.exists() && backup.is_file());
    }
}
