use super::InstallerHost;
use serde::Serialize;
#[cfg(any(windows, test))]
mod policy;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::{attest, capture, reconcile, scan};
#[cfg(windows)]
pub(super) use windows::{
    file_proof, pin_path, pin_private_command_dir, pin_program, private, quarantine_file,
    verify_downloaded,
};
#[cfg(windows)]
pub(super) fn is_local_path(path: &str) -> bool {
    windows::is_local_path(path)
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateKind {
    File,
    Directory,
    Registry,
}
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceState {
    Verified,
    Possible,
    Conflict,
    Blocked,
}
#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub id: usize,
    pub kind: CandidateKind,
    pub target: String,
    pub evidence: EvidenceState,
    pub reason: String,
    pub size_bytes: Option<u64>,
    pub can_clean: bool,
    pub can_open: bool,
}
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    NeedsReview {
        message: String,
    },
    Cancelled,
    Confirm {
        app_id: String,
        name: String,
        version: String,
        source: String,
        external_single_file: bool,
        target: String,
        package: Option<String>,
        token: String,
        purge: bool,
    },
    Done {
        token: String,
        items: Vec<String>,
        candidates: Vec<Candidate>,
        read_only: Vec<String>,
        warning: Option<String>,
    },
}
impl Outcome {
    pub(super) fn done() -> Self {
        Self::completed(None)
    }
    pub(super) fn completed(warning: Option<String>) -> Self {
        Self::Done {
            token: String::new(),
            items: vec![],
            candidates: vec![],
            read_only: vec![],
            warning,
        }
    }
}

