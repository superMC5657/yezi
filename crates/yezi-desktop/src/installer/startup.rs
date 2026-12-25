//! Startup never launches a program. Only engine-owned publication may
//! automatically reverse a journaled switch with independent identity proof.
//! An interrupted operation is not a successful uninstall. Offer a new,
//! separately confirmed recovery only for completely verified files.
use super::{leftovers::History, protected::Files, single_file::proof, InstallerHost};
use crate::AppResult;
use rusqlite::{params, OptionalExtension};
use std::{fs, io, path::Path};
use yezi_db::{lifecycle::Interrupted, Database};
use yezi_model::models::InstalledApp;

#[cfg(target_os = "linux")]
pub fn refresh_deb(state: &dyn InstallerHost) -> AppResult<()> {
    super::deb::reconcile_install(state)
}

pub fn reconcile(state: &dyn InstallerHost) -> AppResult<()> {
    super::publication::reconcile(state)?;
    if let Err(error) = super::terminal::reconcile(state) {
        log::warn!("命令入口待核对：{error}");
    }
    #[cfg(windows)]
    if state.windows_discovery() {
        if let Err(error) = super::leftovers::reconcile(state) {
            log::warn!("恢复材料待核对：{error}");
        }
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = super::deb::reconcile_install(state) {
        log::warn!("deb 安装待核对：{error}");
    }
    let rows = state.db()?.interrupted_operations()?;
    for op in rows {
        if let Err(e) = check(state, &op) {
            log::warn!("未完成的安装操作待核对：{e}");
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct SingleFileInstall {
    app: InstalledApp,
    backup: String,
    previous: Option<InstalledApp>,
    old_proof: Option<String>,
    stage: Option<String>,
    new_proof: Option<String>,
}

struct Committed<'a> {
    app: &'a InstalledApp,
    file_proof: &'a str,
    generation: i64,
}
impl Committed<'_> {
    fn matches_db(&self, db: &Database, op: &Interrupted) -> rusqlite::Result<bool> {
        // Icons are catalog presentation metadata, not columns of the
        // installed-app record. Verify all actual persisted fields.
        let mut app = self.app.clone();
        app.icon = None;
        app.icon_bg = None;
        if db.get_managed_record(&op.app_id)?.as_ref() != Some(&app) {
            return Ok(false);
        }
        Ok(db
            .installation(&op.app_id)
            .optional()?
            .is_some_and(|active| {
                active.installation_id == op.installation_id
                    && active.generation == self.generation
                    && active.layout == "single_file"
                    && active.file_proof.as_deref() == Some(self.file_proof)
            }))
    }
}

// This only classifies durable evidence. In particular, "completed" never
// deletes an empty staging directory, and "available" never moves previous.
fn verify_committed<'a>(
    state: &dyn InstallerHost,
    guard: &super::engine::InstallLockGuard,
    op: &Interrupted,
    install: &'a SingleFileInstall,
    row: &mut History,
) -> AppResult<Option<Committed<'a>>> {
    let target = Path::new(&row.target);
    let backup = Path::new(&install.backup);
    let (Some(new), Some(stage)) = (
        install.new_proof.as_deref(),
        install.stage.as_deref().map(Path::new),
    ) else {
        return Ok(None);
    };
    let Some(dir) = stage.parent() else {
        return Ok(None);
    };
    let old = install.old_proof.as_deref();
    let generation = match op.kind.as_str() {
        "single_upgrade"
            if old.is_some_and(|id| !id.is_empty() && id != new)
                && install.previous.as_ref().is_some_and(|app| {
                    app.app_id == op.app_id && app.install_path == row.target
                }) =>
        {
            op.generation.checked_add(1)
        }
        "single_install"
            if old.is_none() && install.previous.is_none() && op.installation_id == op.id =>
        {
            Some(op.generation)
        }
        _ => None,
    };
    let Some(generation) = generation.filter(|value| *value > 0) else {
        return Ok(None);
    };
    if new.is_empty()
        || op.id.len() != 32
        || !op.id.bytes().all(|b| b.is_ascii_hexdigit())
        || dir.parent() != target.parent()
        || !dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.strip_prefix(".yezi-").is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
                })
            })
        || stage != dir.join("program")
        || backup != dir.join("previous")
        || target == stage
        || target == backup
    {
        return Ok(None);
    }
    let sealed = Committed {
        app: &install.app,
        file_proof: new,
        generation,
    };
    {
        let db = state.db()?;
        if !sealed.matches_db(&db, op)? {
            return Ok(None);
        }
    }
    guard.lock_path(dir)?;
    if proof(target).as_deref().ok() != Some(new) {
        return Ok(None);
    }
    fn missing(error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::NotFound
    }
    let previous = match fs::symlink_metadata(dir) {
        Err(e) if missing(&e) => None,
        Ok(m) if m.is_dir() && super::single_file::checked_dir(dir).is_ok() => {
            let mut entries = fs::read_dir(dir)?;
            match entries.next().transpose()? {
                None => None,
                Some(entry)
                    if entry.file_name().as_os_str() == std::ffi::OsStr::new("previous")
                        && entries.next().is_none() =>
                {
                    let Some(old) = old else {
                        return Ok(None);
                    };
                    let meta = fs::symlink_metadata(backup)?;
                    if !meta.is_file() || proof(backup).as_deref().ok() != Some(old) {
                        return Ok(None);
                    }
                    Some(meta.len())
                }
                _ => return Ok(None), // includes a leftover staged program
            }
        }
        _ => return Ok(None),
    };
    row.status = if previous.is_some() {
        "available"
    } else {
        "completed"
    }
    .into();
    if op.kind == "single_upgrade" {
        row.previous_version = install
            .previous
            .as_ref()
            .filter(|old| old.version != install.app.version)
            .map(|old| old.version.clone());
    }
    row.size_bytes = previous;
    if previous.is_none() {
        row.backup = None;
    }
    Ok(Some(sealed))
}

