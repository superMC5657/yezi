//! Installation lifecycle. Snapshots belong to an operation, never to the current app name.
use crate::Database;
use rusqlite::{params, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub installation_id: String,
    pub generation: i64,
    pub preview_epoch: i64,
    pub layout: String,
    pub ownership: String,
    pub file_proof: Option<String>,
    pub removal_grant: Option<String>,
}

impl Database {
    pub fn deb_pending_intents(&self) -> Result<Vec<(String, String, String, String)>> {
        let mut stmt=self.conn.prepare_cached("SELECT id,app_id,snapshot,status FROM lifecycle_operations WHERE kind='deb_install' AND status IN ('deb_wait','deb_partial','deb_observed','deb_unattributed') ORDER BY rowid")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }
    pub fn deb_entry_ids(&self) -> Result<Vec<String>> {
        self.query_vec("SELECT DISTINCT app_id FROM lifecycle_operations o WHERE kind='deb_install' AND (status='deb_unattributed' OR ((o.status='deb_entry_selected' OR (o.status='deb_done' AND CASE WHEN json_valid(o.snapshot) THEN json_extract(o.snapshot,'$.observed[1]') END LIKE '%|choice:%|unbound')) AND EXISTS(SELECT 1 FROM installation_instances i WHERE o.app_id=i.app_id AND o.installation_id=i.installation_id AND i.generation=o.generation)))",[],|row|row.get(0))
    }
    /// A scanner selection may resolve a finished-but-unattributed install;
    /// it must never replace an operation whose producer still owns recovery.
    pub fn deb_entry_intent(&self, app: &str) -> Result<Option<(String, String)>> {
        self.query_row_opt_cached("SELECT snapshot,status FROM lifecycle_operations o WHERE kind='deb_install' AND app_id=?1 AND (status IN ('deb_wait','deb_observed','deb_partial','deb_unattributed') OR ((o.status='deb_entry_selected' OR (o.status='deb_done' AND CASE WHEN json_valid(o.snapshot) THEN json_extract(o.snapshot,'$.observed[1]') END LIKE '%|choice:%|unbound')) AND EXISTS(SELECT 1 FROM installation_instances i WHERE i.app_id=?1 AND i.installation_id=o.installation_id AND i.generation=o.generation))) ORDER BY rowid DESC LIMIT 1",[app],|r|Ok((r.get(0)?,r.get(1)?)))
    }
    pub fn deb_repair_intent(&self, app: &str) -> Result<Option<(String, String)>> {
        self.query_row_opt_cached("SELECT snapshot,status FROM lifecycle_operations WHERE kind='deb_install' AND app_id=?1 AND status IN ('deb_partial','deb_unattributed') ORDER BY rowid LIMIT 1",[app],|r|Ok((r.get(0)?,r.get(1)?)))
    }
    /// A release build belongs to the exact active instance, not the catalog id.
    pub fn deployed_deb_release(
        &self,
        app: &yezi_model::models::InstalledApp,
    ) -> Result<Option<String>> {
        if app.install_method != "deb" || app.asset_sha256.is_empty() || app.asset_name.is_empty() {
            return Ok(None);
        }
        let raw:Option<String>=self.query_scalar_opt("SELECT o.snapshot FROM lifecycle_operations o JOIN installation_instances i USING(app_id,installation_id,generation) JOIN receipt_bindings b USING(app_id,installation_id,generation) WHERE o.app_id=?1 AND o.status='deb_done' AND o.kind='deb_install' ORDER BY o.rowid DESC LIMIT 1",[&app.app_id])?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let Ok(obj) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Ok(None);
        };
        let saw_bytes = obj["archive_observed"].as_bool().unwrap_or_else(|| {
            obj["observed"]
                .get(1)
                .and_then(|r| r.as_str())
                .is_some_and(|r| !r.ends_with("|unbound"))
        });
        Ok((saw_bytes
            && obj["asset"].as_str() == Some(&app.asset_name)
            && obj["digest"].as_str() == Some(&app.asset_sha256))
        .then(|| obj["release"].as_str().map(str::to_owned))
        .flatten())
    }
    pub fn installation(&self, id: &str) -> Result<Installation> {
        self.conn.prepare_cached(
            "SELECT installation_id,generation,preview_epoch,layout,ownership,file_proof,removal_grant
             FROM installation_instances WHERE app_id=?1")?.query_row([id],
            |r| Ok(Installation {
                installation_id: r.get(0)?, generation: r.get(1)?, preview_epoch: r.get(2)?,
                layout: r.get(3)?, ownership: r.get(4)?, file_proof: r.get(5)?, removal_grant: r.get(6)?,
            }))
    }

    /// Tombstones also distinguish absent → imported → unmanaged from still absent.
    pub fn installation_revision(&self, id: &str) -> Result<i64> {
        Ok(self
            .query_scalar_opt(
                "SELECT revision FROM installation_revisions WHERE app_id=?1",
                [id],
            )?
            .unwrap_or_default())
    }

    pub fn advance_preview(&self, instance: &Installation) -> Result<()> {
        let changed = self.exec_write(
            "UPDATE installation_instances SET preview_epoch=preview_epoch+1
             WHERE installation_id=?1 AND generation=?2 AND preview_epoch=?3",
            params![
                instance.installation_id,
                instance.generation,
                instance.preview_epoch
            ],
        )?;
        if changed != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    pub fn persistent(&self) -> bool {
        self.conn
            .path()
            .is_some_and(|p| !p.is_empty() && p != ":memory:")
    }

    /// FULL synchronous on the committing connection only, outside the transaction.
    pub fn durable<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        if !self.persistent() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let old: i64 = self
            .conn
            .pragma_query_value(None, "synchronous", |r| r.get(0))?;
        self.conn.pragma_update(None, "synchronous", 2)?;
        let result = self.with_immediate_transaction(f);
        if self.conn.pragma_update(None, "synchronous", old).is_err() {
            log::warn!("could not restore database synchronous mode");
        }
        result
    }

    /// A corrupt or unrelated history entry must not suppress other pending observations.
    pub fn pending_external_installations(&self) -> Result<Vec<(String, String)>> {
        self.query_vec(
            "SELECT id,detail FROM uninstall_history
             WHERE kind='external_install_check'
               AND id NOT GLOB 'archived-external-*'
               AND CASE WHEN json_valid(detail) THEN json_extract(detail,'$.status') END
                   IN ('install_needs_verification','restart_required')
               AND COALESCE(json_extract(detail,'$.revision'),0) = COALESCE((
                   SELECT revision FROM installation_revisions
                   WHERE app_id=json_extract(detail,'$.app_id')
               ),0)
             ORDER BY created,id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub fn installation_history_page(&self, offset: u32, count: u32) -> Result<Vec<HistoryRow>> {
        self.query_vec(
            "SELECT h.id,h.detail,h.kind,o.kind FROM uninstall_history h
             LEFT JOIN lifecycle_operations o ON o.id=h.id AND h.kind='operation'
             ORDER BY h.created DESC,h.rowid DESC LIMIT ?1 OFFSET ?2",
            params![count.clamp(1, 100), offset],
            |row| {
                Ok(HistoryRow {
                    id: row.get(0)?,
                    detail: row.get(1)?,
                    kind: row.get(2)?,
                    operation: row.get(3)?,
                })
            },
        )
    }

    pub fn in_write_scope<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.scoped_write_with_error(f)
    }
}