#[derive(Default)]
pub(super) struct Sessions {
    pub(super) actions: super::actions::ActionTickets,
    pub(super) reviews: super::review::Reviews,
    #[cfg(windows)]
    pending: std::sync::Mutex<std::collections::HashMap<String, windows::Plan>>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Report {
    pub cleaned: Vec<String>,
    pub failed: Vec<String>,
    pub backups: Vec<String>,
}

pub fn revoke(state: &dyn InstallerHost, token: &str) -> bool {
    let sessions = &state.install_locks().leftovers;
    #[cfg(windows)]
    if sessions
        .pending
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(token)
        .is_some()
    {
        return true;
    }
    sessions.reviews.revoke(token) || sessions.actions.revoke(token)
}

/// Deliberately takes no UI-supplied path. Windows rechecks the reviewed
/// directory and keeps the verified handles alive through shell dispatch.
pub fn open_directory(
    state: &dyn InstallerHost,
    token: &str,
    id: usize,
    open: fn(&std::path::Path) -> crate::AppResult<bool>,
) -> crate::AppResult<bool> {
    #[cfg(windows)]
    return windows::open_directory(state, token, id, open);
    #[cfg(not(windows))]
    {
        let _ = (state, token, id, open);
        Err("当前系统无可打开的残留目录".into())
    }
}

pub async fn clean(
    state: &dyn InstallerHost,
    token: String,
    selected: Vec<usize>,
) -> crate::AppResult<Report> {
    #[cfg(windows)]
    return windows::clean(state, token, selected).await;
    #[cfg(not(windows))]
    {
        let _ = (&state.install_locks().leftovers, token, selected);
        Err("仅 Windows 支持残留清理".into())
    }
}

#[derive(Debug, Clone, serde::Deserialize, Serialize)]
pub struct History {
    pub id: String,
    pub app_id: String,
    pub name: String,
    pub created: i64,
    pub target: String,
    pub backup: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    #[serde(default)]
    pub installation_id: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub can_restore: bool,
    #[serde(default)]
    pub can_delete: bool,
    #[serde(default)]
    pub can_rescan: bool,
}

pub fn history(state: &dyn InstallerHost) -> crate::AppResult<Vec<History>> {
    history_page(state, 0, 100)
}

pub fn history_page(
    state: &dyn InstallerHost,
    offset: u32,
    count: u32,
) -> crate::AppResult<Vec<History>> {
    let rows = state.db()?.installation_history_page(offset, count)?;
    Ok(rows
        .into_iter()
        .map(|(id, json, kind)| {
            if let Ok(mut row) = serde_json::from_str::<History>(&json) {
                if row.id == id
                    && !row.app_id.is_empty()
                    && matches!(
                        row.status.as_str(),
                        "available"
                            | "cancelled"
                            | "removed"
                            | "restored"
                            | "scan"
                            | "pending"
                            | "restoring"
                            | "deleting"
                            | "deleted"
                            | "restart_required"
                            | "install_needs_verification"
                            | "needs_review"
                            | "exported"
                            | "quarantine_pending"
                            | "quarantined"
                            | "completed"
                            | "failed"
                    )
                {
                    let bound = row.installation_id.as_ref().is_some_and(|s| !s.is_empty());
                    row.can_restore = bound
                        && row.backup.is_some()
                        && ((kind == "operation"
                            && row.status == "removed"
                            && row.digest.is_some())
                            || (cfg!(windows)
                                && kind == "backup"
                                && matches!(
                                    row.status.as_str(),
                                    "removed"
                                        | "exported"
                                        | "quarantined"
                                        | "quarantine_pending"
                                        | "restoring"
                                )));
                    // Pair deletion cannot be atomic; never offer to discard the only recovery copy.
                    row.can_delete = false;
                    if row.can_restore {
                        row.can_restore = if kind == "operation" {
                            super::recovery::preview(state, &row.id).is_ok()
                        } else {
                            check_backup(state, &row, false).is_ok()
                        };
                    }
                    row.can_rescan = bound
                        && cfg!(windows)
                        && row.backup.is_none()
                        && ((kind == "operation" && row.status == "removed")
                            || (kind == "scan" && row.status == "scan"));
                    row.digest = None;
                    return row;
                }
            }
            History {
                id,
                app_id: String::new(),
                name: String::new(),
                created: 0,
                target: String::new(),
                backup: None,
                status: "corrupt".into(),
                digest: None,
                installation_id: None,
                version: None,
                size_bytes: None,
                can_restore: false,
                can_rescan: false,
                can_delete: false,
            }
        })
        .collect())
}

pub async fn rescan(state: &dyn InstallerHost, id: String) -> crate::AppResult<Outcome> {
    #[cfg(windows)]
    return windows::rescan(state, id).await;
    #[cfg(not(windows))]
    {
        let _ = (state, id);
        Err("仅 Windows 支持残留扫描".into())
    }
}
pub(super) fn check_backup(
    state: &dyn InstallerHost,
    row: &History,
    delete: bool,
) -> crate::AppResult<String> {
    #[cfg(windows)]
    return windows::permit(state, row, delete);
    #[cfg(not(windows))]
    {
        let _ = (state, row, delete);
        Err("当前系统不支持此备份类型".into())
    }
}

pub(super) async fn execute_backup(
    state: &dyn InstallerHost,
    id: String,
    delete: bool,
    expected: String,
) -> crate::AppResult<()> {
    #[cfg(windows)]
    return windows::execute_backup(state, id, delete, expected).await;
    #[cfg(not(windows))]
    {
        let _ = (state, id, delete, expected);
        Err("当前系统不支持此备份类型".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::TestInstallerHost;

    #[test]
    fn unknown_scan_never_dispatches_a_folder() {
        let host = TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        assert!(open_directory(&host, "unknown", 0, |_| panic!(
            "invalid request reached shell"
        ))
        .is_err());
    }

    #[test]
    fn damaged_history_does_not_hide_other_backups() {
        let host = TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        let db = host.db().unwrap();
        db.save_uninstall_history("good", "backup", r#"{"id":"good","app_id":"demo/tool","name":"Tool","created":1,"target":"key","backup":"001.reg","status":"available","digest":"private"}"#).unwrap();
        db.save_uninstall_history("bad", "backup", "{").unwrap();
        db.save_uninstall_history("unknown","backup",r#"{"id":"unknown","app_id":"demo/tool","name":"Tool","created":1,"target":"key","backup":"001.reg","status":"invented"}"#).unwrap();
        drop(db);
        let rows = history(&host).unwrap();
        assert!(rows.iter().any(|r| r.id == "unknown"
            && r.status == "corrupt"
            && !r.can_restore
            && !r.can_delete));
        assert!(rows
            .iter()
            .any(|r| r.id == "good" && r.backup.is_some() && r.digest.is_none()));
        assert!(rows
            .iter()
            .any(|r| r.id == "bad" && r.status == "corrupt" && r.backup.is_none()));
    }
}
