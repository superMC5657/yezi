//! Persistent scans and backup intents. Each status change uses the exact
//! reviewed row in a FULL synchronous transaction, never a name lookup.
use super::super::History;
use super::advance;
use crate::AppResult;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovery_only: Evidence,
}

impl Scan {
    pub(in crate::installer::leftovers) fn recovery_matches(
        &self,
        label: &str,
        proof: &str,
    ) -> bool {
        self.evidence
            .iter()
            .chain(&self.recovery_only)
            .any(|(candidate, expected)| candidate.eq_ignore_ascii_case(label) && expected == proof)
    }

    pub(in crate::installer::leftovers) fn clear_stale(&mut self, stamp: &str) {
        if self.stamp != stamp {
            self.evidence.clear();
            self.recovery_only.clear();
        }
    }
}

pub(in crate::installer::leftovers) fn backup_stamp(
    db: &Database,
    r: &History,
    row: &History,
    app_stamp: &str,
) -> AppResult<String> {
    let backup = db.uninstall_detail(&r.id, "backup")?.ok_or(STALE)?;
    let scan = db.uninstall_detail(&row.id, "scan")?.ok_or(STALE)?;
    let generation = db.installation_revision(&r.app_id)?;
    let manifest = scan_info(row)?;
    if backup != serde_json::to_string(r)?
        || scan != serde_json::to_string(row)?
        || manifest.revision != generation
        || manifest.stamp != app_stamp
    {
        return Err(STALE.into());
    }
    let fingerprint = Sha256::digest(serde_json::to_vec(&(
        &backup,
        &scan,
        &manifest.epoch,
        generation,
        app_stamp,
    ))?);
    Ok(hex::encode(fingerprint))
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
        let mut eligible = std::mem::take(&mut scan.evidence);
        for proof in eligible.drain(..) {
            if proof.0.eq_ignore_ascii_case(&r.target) {
                if !scan.recovery_only.contains(&proof) {
                    scan.recovery_only.push(proof);
                }
            } else {
                scan.evidence.push(proof);
            }
        }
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
            previous_version: None,
            action: None,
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
            recovery_only: vec![],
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
        assert!(current.recovery_matches(&r.target, "tree"));
        assert!(!current.recovery_matches(&r.target, "wrong"));

        assert_eq!(
            load(&reopened, &r.id, "backup").unwrap().status,
            "restoring"
        );
        assert!(reopened
            .durable(|| advance(&reopened, &row.id, &before, "claimed"))
            .is_err());
    }
    #[test]
    fn retry_keeps_recovery_tombstones_and_rejects_prior_permits() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("journal.db");
        let db = Database::open(&path).unwrap();
        let other = Database::open(&path).unwrap();
        let mut r = backup();
        let mut scan = Scan {
            operation: "op".into(),
            epoch: "start".into(),
            revision: 0,
            stamp: "resource".into(),
            evidence: vec![(r.target.clone(), "tree".into())],
            recovery_only: vec![],
        };
        let mut row = History {
            id: "scan".into(),
            status: "scan".into(),
            digest: Some(serde_json::to_string(&scan).unwrap()),
            ..r.clone()
        };
        let old = serde_json::to_string(&row).unwrap();
        db.save_uninstall_history(&row.id, "scan", &old).unwrap();
        register(&db, &row.id, &r).unwrap();
        let first = backup_stamp(&db, &r, &row, "resource").unwrap();
        scan.epoch = "another-runtime-rescanned".into();
        row.digest = Some(serde_json::to_string(&scan).unwrap());
        other
            .durable(|| advance(&other, &row.id, &old, &serde_json::to_string(&row).unwrap()))
            .unwrap();
        let after_rescan = backup_stamp(&db, &r, &row, "resource").unwrap();
        assert_ne!(first, after_rescan);
        transition(
            &db,
            &r,
            "restoring",
            Some((&row, "restoring-resource".into())),
        )
        .unwrap();
        r.status = "restoring".into();
        let restoring = load(&db, &row.id, "scan").unwrap();
        assert!(backup_stamp(&db, &r, &restoring, "resource").is_err());
        let retry = backup_stamp(&db, &r, &restoring, "restoring-resource").unwrap();
        transition(
            &other,
            &r,
            "restoring",
            Some((&restoring, "retry-resource".into())),
        )
        .unwrap();
        let current = load(&db, &row.id, "scan").unwrap();
        assert_ne!(
            retry,
            backup_stamp(&db, &r, &current, "retry-resource").unwrap()
        );
        let mut scan = scan_info(&current).unwrap();
        assert!(scan.evidence.is_empty());
        assert_eq!(scan.recovery_only.len(), 1);
        assert!(scan.recovery_matches(&r.target, "tree"));
        scan.clear_stale("different-install");
        assert!(!scan.recovery_matches(&r.target, "tree"));
        db.exec_write(
            "INSERT INTO installation_revisions VALUES(?1,1)",
            [r.app_id.as_str()],
        )
        .unwrap();
        assert!(backup_stamp(&db, &r, &current, "retry-resource").is_err());
    }

    #[test]
    fn old_scan_json_defaults_to_no_recovery_authority() {
        let legacy: Scan = serde_json::from_str(
            r#"{"operation":"old","epoch":"e","revision":0,"stamp":"s","evidence":[]}"#,
        )
        .unwrap();
        assert!(legacy.recovery_only.is_empty());
        assert!(!legacy.recovery_matches("anywhere", "anyproof"));
    }
}
