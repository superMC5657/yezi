//! Persistent scans and backup intents. Each status change uses the exact
//! reviewed row in a FULL synchronous transaction, never a name lookup.
use super::super::History;
use super::advance;
use crate::AppResult;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::io;
use yezi_db::Database;
pub(in crate::installer::leftovers) const STALE: &str = "安装或扫描记录已变化，请重新扫描";
pub(in crate::installer::leftovers) type Evidence = Vec<(String, String)>;

#[derive(Clone, Serialize, Deserialize)]
pub(in crate::installer::leftovers) struct Scan {
    pub operation: String,
    pub epoch: String,
    pub revision: i64,
    pub stamp: String,
    pub evidence: Evidence,
}

pub(in crate::installer::leftovers) fn random_id() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(hex::encode(bytes))
}

pub(in crate::installer::leftovers) fn load(
    db: &Database,
    id: &str,
    kind: &str,
) -> AppResult<History> {
    let json = db.uninstall_detail(id, kind)?.ok_or("记录不存在")?;
    let r: History = serde_json::from_str(&json)?;
    if r.id != id || r.installation_id.as_deref().is_none_or(str::is_empty) || r.version.is_none() {
        return Err("旧版记录缺少安装身份或记录已损坏".into());
    }
    Ok(r)
}
pub(in crate::installer::leftovers) fn scan_info(r: &History) -> AppResult<Scan> {
    Ok(serde_json::from_str(r.digest.as_deref().ok_or(STALE)?)?)
}

pub(in crate::installer::leftovers) fn register(
    db: &Database,
    scan_id: &str,
    r: &History,
) -> AppResult<()> {
    let raw = serde_json::to_string(r)?;
    db.durable(||{
        db.exec_write("INSERT INTO backup_bindings(backup_id,scan_id,installation_id,size_bytes,status) VALUES(?1,?2,?3,?4,?5)",params![r.id,scan_id,r.installation_id,r.size_bytes,r.status])?;
        db.exec_write("INSERT INTO uninstall_history VALUES(?1,'backup',?2,unixepoch())",params![r.id,raw])?;
        Ok(())
    })?;
    Ok(())
}

pub(in crate::installer::leftovers) fn transition(
    db: &Database,
    r: &History,
    status: &str,
    revoke: Option<(&History, String)>,
) -> AppResult<()> {
    let old = serde_json::to_string(r)?;
    let mut next = r.clone();
    next.status = status.into();
    let new = serde_json::to_string(&next)?;
    let mut update = None;
    if let Some((row, stamp)) = revoke {
        let mut scan = scan_info(row)?;
        scan.evidence
            .retain(|(label, _)| !label.eq_ignore_ascii_case(&r.target));
        scan.epoch = random_id()?;
        scan.stamp = stamp;
        let mut copy = row.clone();
        copy.digest = Some(serde_json::to_string(&scan)?);
        update = Some((
            row.id.clone(),
            serde_json::to_string(row)?,
            serde_json::to_string(&copy)?,
        ));
    }
    db.durable(||{
        if let Some((id,before,after))=update {advance(db,&id,&before,&after)?;}
        if db.exec_write("UPDATE backup_bindings SET status=?3 WHERE backup_id=?1 AND status=?2 AND installation_id=?4",params![r.id,r.status,status,r.installation_id])?!=1 ||
            db.exec_write("UPDATE uninstall_history SET detail=?3 WHERE id=?1 AND kind='backup' AND detail=?2",params![r.id,old,new])?!=1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn backup() -> History {
        History {
            id: "backup-one".into(),
            app_id: "org/product".into(),
            name: "Product".into(),
            target: r"HKCU\Software\Product".into(),
            created: 42,
            backup: Some("001.reg".into()),
            digest: Some("trusted".into()),
            status: "removed".into(),
            installation_id: Some("instance".into()),
            version: Some("1".into()),
            size_bytes: Some(42),
            can_restore: false,
            can_rescan: false,
            can_delete: false,
        }
    }
    #[test]
    fn volatile_backup_and_mutable_id_are_not_accepted() {
        let r = backup();
        assert!(register(&Database::open_in_memory().unwrap(), "scan-one", &r).is_err());
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(root.path().join("test.db")).unwrap();
        register(&db, "scan-one", &r).unwrap();
        let mut swapped = r.clone();
        swapped.installation_id = Some("other".into());
        assert!(register(&db, "scan-two", &swapped).is_err());
        assert!(transition(&db, &swapped, "restoring", None).is_err());
        assert_eq!(
            load(&db, &r.id, "backup").unwrap().installation_id,
            r.installation_id
        );
    }

    #[test]
    fn durable_revocation_precedes_restore_and_survives_final_write_failure() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("test.db");
        let db = Database::open(&path).unwrap();
        let mut r = backup();
        let scan = Scan {
            operation: "op".into(),
            epoch: "old".into(),
            revision: 1,
            stamp: "before".into(),
            evidence: vec![
                (r.target.clone(), "tree".into()),
                ("second".into(), "other".into()),
            ],
        };
        let row = History {
            id: "scan-one".into(),
            digest: Some(serde_json::to_string(&scan).unwrap()),
            status: "scan".into(),
            ..r.clone()
        };
        let before = serde_json::to_string(&row).unwrap();
        db.save_uninstall_history(&row.id, "scan", &before).unwrap();
        register(&db, &row.id, &r).unwrap();
        db.exec_write("CREATE TRIGGER fail BEFORE UPDATE ON uninstall_history WHEN new.kind='backup' BEGIN SELECT RAISE(ABORT,'full'); END",[]).unwrap();
        assert!(transition(&db, &r, "restoring", Some((&row, "after".into()))).is_err());
        assert_eq!(
            db.uninstall_detail(&row.id, "scan").unwrap().unwrap(),
            before
        );
        db.exec_write("DROP TRIGGER fail", []).unwrap();
        transition(&db, &r, "restoring", Some((&row, "after".into()))).unwrap();
        r.status = "restoring".into();
        db.exec_write("CREATE TRIGGER fail BEFORE UPDATE ON uninstall_history WHEN new.kind='backup' BEGIN SELECT RAISE(ABORT,'full'); END",[]).unwrap();
        assert!(transition(&db, &r, "restored", None).is_err());
        drop(db);
        let reopened = Database::open(&path).unwrap();
        let current = scan_info(&load(&reopened, &row.id, "scan").unwrap()).unwrap();
        assert_ne!(current.epoch, scan.epoch);
        assert_eq!(current.stamp, "after");
        assert_eq!(current.evidence, vec![("second".into(), "other".into())]);
        assert_eq!(
            load(&reopened, &r.id, "backup").unwrap().status,
            "restoring"
        );
        assert!(reopened
            .durable(|| advance(&reopened, &row.id, &before, "claimed"))
            .is_err());
    }
}
