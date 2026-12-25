use super::InstallerHost;
use serde::Serialize;
use yezi_db::lifecycle::HistoryRow;
#[cfg(any(windows, test))]
mod policy;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::{attest, capture, reconcile, scan};
#[cfg(windows)]
pub(super) use windows::{
    file_proof, is_name_surrogate_path, pin_path, pin_private_command_dir, pin_program, private,
    quarantine_file, verify_downloaded,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uninstaller: Option<String>,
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

/// What a history row reports, shown beside its status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryAction {
    Install,
    Update,
    Uninstall,
    Cleanup,
}

impl HistoryAction {
    /// Rows that do not carry their own action follow from the operation that
    /// wrote them.
    fn derive(kind: &str, operation: Option<&str>, row: &History) -> Option<Self> {
        match (kind, operation) {
            ("operation", Some("single_upgrade")) => Some(Self::Update),
            ("operation", Some("single_install" | "deb_install" | "shortcut")) => {
                Some(Self::Install)
            }
            ("operation", _) => Some(Self::Uninstall),
            // Only a run against an existing installation records its instance.
            ("external_install_check", _) => Some(if row.installation_id.is_some() {
                Self::Update
            } else {
                Self::Install
            }),
            ("scan" | "backup", _) => Some(Self::Cleanup),
            _ => None,
        }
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
    /// The replaced version, set only for an update that changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<HistoryAction>,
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
        .map(|stored| {
            let HistoryRow {
                id,
                detail: json,
                kind,
                operation,
            } = stored;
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
                    row.action = row
                        .action
                        .or_else(|| HistoryAction::derive(&kind, operation.as_deref(), &row));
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
                previous_version: None,
                action: None,
                size_bytes: None,
                can_restore: false,
                can_rescan: false,
                can_delete: false,
            }
        })
        .collect())
}

/// Kept recovery copies deleted by [`clear_kept_backups`].
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct KeptBackupCleanup {
    pub removed: u32,
    pub failed: u32,
}

fn kept_backup_stores(state: &dyn InstallerHost) -> crate::AppResult<[std::path::PathBuf; 2]> {
    let data = state.installer_data_dir().ok_or("缺少数据目录")?;
    Ok([
        data.join("quarantine"),
        data.join("backups").join("quarantine"),
    ])
}

enum KeptBackupKind<'a> {
    /// A historical recovery copy inside `<data_dir>/quarantine` or
    /// `<data_dir>/backups/quarantine`, paired with its verified relative path.
    Stored(&'a std::path::Path, std::path::PathBuf),
    /// A committed previous upgrade copy inside a `.yezi-…` slot.
    Parked,
}

fn safe_relative_under(
    base: &std::path::Path,
    target: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let rel = target.strip_prefix(base).ok()?;
    if rel.as_os_str().is_empty()
        || rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(rel.to_path_buf())
}

fn classify_kept_backup<'a>(
    stores: &'a [std::path::PathBuf; 2],
    kind: &str,
    row: &History,
    backup: &std::path::Path,
) -> Option<KeptBackupKind<'a>> {
    if kind == "previous" {
        return (row.status == "available" && super::protected::previous_slot(backup).is_some())
            .then_some(KeptBackupKind::Parked);
    }
    stores.iter().find_map(|store| {
        safe_relative_under(store, backup).map(|rel| KeptBackupKind::Stored(store, rel))
    })
}