fn check(state: &dyn InstallerHost, op: &Interrupted) -> AppResult<()> {
    let guard = state.install_locks().try_acquire(&op.app_id)?;
    let mut link_proof = None;
    let mut install_snapshot = None;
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
            previous_version: None,
            action: None,
            size_bytes: None,
            can_restore: false,
            can_delete: false,
            can_rescan: false,
        }
    } else if op.kind == "uninstall" {
        serde_json::from_str(op.detail.as_deref().ok_or("缺少原操作记录")?)?
    } else {
        let install: SingleFileInstall = serde_json::from_str(&op.snapshot)?;
        let row = History {
            id: op.id.clone(),
            installation_id: Some(op.installation_id.clone()),
            app_id: install.app.app_id.clone(),
            target: install.app.install_path.clone(),
            name: install.app.app_name.clone(),
            version: Some(install.app.version.clone()),
            created: op.created,
            status: op.status.clone(),
            backup: Some(install.backup.clone()),
            digest: None,
            previous_version: None,
            action: None,
            size_bytes: None,
            can_restore: false,
            can_delete: false,
            can_rescan: false,
        };
        install_snapshot = Some(install);
        row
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
    let committed = if op.status == "committed" {
        if let Some(install) = install_snapshot.as_ref() {
            verify_committed(state, &guard, op, install, &mut row).unwrap_or(None)
        } else {
            None
        }
    } else {
        None
    };
    let db = state.db()?;
    let detail = serde_json::to_string(&row)?;
    db.durable(|| {
        if let Some(verified) = committed {
            if !verified.matches_db(&db, op)? {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }
        if db.exec_write(
            "UPDATE lifecycle_operations SET status=?1
             WHERE id=?2 AND status=?3 AND snapshot=?4 AND app_id=?5 AND installation_id=?6
               AND generation=?7 AND kind=?8",
            params![
                row.status,
                op.id,
                op.status,
                op.snapshot,
                op.app_id,
                op.installation_id,
                op.generation,
                op.kind
            ],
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
