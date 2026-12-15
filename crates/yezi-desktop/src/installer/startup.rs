//! Startup reconciliation never runs a program or mutates the filesystem.
//! An interrupted operation is not a successful uninstall. Offer a new,
//! separately confirmed recovery only for completely verified files.
use super::{leftovers::History, protected::Files, single_file::proof, InstallerHost};
use crate::AppResult;
use rusqlite::params;
use std::{fs, path::Path};
use yezi_db::lifecycle::Interrupted;
use yezi_model::models::InstalledApp;

pub fn reconcile(state: &dyn InstallerHost) -> AppResult<()> {
    if let Err(error) = super::terminal::reconcile(state) {
        log::warn!("命令入口待核对：{error}");
    }
    #[cfg(windows)]
    if state.windows_discovery() {
        if let Err(error) = super::leftovers::reconcile(state) {
            log::warn!("恢复材料待核对：{error}");
        }
    }
    let rows = state.db()?.interrupted_operations()?;
    for op in rows {
        if let Err(e) = check(state, &op) {
            log::warn!("未完成的安装操作待核对：{e}");
        }
    }
    Ok(())
}

fn check(state: &dyn InstallerHost, op: &Interrupted) -> AppResult<()> {
    let guard = state.install_locks().try_acquire(&op.app_id)?;
    let mut link_proof = None;
    let mut row: History = if op.kind == "shortcut" {
        #[derive(serde::Deserialize)]
        struct Link {
            path: String,
            proof: String,
        }
        let (link, backup): (Link, String) = serde_json::from_str(&op.snapshot)?;
        let root = state
            .installer_data_dir()
            .ok_or("缺少恢复目录")?
            .join("quarantine");
        let dest = Path::new(&backup);
        if dest.parent().and_then(Path::parent) != Some(root.as_path())
            || dest.file_name() != Some("shortcut.lnk".as_ref())
            || !dest
                .parent()
                .and_then(Path::file_name)
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("shortcut-"))
            || !Path::new(&link.path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        {
            return Err("快捷方式隔离路径无效".into());
        }
        link_proof = Some(link.proof);
        History {
            id: op.id.clone(),
            installation_id: Some(op.installation_id.clone()),
            app_id: op.app_id.clone(),
            target: link.path,
            name: op.app_id.clone(),
            version: None,
            created: op.created,
            status: op.status.clone(),
            backup: Some(backup),
            digest: None,
            size_bytes: None,
            can_restore: false,
            can_delete: false,
            can_rescan: false,
        }
    } else if op.kind == "uninstall" {
        serde_json::from_str(op.detail.as_deref().ok_or("缺少原操作记录")?)?
    } else {
        #[derive(serde::Deserialize)]
        struct Install {
            app: InstalledApp,
            backup: String,
        }
        let install: Install = serde_json::from_str(&op.snapshot)?;
        History {
            id: op.id.clone(),
            installation_id: Some(op.installation_id.clone()),
            app_id: install.app.app_id,
            target: install.app.install_path,
            name: install.app.app_name,
            version: Some(install.app.version),
            created: op.created,
            status: op.status.clone(),
            backup: Some(install.backup),
            digest: None,
            size_bytes: None,
            can_restore: false,
            can_delete: false,
            can_rescan: false,
        }
    };
    if row.id != op.id
        || row.app_id != op.app_id
        || row.installation_id.as_ref() != Some(&op.installation_id)
        || row.status != op.status
    {
        return Err("原操作与历史不符".into());
    }
    let target = Path::new(&row.target);
    if !target.is_absolute() {
        return Err("无法核实程序路径".into());
    }
    guard.lock_path(target)?;
    row.status = "needs_review".into();
    if op.kind == "uninstall" && row.digest.is_some() {
        let (app, _, sealed): (InstalledApp, Option<String>, Option<String>) =
            serde_json::from_str(&op.snapshot)?;
        let sealed = sealed.ok_or("缺少原安装信息")?;
        let files =
            serde_json::from_str::<Files>(&sealed).or_else(|_| Files::one(target, &sealed))?;
        let root = state
            .installer_data_dir()
            .ok_or("无数据目录")?
            .join("quarantine")
            .join(&op.id);
        if app.app_id != row.app_id
            || app.install_path != row.target
            || row.digest.as_ref() != Some(&serde_json::to_string(&files)?)
            || files.entries.is_empty()
            || op.id.len() != 48
            || !op.id.bytes().all(|c| c.is_ascii_hexdigit())
            || !files.entries.contains_key(
                target
                    .strip_prefix(&files.root)
                    .map_err(|_| "非原安装路径")?,
            )
            || row.backup.as_deref() != root.to_str()
            || files.entries.keys().any(|k| {
                k.components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            })
        {
            return Err("隔离凭据不一致".into());
        }
        guard.lock_path(&root)?;
        let missing = |p: &Path| matches!(fs::symlink_metadata(p),Err(e) if e.kind()==std::io::ErrorKind::NotFound);
        if op.status == "restoring"
            && files.entries.iter().all(|(rel, identity)| {
                missing(&root.join(rel))
                    && proof(&files.root.join(rel)).as_ref().ok() == Some(identity)
            })
        {
            row.status = "restored".into();
        } else if op.status == "pending"
            && files.entries.iter().all(|(rel, identity)| {
                missing(&files.root.join(rel))
                    && proof(&root.join(rel)).as_ref().ok() == Some(identity)
            })
        {
            row.status = "removed".into();
        }
    } else if let Some(backup) = row.backup.as_ref() {
        if let Some(expected) = link_proof {
            guard.lock_path(Path::new(backup))?;
            if matches!(fs::symlink_metadata(target),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
                && proof(Path::new(backup)).ok() == Some(expected)
            {
                row.status = "completed".into();
            }
        }
        // Missing backup is not proof of a completed rollback.
        row.size_bytes = fs::symlink_metadata(backup)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len());
    }
    let db = state.db()?;
    let detail = serde_json::to_string(&row)?;
    db.durable(|| {
        if db.exec_write(
            "UPDATE lifecycle_operations SET status=?1 WHERE id=?2 AND status=?3 AND snapshot=?4",
            params![row.status, op.id, op.status, op.snapshot],
        )? != 1
            || db.uninstall_detail(&op.id, "operation")? != op.detail
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        if row.status == "removed" {
            let instance = db.installation(&row.app_id)?;
            if instance.installation_id != op.installation_id
                || instance.generation != op.generation
            {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            db.remove_installed_app(&row.app_id)?;
        }
        db.save_uninstall_history(&op.id, "operation", &detail)
    })?;
    Ok(())
}