/// Validates `store` itself and every intermediate directory along `rel` inside
/// `store` (without rejecting junction ancestors above `data_dir`), then
/// deletes `backup`. Missing directories count as already removed.
fn remove_stored_backup(
    store: &std::path::Path,
    rel: &std::path::Path,
    backup: &std::path::Path,
) -> std::io::Result<()> {
    match super::protected::check_real_dir_not_link(store)? {
        None => return Ok(()),
        Some(false) => return Err(std::io::Error::other("拒绝删除非普通目录或符号链接")),
        Some(true) => {}
    }
    let mut cur = std::path::PathBuf::new();
    if let Some(parent) = rel.parent() {
        for component in parent.components() {
            let std::path::Component::Normal(part) = component else {
                return Err(std::io::Error::other("备份路径不规范"));
            };
            cur.push(part);
            match super::protected::check_real_dir_not_link(&store.join(&cur))? {
                None => return Ok(()),
                Some(false) => return Err(std::io::Error::other("拒绝通过符号链接或联接删除备份")),
                Some(true) => {}
            }
        }
    }
    match super::protected::remove_tree(backup) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Reports whether any retained `quarantine/` stores or committed `.yezi-…`
/// upgrade backups remain on disk or in uninstall history (across all pages).
pub fn has_kept_backups(state: &dyn InstallerHost) -> crate::AppResult<bool> {
    let stores = kept_backup_stores(state)?;
    for store in &stores {
        if super::protected::check_real_dir_not_link(store)
            .ok()
            .flatten()
            == Some(true)
            && std::fs::read_dir(store).is_ok_and(|mut e| e.next().is_some())
        {
            return Ok(true);
        }
    }
    let db = state.db()?;
    let mut offset = 0;
    loop {
        let page = db.installation_history_page(offset, 100)?;
        let last = page.len() < 100;
        offset += page.len() as u32;
        for HistoryRow { detail, kind, .. } in page {
            let Ok(row) = serde_json::from_str::<History>(&detail) else {
                continue;
            };
            let Some(backup) = row.backup.as_deref().map(std::path::PathBuf::from) else {
                continue;
            };
            if classify_kept_backup(&stores, &kind, &row, &backup).is_some() {
                return Ok(true);
            }
        }
        if last {
            break;
        }
    }
    Ok(false)
}

/// Deletes retained recovery copies from private `quarantine` stores under the
/// data directory and committed parked previous versions in `.yezi-…` slots.
/// Uncommitted in-flight upgrades (`status != "available"`) are never touched.
/// Their history rows are kept, marked deleted. Registry exports stay.
pub fn clear_kept_backups(state: &dyn InstallerHost) -> crate::AppResult<KeptBackupCleanup> {
    let stores = kept_backup_stores(state)?;
    let mut report = KeptBackupCleanup::default();
    let mut rows = Vec::new();
    {
        let db = state.db()?;
        let mut offset = 0;
        loop {
            let page = db.installation_history_page(offset, 100)?;
            offset += page.len() as u32;
            let last = page.len() < 100;
            rows.extend(page);
            if last {
                break;
            }
        }
    }
    for HistoryRow {
        id, detail, kind, ..
    } in rows
    {
        let Ok(mut row) = serde_json::from_str::<History>(&detail) else {
            continue;
        };
        let Some(backup) = row.backup.as_deref().map(std::path::PathBuf::from) else {
            continue;
        };
        let Some(classification) = classify_kept_backup(&stores, &kind, &row, &backup) else {
            continue;
        };
        let _app_lock = match &classification {
            KeptBackupKind::Parked => {
                let Ok(guard) = state.install_locks().try_acquire(&row.app_id) else {
                    report.failed += 1;
                    continue;
                };
                // Re-read under the app lock so a concurrent transition cannot be raced.
                let latest = state
                    .db()?
                    .uninstall_detail(&id, &kind)?
                    .and_then(|s| serde_json::from_str::<History>(&s).ok());
                let Some(fresh) = latest.filter(|fresh| {
                    fresh.status == "available" && fresh.backup.as_deref() == row.backup.as_deref()
                }) else {
                    continue;
                };
                row = fresh;
                Some(guard)
            }
            KeptBackupKind::Stored(_, _) => None,
        };
        let result = match classification {
            KeptBackupKind::Parked => super::protected::discard_previous(&backup),
            KeptBackupKind::Stored(store, rel) => remove_stored_backup(store, &rel, &backup),
        };
        if result.is_err() {
            report.failed += 1;
            continue;
        }
        row.backup = None;
        row.status = "deleted".into();
        let detail = serde_json::to_string(&row)?;
        let db = state.db()?;
        db.durable(|| {
            db.save_uninstall_history(&id, &kind, &detail)?;
            db.exec_write(
                "UPDATE backup_bindings SET status='deleted' WHERE backup_id=?1",
                [&id],
            )?;
            Ok(())
        })?;
        report.removed += 1;
    }
    // Orphans that no history row names; never follow a symlink/junction store.
    for store in stores {
        match super::protected::check_real_dir_not_link(&store) {
            Ok(None) => continue,
            Ok(Some(false)) | Err(_) => {
                report.failed += 1;
                continue;
            }
            Ok(Some(true)) => {}
        }
        match super::protected::remove_dir_tree(&store) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => report.failed += 1,
            _ => {}
        }
    }
    Ok(report)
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
    fn rows_without_an_action_take_it_from_the_operation_that_wrote_them() {
        let host = TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        let cases = [
            (
                "removal",
                "operation",
                Some("uninstall"),
                None,
                Some(HistoryAction::Uninstall),
            ),
            (
                "no-journal",
                "operation",
                None,
                None,
                Some(HistoryAction::Uninstall),
            ),
            (
                "cut-install",
                "operation",
                Some("single_install"),
                None,
                Some(HistoryAction::Install),
            ),
            (
                "cut-update",
                "operation",
                Some("single_upgrade"),
                None,
                Some(HistoryAction::Update),
            ),
            (
                "package",
                "operation",
                Some("deb_install"),
                None,
                Some(HistoryAction::Install),
            ),
            (
                "setup-new",
                "external_install_check",
                None,
                None,
                Some(HistoryAction::Install),
            ),
            (
                "setup-old",
                "external_install_check",
                None,
                Some("inst"),
                Some(HistoryAction::Update),
            ),
            (
                "registry",
                "backup",
                None,
                None,
                Some(HistoryAction::Cleanup),
            ),
            ("parked", "previous", None, None, None),
        ];
        {
            let db = host.db().unwrap();
            for (id, kind, operation, instance, _) in cases {
                if let Some(operation) = operation {
                    db.exec_write(
                        "INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status)
                         VALUES(?1,'demo/tool','inst',1,?2,'{}','needs_review')",
                        [id, operation],
                    )
                    .unwrap();
                }
                let detail = serde_json::json!({
                    "id": id, "app_id": "demo/tool", "name": "Tool", "created": 1,
                    "target": "key", "backup": null, "status": "needs_review",
                    "installation_id": instance,
                });
                db.save_uninstall_history(id, kind, &detail.to_string())
                    .unwrap();
            }
        }
        let rows = history(&host).unwrap();
        for (id, _, _, _, action) in cases {
            let row = rows.iter().find(|r| r.id == id).unwrap();
            assert_eq!(row.action, action, "{id}");
        }
        // Rows written within the same second still list the latest first.
        assert_eq!(rows[0].id, "parked");
        assert_eq!(rows.last().unwrap().id, "removal");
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
