//! Backup, file-ownership and command-entry previews. Only an unguessable,
//! one-shot token comes back at commit; never a path or command supplied by UI.
use super::{leftovers::History, review::random_id, InstallerHost};
use crate::AppResult;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Mutex, time::Instant};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleAction {
    Restore,
    DeleteBackup,
    BindFile,
    AllowRemoval,
    RevokeRemoval,
    PathAdd,
    PathRemove,
}

#[derive(Serialize, Clone)]
pub struct ActionPreview {
    pub token: String,
    pub target: String,
    pub detail: String,
}

struct Permit {
    issued: Instant,
    id: String,
    action: LifecycleAction,
    resource: String,
    epoch: i64,
    for_update: bool,
    proof: String,
}

#[derive(Default)]
pub(super) struct ActionTickets(Mutex<HashMap<String, Permit>>);

impl ActionTickets {
    pub(super) fn revoke(&self, token: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(token)
            .is_some()
    }
}

fn backup(state: &dyn InstallerHost, id: &str, delete: bool) -> AppResult<(History, String)> {
    let raw = state
        .db()?
        .uninstall_detail(id, "backup")?
        .ok_or("备份记录不存在")?;
    let row: History = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    if row.id != id
        || row
            .installation_id
            .as_deref()
            .unwrap_or_default()
            .is_empty()
        || row.backup.is_none()
    {
        return Err("无原始安装凭据，备份只读".into());
    }
    if delete {
        return Err("暂不支持删除恢复材料，请保留完整备份".into());
    }
    let proof = super::leftovers::check_backup(state, &row, delete)?;
    Ok((row, proof))
}

pub fn preview(
    state: &dyn InstallerHost,
    id: String,
    action: LifecycleAction,
) -> AppResult<ActionPreview> {
    let plan = match action {
        LifecycleAction::Restore if state.db()?.uninstall_detail(&id, "operation")?.is_some() => {
            super::recovery::preview(state, &id)?
        }
        LifecycleAction::Restore | LifecycleAction::DeleteBackup => {
            let (row, raw) = backup(state, &id, action == LifecycleAction::DeleteBackup)?;
            (
                format!("backup:{id}"),
                row.target,
                row.backup.unwrap_or_default(),
                raw,
            )
        }
        _ => super::tools::preview(state, &id, action)?,
    };
    issue(state, id, action, plan, false)
}

pub(super) fn issue(
    state: &dyn InstallerHost,
    id: String,
    action: LifecycleAction,
    (resource, target, detail, proof): (String, String, String, String),
    for_update: bool,
) -> AppResult<ActionPreview> {
    let token = random_id()?;
    let epoch = state.db()?.next_action_epoch(&resource)?;
    let tickets = &state.install_locks().leftovers.actions;
    let mut active = tickets.0.lock().unwrap_or_else(|p| p.into_inner());
    active.retain(|_, p| p.issued.elapsed().as_secs() < 300 && p.resource != resource);
    if active.len() >= 128 {
        return Err("未完成的确认过多，请先关闭其他窗口".into());
    }
    active.insert(
        token.clone(),
        Permit {
            issued: Instant::now(),
            action,
            id,
            resource,
            epoch,
            for_update,
            proof,
        },
    );
    Ok(ActionPreview {
        token,
        target,
        detail,
    })
}

fn claim(state: &dyn InstallerHost, token: &str) -> AppResult<Permit> {
    let p = state
        .install_locks()
        .leftovers
        .actions
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(token)
        .ok_or("请求已失效，请重新预览")?;
    if p.issued.elapsed().as_secs() >= 300
        || !state.db()?.claim_action_epoch(&p.resource, p.epoch)?
    {
        return Err("请求已失效，请重新预览".into());
    }
    Ok(p)
}

/// A confirmed update consumes the file ticket under the installer lock.
/// A manual binding, removal grant or checksum approval cannot resume a different operation.
pub(super) async fn bind_for_update(
    state: &dyn InstallerHost,
    guard: super::engine::InstallLockGuard,
    id: &str,
    token: &str,
) -> AppResult<()> {
    let permit = claim(state, token)?;
    if permit.action != LifecycleAction::BindFile || permit.id != id || !permit.for_update {
        return Err("升级确认与目标不符，请重新确认".into());
    }
    let access = super::blocking_io::FileContext::capture(state)?;
    let id = id.to_owned();
    super::run_blocking(move || {
        super::tools::apply_grant_locked(&access, &id, permit.action, &permit.proof, &guard)
    })
    .await?
}

pub async fn apply(state: &dyn InstallerHost, token: String) -> AppResult<()> {
    let p = claim(state, &token)?;
    match p.action {
        LifecycleAction::Restore if state.db()?.uninstall_detail(&p.id, "operation")?.is_some() => {
            super::recovery::apply(state, &p.id, &p.proof)
        }
        LifecycleAction::Restore | LifecycleAction::DeleteBackup => {
            let delete = p.action == LifecycleAction::DeleteBackup;
            let (_, current) = backup(state, &p.id, delete)?;
            if p.proof != current {
                return Err("备份已发生变化".into());
            }
            super::leftovers::execute_backup(state, p.id, delete, p.proof).await
        }
        _ => super::tools::apply(state, &p.id, p.action, &p.proof),
    }
}
