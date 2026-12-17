//! Read-only rechecks survive app/process restarts. A platform exit that requests
//! a reboot must never be interpreted as permission to launch the runner again.
use super::{
    external_identity::{ExpectedProduct, ProductIdentity},
    leftovers::History,
    InstallerHost,
};
use crate::{AppError, AppResult};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use yezi_db::Database;

const KIND: &str = "external_install_check";

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Program {
    #[serde(default)]
    pub native_stamp: Option<String>,
    pub entry: PathBuf,
    pub sha256: String,
    pub identity: ProductIdentity,
    pub version: Option<String>,
}

impl Program {
    /// Native packaging proves release/epoch-only changes independently of a
    /// GitHub tag or executable byte change. A previously bound instance must
    /// keep the same path, native product/arch, and component identity.
    pub(super) fn confirms_native(
        &self,
        expected: &ExpectedProduct,
        original: Option<&Self>,
    ) -> bool {
        expected.native_stamp.is_some()
            && expected.native_stamp == self.native_stamp
            && expected.matches(&self.identity)
            && original.is_none_or(|old| {
                old.entry == self.entry
                    && old.identity == self.identity
                    && (old.native_stamp != self.native_stamp || old.sha256 != self.sha256)
            })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct FreshBaseline {
    pub expected: ExpectedProduct,
    pub entries: Vec<PathBuf>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Receipt {
    #[serde(flatten)]
    pub row: History,
    // Older receipts intentionally deserialize without evidence. They remain
    // pending and never inherit a replacement's identity or get relaunched.
    #[serde(default)]
    pub bound_before: Option<Program>,
    #[serde(default)]
    pub fresh_before: Option<FreshBaseline>,
    asset_sha256: String,
    revision: i64,
    pub restart_code: Option<i32>,
}

pub(super) fn key(app_id: &str, revision: i64) -> String {
    format!(
        "external-{:x}",
        Sha256::digest(format!("{revision}:{app_id}").as_bytes())
    )
}

impl Receipt {
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        host: &dyn InstallerHost,
        app_id: &str,
        name: &str,
        release: &str,
        target: Option<&Path>,
        bound_before: Option<Program>,
        fresh_before: Option<FreshBaseline>,
        asset_sha256: &str,
        revision: i64,
    ) -> AppResult<(Self, bool)> {
        let db = host.db()?;
        let id = key(app_id, revision);
        let target = target
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if db.installation_revision(app_id)? != revision {
            return Err("安装记录已改变，请刷新".into());
        }
        if let Some(raw) = db.uninstall_detail(&id, KIND)? {
            let prior: Self = serde_json::from_str(&raw)?;
            if !matches!(prior.row.status.as_str(), "failed" | "cancelled") {
                if prior.row.id != id
                    || prior.row.app_id != app_id
                    || prior.revision != revision
                    || prior.row.target != target
                    || prior.row.version.as_deref() != Some(release)
                    || prior.asset_sha256 != asset_sha256
                {
                    return Err(AppError::InstallNeedsVerification);
                }
                return Ok((prior, true));
            }
        }
        let receipt = Self {
            row: History {
                id,
                app_id: app_id.into(),
                name: name.into(),
                created: yezi_model::now_secs(),
                target,
                backup: None,
                status: "install_needs_verification".into(),
                digest: None,
                installation_id: None,
                version: Some(release.into()),
                size_bytes: None,
                can_restore: false,
                can_delete: false,
                can_rescan: false,
            },
            bound_before,
            fresh_before,
            asset_sha256: asset_sha256.into(),
            revision,
            restart_code: None,
        };
        receipt.persist(&db)?;
        Ok((receipt, false))
    }
    fn persist(&self, db: &Database) -> AppResult<()> {
        let raw = serde_json::to_string(self)?;
        db.durable(|| {
            if db.installation_revision(&self.row.app_id)? != self.revision {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            db.save_uninstall_history(&self.row.id, KIND, &raw)
        })?;
        Ok(())
    }
    pub fn returned(&mut self, host: &dyn InstallerHost, error: &AppError) -> AppResult<()> {
        self.row.status = match error {
            AppError::RestartRequired(code) => {
                self.restart_code = Some(*code);
                "restart_required"
            }
            e if e.is_cancelled() => "cancelled",
            AppError::InstallNeedsVerification => "install_needs_verification",
            _ => "failed",
        }
        .into();
        self.persist(&*host.db()?)
    }
    pub fn pending_error(&self) -> AppError {
        match self.restart_code {
            Some(code @ (1641 | 3010)) => AppError::RestartRequired(code),
            _ => AppError::InstallNeedsVerification,
        }
    }
}

// Called in the same transaction as normal install registration. Never stamp
// the guessed version or change the registration just to finish a history row.
pub(super) fn complete(db: &Database, app_id: &str, revision: i64) -> rusqlite::Result<()> {
    db.exec_write("UPDATE uninstall_history SET detail=json_set(detail,'$.status','completed') WHERE id=?1 AND kind=?2",
                  params![key(app_id,revision),KIND])?;
    Ok(())
}
