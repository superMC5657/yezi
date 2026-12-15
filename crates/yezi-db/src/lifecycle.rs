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
    pub fn installation(&self, id: &str) -> Result<Installation> {
        self.conn.query_row(
            "SELECT installation_id,generation,preview_epoch,layout,ownership,file_proof,removal_grant
             FROM installation_instances WHERE app_id=?1", [id],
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

    pub fn installation_history_page(
        &self,
        offset: u32,
        count: u32,
    ) -> Result<Vec<(String, String, String)>> {
        self.query_vec("SELECT id,detail,kind FROM uninstall_history ORDER BY created DESC,id DESC LIMIT ?1 OFFSET ?2",
            params![count.clamp(1,100), offset], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)))
    }

    pub fn in_write_scope<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        if self.conn.is_autocommit() {
            self.with_immediate_transaction(f)
        } else {
            f()
        }
    }
}

impl Database {
    pub fn next_action_epoch(&self, resource: &str) -> Result<i64> {
        self.conn.query_row("INSERT INTO lifecycle_previews VALUES(?1,1) ON CONFLICT(resource) DO UPDATE SET epoch=epoch+1 RETURNING epoch",[resource],|r|r.get(0))
    }
    pub fn claim_action_epoch(&self, resource: &str, epoch: i64) -> Result<bool> {
        Ok(self.exec_write(
            "UPDATE lifecycle_previews SET epoch=epoch+1 WHERE resource=?1 AND epoch=?2",
            params![resource, epoch],
        )? == 1)
    }
}