impl Database {
    pub fn next_action_epoch(&self, resource: &str) -> Result<i64> {
        self.conn.prepare_cached("INSERT INTO lifecycle_previews VALUES(?1,1) ON CONFLICT(resource) DO UPDATE SET epoch=epoch+1 RETURNING epoch")?.query_row([resource],|r|r.get(0))
    }
    pub fn claim_action_epoch(&self, resource: &str, epoch: i64) -> Result<bool> {
        Ok(self.exec_write(
            "UPDATE lifecycle_previews SET epoch=epoch+1 WHERE resource=?1 AND epoch=?2",
            params![resource, epoch],
        )? == 1)
    }
}

/// A stored history entry. `operation` names the lifecycle operation behind an
/// `operation` row, which tells an interrupted install from a removal.
pub struct HistoryRow {
    pub id: String,
    pub detail: String,
    pub kind: String,
    pub operation: Option<String>,
}

pub struct Interrupted {
    pub id: String,
    pub app_id: String,
    pub installation_id: String,
    pub generation: i64,
    pub kind: String,
    pub status: String,
    pub snapshot: String,
    pub created: i64,
    pub detail: Option<String>,
}

impl Database {
    pub fn interrupted_operations(&self) -> Result<Vec<Interrupted>> {
        self.query_vec("SELECT o.id,o.app_id,o.installation_id,o.generation,o.kind,o.status,o.snapshot,o.created,h.detail
            FROM lifecycle_operations o LEFT JOIN uninstall_history h ON o.id=h.id AND h.kind='operation'
            WHERE o.status IN ('pending','restoring','committed') OR (o.status='needs_review' AND o.kind IN ('single_install','single_upgrade','shortcut') AND h.id IS NULL)
            ORDER BY o.created,o.id",[],|r|Ok(Interrupted{
                id:r.get(0)?,app_id:r.get(1)?,installation_id:r.get(2)?,generation:r.get(3)?,
                kind:r.get(4)?,status:r.get(5)?,snapshot:r.get(6)?,created:r.get(7)?,detail:r.get(8)?
            }))
    }
}

