//! Recovery is a new, separately confirmed operation. The history payload is
//! display data: reconstruct the exact allow-list from the original intent.
use super::{
    engine::InstallLockGuard,
    leftovers::History,
    protected::{self, Files},
    single_file::proof,
    InstallerHost,
};
use crate::AppResult;
use rusqlite::params;
use std::{
    fs,
    path::{Component, Path},
};
use yezi_model::models::InstalledApp;

const INVALID: &str = "无法核对原安装与恢复材料，请手动核对";
struct Restore {
    row: History,
    raw: String,
    original: Files,
    backup: Files,
    guard: InstallLockGuard,
}

fn inspect(state: &dyn InstallerHost, id: &str) -> AppResult<Restore> {
    if id.len() != 48 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(INVALID.into());
    }
    let raw = state
        .db()?
        .uninstall_detail(id, "operation")?
        .ok_or(INVALID)?;
    let row: History = serde_json::from_str(&raw).map_err(|_| INVALID)?;
    let backup_dir = state
        .installer_data_dir()
        .ok_or(INVALID)?
        .join("quarantine")
        .join(id);
    if id != row.id
        || row.status != "removed"
        || row.installation_id.is_none()
        || row.backup.as_deref() != Some(backup_dir.to_str().ok_or(INVALID)?)
    {
        return Err(INVALID.into());
    }
    let guard = state.install_locks().try_acquire(&row.app_id)?;
    let snapshot: String = {
        let db = state.db()?;
        if db.get_managed_record(&row.app_id)?.is_some() {
            return Err("已重新安装，不能覆盖当前程序".into());
        }
        db.query_scalar_opt("SELECT snapshot FROM lifecycle_operations WHERE id=?1 AND app_id=?2 AND installation_id=?3 AND kind='uninstall' AND status='removed'",
            params![id,row.app_id,row.installation_id])?.ok_or(INVALID)?
    };
    let (app, _, sealed): (InstalledApp, Option<String>, Option<String>) =
        serde_json::from_str(&snapshot).map_err(|_| INVALID)?;
    if app.app_id != row.app_id || app.install_path != row.target {
        return Err(INVALID.into());
    }
    let sealed = sealed.ok_or(INVALID)?;
    let target = Path::new(&row.target);
    let original =
        serde_json::from_str::<Files>(&sealed).or_else(|_| Files::one(target, &sealed))?;
    let main = target.strip_prefix(&original.root).map_err(|_| INVALID)?;
    if !original.root.is_absolute()
        || !original.entries.contains_key(main)
        || row.digest.as_deref()
            != Some(
                serde_json::to_string(&original)
                    .map_err(|_| INVALID)?
                    .as_str(),
            )
    {
        return Err(INVALID.into());
    }
    guard.lock_path(if original.entries.len() == 1 {
        target
    } else {
        &original.root
    })?;
    guard.lock_path(&backup_dir)?;
    for (rel, identity) in &original.entries {
        if rel.as_os_str().is_empty()
            || rel
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(INVALID.into());
        }
        let dest = original.root.join(rel);
        protected::owned(state, &app.app_id, &dest)?;
        if !matches!(fs::symlink_metadata(&dest),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
            return Err(format!("原位置已占用，不会覆盖：{}", dest.display()).into());
        }
        // Only restore into the original, still present directory. Never
        // reconstruct a deleted parent through a newly inserted link.
        super::single_file::checked_dir(dest.parent().ok_or(INVALID)?)?;
        if proof(&backup_dir.join(rel))? != *identity {
            return Err(INVALID.into());
        }
    }
    let backup = Files {
        root: backup_dir,
        entries: original.entries.clone(),
    };
    Ok(Restore {
        row,
        raw,
        original,
        backup,
        guard,
    })
}

fn binding(state: &dyn InstallerHost, plan: &Restore) -> AppResult<String> {
    Ok(serde_json::to_string(&(
        &plan.raw,
        state.db()?.installation_revision(&plan.row.app_id)?,
        plan.guard.revision()?,
    ))?)
}

pub(super) fn preview(
    state: &dyn InstallerHost,
    id: &str,
) -> AppResult<(String, String, String, String)> {
    let p = inspect(state, id)?;
    let snapshot = binding(state, &p)?;
    Ok((
        format!("backup:{id}"),
        p.row.target,
        format!(
            "从 {} 恢复 {} 个文件；不覆盖已有文件，不自动重新纳管。",
            p.backup.root.display(),
            p.original.entries.len()
        ),
        snapshot,
    ))
}

pub(super) fn apply(state: &dyn InstallerHost, id: &str, expected: &str) -> AppResult<()> {
    let mut plan = inspect(state, id)?;
    if expected != binding(state, &plan)? {
        return Err(INVALID.into());
    }
    plan.guard.invalidate()?;
    let mut mark = |old: &str, new: &str| -> AppResult<()> {
        plan.row.status = new.into();
        let updated = serde_json::to_string(&plan.row).map_err(|_| INVALID)?;
        let db = state.db()?;
        db.durable(||{
            if db.exec_write("UPDATE lifecycle_operations SET status=?1 WHERE id=?2 AND status=?3",params![new,id,old])?!=1 ||
               db.exec_write("UPDATE uninstall_history SET detail=?1 WHERE id=?2 AND kind='operation' AND detail=?3",params![updated,id,plan.raw])?!=1 {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            Ok(())
        })?;
        plan.raw = updated;
        Ok(())
    };
    mark("removed", "restoring")?;
    if let Err(error) = plan.backup.move_to(&plan.original.root) {
        let _ = mark("restoring", "needs_review");
        return Err(error);
    }
    mark("restoring", "restored").map_err(|error| format!("文件已恢复，记录待核对：{error}").into())
}