impl Database {
    pub fn install_publication_state(
        &self,
        id: &str,
        app: &str,
    ) -> Result<Option<(String, String)>> {
        self.query_row_opt_cached(
            "SELECT status,snapshot FROM lifecycle_operations WHERE id=?1 AND app_id=?2 AND kind='install_publication'",
            params![id, app], |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub fn pending_install_publications(&self, app: &str) -> Result<Vec<String>> {
        self.query_vec(
            "SELECT id FROM lifecycle_operations WHERE kind='install_publication' AND status='publishing' AND app_id=?1 ORDER BY rowid",
            [app], |r| r.get(0),
        )
    }

    pub fn apps_with_pending_publications(&self) -> Result<Vec<String>> {
        self.query_vec(
            "SELECT DISTINCT app_id FROM lifecycle_operations WHERE kind='install_publication' AND status='publishing'",
            [], |r| r.get(0),
        )
    }
}

pub const UNINSTALL_HISTORY_MAX_ROWS: usize = 500;
pub const TERMINAL_LIFECYCLE_MAX_ROWS: usize = 500;

// Explicit terminal producer states only. In particular, 'committed'
// still drives interrupted single-file publication, and shortcut recovery
// can carry its only evidence inside the snapshot before history exists.
const TERMINAL_HISTORY_POLICY: &str = r#"
    WITH terminal_ops AS MATERIALIZED (
        SELECT o.id,o.created,o.installation_id,o.app_id,o.generation
        FROM lifecycle_operations o
        WHERE CASE WHEN json_valid(o.snapshot) THEN
              (o.kind='uninstall' AND (o.status IN ('cancelled','restored') OR
                  (o.status='removed' AND json_type(o.snapshot,'$[2]')='null')))
           OR (o.kind IN ('single_install','single_upgrade') AND o.status IN ('done','rolled_back'))
           OR (o.kind='install_publication' AND (
                   o.status='publication_rolled_back' OR
                   (o.status='published' AND COALESCE(json_type(o.snapshot,'$.backup'),'null')='null')))
           OR (o.kind='deb_install' AND o.status IN ('deb_done','deb_superseded'))
           OR (o.kind='rpm_deploy' AND o.status='rpm_done')
           OR (o.kind='appx_deploy' AND o.status='appx_done')
           OR (o.kind IN ('rpm_observation','appx_observation') AND o.status='observed')
        ELSE 0 END
    ), scanned_operations AS MATERIALIZED (
        SELECT CASE WHEN json_valid(payload) THEN json_extract(payload,'$.operation') END AS id
        FROM (
            SELECT CASE WHEN json_valid(detail) THEN json_extract(detail,'$.digest') END AS payload
            FROM uninstall_history WHERE kind='scan'
        )
    ), protected_ops AS MATERIALIZED (
        SELECT t.id FROM terminal_ops t
        WHERE EXISTS(SELECT 1 FROM installation_instances i
                         WHERE i.app_id=t.app_id AND i.installation_id=t.installation_id AND i.generation=t.generation)
           OR EXISTS(SELECT 1 FROM receipt_bindings r
                         WHERE r.app_id=t.app_id AND r.installation_id=t.installation_id AND r.generation=t.generation)
           OR EXISTS(SELECT 1 FROM backup_bindings b
                         WHERE b.installation_id=t.installation_id OR b.backup_id=t.id OR b.scan_id=t.id)
           OR t.id IN (SELECT id FROM scanned_operations WHERE id IS NOT NULL)
    )
"#;

impl Database {
    /// Trim only history outside the newest window with no remaining recovery
    /// consumer. Keep related rows together in one SQLite write transaction.
    pub fn prune_terminal_history_tables(
        &self,
        max_uninstall_rows: usize,
        max_lifecycle_ops: usize,
    ) -> Result<(usize, usize)> {
        let history_cap = i64::try_from(max_uninstall_rows).unwrap_or(i64::MAX);
        let operation_cap = i64::try_from(max_lifecycle_ops).unwrap_or(i64::MAX);
        self.with_immediate_transaction(|| {
            let history = self.exec_write(
                &format!(r#"{TERMINAL_HISTORY_POLICY}
                    DELETE FROM uninstall_history WHERE id IN (
                        SELECT id FROM uninstall_history ORDER BY created DESC,rowid DESC
                        LIMIT -1 OFFSET ?1
                    )
                    AND CASE WHEN json_valid(detail) THEN
                        COALESCE(json_type(detail,'$.backup'),'null')='null'
                        AND (
                            (kind='operation' AND (
                                json_extract(detail,'$.status') IN ('cancelled','restored','completed','failed','deleted')
                                OR (json_extract(detail,'$.status')='removed'
                                    AND COALESCE(json_type(detail,'$.digest'),'null')='null')))
                            OR (kind='external_install_check' AND json_extract(detail,'$.status')
                                 IN ('cancelled','failed','completed'))
                            OR (kind='install' AND json_extract(detail,'$.status')='completed')
                            OR (kind='scan' AND json_extract(detail,'$.status')='scan'
                                AND NOT EXISTS(
                                    SELECT 1 FROM uninstall_history h WHERE h.kind='operation'
                                    AND CASE WHEN json_valid(h.detail) THEN json_extract(h.detail,'$.digest') END
                                        =uninstall_history.id))
                            OR (kind='backup' AND json_extract(detail,'$.status')='deleted')
                        )
                    ELSE 0 END
                    AND NOT EXISTS (SELECT 1 FROM backup_bindings b
                        WHERE b.backup_id=uninstall_history.id OR b.scan_id=uninstall_history.id)
                    AND NOT EXISTS (SELECT 1 FROM lifecycle_operations o
                        WHERE o.id=uninstall_history.id AND (
                            NOT EXISTS(SELECT 1 FROM terminal_ops t WHERE t.id=o.id)
                            OR EXISTS(SELECT 1 FROM protected_ops p WHERE p.id=o.id)
                        ))"#),
                [history_cap],
            )?;
            let operations = self.exec_write(
                &format!(r#"{TERMINAL_HISTORY_POLICY}
                    DELETE FROM lifecycle_operations WHERE id IN (
                        SELECT id FROM terminal_ops ORDER BY created DESC,id DESC LIMIT -1 OFFSET ?1
                    )
                    AND NOT EXISTS (SELECT 1 FROM protected_ops p WHERE p.id=lifecycle_operations.id)
                    AND NOT EXISTS (SELECT 1 FROM uninstall_history h WHERE h.id=lifecycle_operations.id)"#),
                [operation_cap],
            )?;
            Ok((history, operations))
        })
    }
}
