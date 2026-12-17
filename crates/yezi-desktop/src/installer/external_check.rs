//! Read-only rechecks survive app/process restarts. A platform exit that requests
//! a reboot must never be interpreted as permission to launch the runner again.
use super::engine::{
    candidate_entries, matches_release, observe_program, program_evidence, ExternalEvidenceReader,
};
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
use yezi_model::models::{InstallScope, InstalledApp, VersionSource};

const KIND: &str = "external_install_check";

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Program {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msi_registration: Option<super::external_identity::MsiRegistration>,
    #[serde(default)]
    pub rpm_instance: Option<String>,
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
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct ExternalAsset {
    pub name: String,
    pub method: String,
    pub verifies_download: bool,
    #[serde(default)]
    pub attempt: Option<u64>,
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
    #[serde(default)]
    pub asset: Option<ExternalAsset>,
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
        asset: ExternalAsset,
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
        let original_instance = if target.is_empty() {
            None
        } else {
            Some(db.installation(app_id)?.installation_id)
        };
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
                installation_id: original_instance,
                version: Some(release.into()),
                size_bytes: None,
                can_restore: false,
                can_delete: false,
                can_rescan: false,
            },
            bound_before,
            fresh_before,
            asset_sha256: asset_sha256.into(),
            asset: Some(asset),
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
    pub fn is_appx(&self) -> bool {
        self.asset
            .as_ref()
            .is_some_and(|a| super::capabilities::is_windows_app_package(Path::new(&a.name)))
    }
    pub async fn appx_baseline_unchanged(&self, reader: ExternalEvidenceReader) -> AppResult<bool> {
        let Some(before) = &self.fresh_before else {
            return Ok(false);
        };
        let (expected, name, id) = (
            before.expected.clone(),
            self.row.name.clone(),
            self.row.app_id.clone(),
        );
        let now = super::run_blocking(move || {
            let paths = candidate_entries(reader, &expected, &name, &id)?;
            match paths.as_slice() {
                [] => Some(None),
                [p] => Some(Some(program_evidence(p, reader)?)),
                _ => None,
            }
        })
        .await?;
        Ok(match (before.entries.as_slice(), &self.bound_before, now) {
            ([], None, Some(None)) => self.row.target.is_empty(),
            ([p], Some(old), Some(Some(current))) => *p == old.entry && *old == current,
            _ => false,
        })
    }
    pub fn pending_error(&self) -> AppError {
        match self.restart_code {
            Some(code @ (1641 | 3010)) => AppError::RestartRequired(code),
            _ => AppError::InstallNeedsVerification,
        }
    }
}

pub(super) async fn observe(
    check: &Receipt,
    reader: ExternalEvidenceReader,
    allow_versionless: bool,
) -> AppResult<Option<Program>> {
    let Some(release) = check.row.version.as_deref() else {
        return Ok(None);
    };
    if check.is_appx() {
        let Some(baseline) = &check.fresh_before else {
            return Ok(None);
        };
        let Some(intent) = super::appx_receipt::Intent::read(&baseline.expected) else {
            return Ok(None);
        };
        let (expected, name, id) = (
            baseline.expected.clone(),
            check.row.name.clone(),
            check.row.app_id.clone(),
        );
        let expected_lookup = expected.clone();
        let after = super::run_blocking(move || {
            let entries = candidate_entries(reader, &expected_lookup, &name, &id)?;
            let [entry]: [PathBuf; 1] = entries.try_into().ok()?;
            program_evidence(&entry, reader)
        })
        .await?;
        let Some(after) = after else { return Ok(None) };
        let allowed = if check.row.target.is_empty() {
            baseline.entries.is_empty() && check.bound_before.is_none()
        } else {
            check.bound_before.as_ref().is_some_and(|old| {
                baseline.entries.as_slice() == std::slice::from_ref(&old.entry)
                    && intent.successor(&expected, old)
                    && old.identity == after.identity
                    && old.native_stamp != after.native_stamp
            })
        };
        return Ok((allowed && intent.registered(&expected, &after)).then_some(after));
    }
    let native = check
        .asset
        .as_ref()
        .is_some_and(|a| matches!(a.method.as_str(), "pkg" | "rpm"))
        || check
            .fresh_before
            .as_ref()
            .is_some_and(|b| b.expected.native_stamp.is_some());
    if !check.row.target.is_empty() {
        let Some(before) = &check.bound_before else {
            return Ok(None);
        };
        let Some(after) = observe_program(
            PathBuf::from(&check.row.target),
            &check.row.name,
            &check.row.app_id,
            reader,
        )
        .await?
        else {
            return Ok(None);
        };
        if before.entry != after.entry || before.identity != after.identity {
            return Ok(None);
        }
        if check.asset.as_ref().is_some_and(|a| a.method == "msi")
            && !check.fresh_before.as_ref().is_some_and(|b| {
                b.expected.matches(&after.identity)
                    && before.msi_registration.as_ref().is_some_and(|old| {
                        after
                            .msi_registration
                            .as_ref()
                            .is_some_and(|now| now.confirms(&b.expected, Some(old)))
                    })
            })
        {
            return Ok(None);
        }
        let valid = if native {
            check
                .fresh_before
                .as_ref()
                .is_some_and(|b| after.confirms_native(&b.expected, Some(before)))
                && after.version.as_ref().is_some_and(|v| !v.trim().is_empty())
        } else {
            before.sha256 != after.sha256
                && (matches_release(after.version.as_deref(), release)
                    || (allow_versionless && after.version.is_none()))
                && super::platform::verify_external_installer_upgrade(
                    before.version.as_deref(),
                    after.version.as_deref(),
                    release,
                )
                .is_ok()
        };
        return Ok(valid.then_some(after));
    }

    let Some(baseline) = &check.fresh_before else {
        return Ok(None);
    };
    let (name, id, release) = (
        check.row.name.clone(),
        check.row.app_id.clone(),
        release.to_owned(),
    );
    let expected = baseline.expected.clone();
    let excluded = baseline.entries.clone();
    super::run_blocking(move || {
        let entries = candidate_entries(reader, &expected, &name, &id)?;
        let mut matching = Vec::new();
        for entry in entries {
            if excluded.contains(&entry) {
                continue;
            }
            // Matching but unreadable registry/receipt candidates are ambiguous.
            let proof = program_evidence(&entry, reader)?;
            if expected.msi_code.is_some()
                && !proof
                    .msi_registration
                    .as_ref()
                    .is_some_and(|r| r.confirms(&expected, None))
            {
                continue;
            }
            if (native && proof.confirms_native(&expected, None))
                || (!native && expected.matches(&proof.identity))
            {
                matching.push(proof);
            }
        }
        let [only]: [Program; 1] = matching.try_into().ok()?;
        (if native {
            expected.native_stamp.is_some()
                && only.version.as_ref().is_some_and(|v| !v.trim().is_empty())
        } else {
            matches_release(only.version.as_deref(), &release)
        })
        .then_some(only)
    })
    .await
}

/// Generic inventory repair cannot decide a pending install or retarget its old instance.
pub(super) fn pending_inventory_ids(
    db: &Database,
) -> rusqlite::Result<std::collections::HashSet<String>> {
    let mut pending = std::collections::HashSet::new();
    for (id, raw) in db.pending_external_installations()? {
        let Ok(check) = serde_json::from_str::<Receipt>(&raw) else {
            continue;
        };
        if id == check.row.id
            && id == key(&check.row.app_id, check.revision)
            && db.installation_revision(&check.row.app_id)? == check.revision
        {
            pending.insert(check.row.app_id);
        }
    }
    Ok(pending)
}

pub(super) async fn reconcile(
    state: &dyn InstallerHost,
    reader: ExternalEvidenceReader,
) -> AppResult<()> {
    use futures_util::{stream, StreamExt};
    let rows = state.db()?.pending_external_installations()?;
    stream::iter(rows)
        .for_each_concurrent(4, |(key, raw)| async move {
            if let Ok(check) = serde_json::from_str::<Receipt>(&raw) {
                if check.row.id == key && key == self::key(&check.row.app_id, check.revision) {
                    if let Err(err) = reconcile_one(state, check, &raw, reader).await {
                        log::debug!("保留待核对安装收据：{err}");
                    }
                }
            }
        })
        .await;
    Ok(())
}

async fn reconcile_one(
    state: &dyn InstallerHost,
    check: Receipt,
    raw: &str,
    reader: ExternalEvidenceReader,
) -> AppResult<()> {
    let Some(asset) = &check.asset else {
        return Ok(()); // pre-metadata receipts have no original asset name; do not guess.
    };
    let id = &check.row.app_id;
    let guard = state.install_locks().try_acquire(id)?;
    let old = {
        let db = state.db()?;
        if db.installation_revision(id)? != check.revision {
            return Ok(());
        }
        let old = db.get_managed_record(id)?;
        match (&old, &check.row.installation_id) {
            (Some(old), Some(instance))
                if !check.row.target.is_empty()
                    && old.install_path == check.row.target
                    && old.install_scope == Some(InstallScope::SystemInstaller)
                    && db.installation(id)?.installation_id == *instance => {}
            (None, None) if check.row.target.is_empty() => (),
            _ => return Ok(()),
        }
        old
    };
    if let Some(old) = &old {
        guard.lock_installed(old)?;
    }
    let Some(evidence) = observe(&check, reader, false).await? else {
        return Ok(());
    };
    guard.lock_path(&evidence.entry)?;
    super::protected::owned(state, id, &evidence.entry)?;
    // Repeat the exact evidence after taking the path lease; do not commit a
    // vanished, replaced, or newly ambiguous candidate.
    if observe(&check, reader, false).await?.as_ref() != Some(&evidence) {
        return Ok(());
    }
    let Some(version) = evidence.version else {
        return Ok(());
    };
    let path = old
        .as_ref()
        .filter(|_| !check.is_appx())
        .map(|a| a.install_path.clone())
        .or_else(|| evidence.entry.to_str().map(str::to_owned));
    let Some(path) = path else {
        return Ok(());
    };
    let app = InstalledApp {
        app_id: id.clone(),
        app_name: check.row.name.clone(),
        version,
        version_source: VersionSource::Auto,
        installed_at: yezi_model::now_secs(),
        install_method: asset.method.clone(),
        install_scope: Some(InstallScope::SystemInstaller),
        install_path: path,
        asset_name: asset.name.clone(),
        asset_sha256: check.asset_sha256.clone(),
        // A read-only recheck cannot acquire new destructive permissions.
        uninstall_command: None,
        icon: old.as_ref().and_then(|a| a.icon.clone()),
        icon_bg: old.as_ref().and_then(|a| a.icon_bg.clone()),
    };
    guard.invalidate()?;
    {
        let db = state.db()?;
        db.durable(|| {
            if db.installation_revision(id)? != check.revision
                || db.uninstall_detail(&check.row.id, KIND)?.as_deref() != Some(raw)
                || check.row.installation_id.as_ref().is_some_and(|expected| {
                    !db.installation(id).is_ok_and(|row| &row.installation_id == expected)
                })
            {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            let no_path_collision = db.get_managed_records()?.into_iter().all(|other| {
                other.app_id == app.app_id || {
                    let path = Path::new(other.install_path.trim_matches('"'));
                    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
                    let test = &evidence.entry;
                    if cfg!(windows) {
                        let left = PathBuf::from(path.to_string_lossy().to_lowercase());
                        let right = PathBuf::from(test.to_string_lossy().to_lowercase());
                        !left.starts_with(&right) && !right.starts_with(&left)
                    } else {
                        !path.starts_with(test) && !test.starts_with(path)
                    }
                }
            });
            if !no_path_collision {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            if old.is_some() {
                super::managed::record_upgrade(&db, &app)?;
            } else {
                super::managed::record_installed(&db, &app)?;
            }
            db.exec_write(
                "UPDATE installation_instances SET file_proof=NULL,removal_grant=NULL WHERE app_id=?1",
                [id],
            )?;
            complete(&db, id, check.revision)?;
            super::rpm_deployment::bind(&db, &app, check.revision, evidence.rpm_instance.as_deref())?;
            super::appx_receipt::bind(&db,&app,check.revision,evidence.native_stamp.as_deref().filter(|_|check.is_appx()))?;
            Ok(())
        })?;
    }
    state.downloads().settle_external_check(
        id,
        &asset.name,
        asset.attempt,
        asset.verifies_download,
    );
    Ok(())
}

// Called in the same transaction as normal install registration. Never stamp
// the guessed version or change the registration just to finish a history row.
pub(super) fn complete(db: &Database, app_id: &str, revision: i64) -> rusqlite::Result<()> {
    db.exec_write("UPDATE uninstall_history SET detail=json_set(detail,'$.status','completed') WHERE id=?1 AND kind=?2",
                  params![key(app_id,revision),KIND])?;
    Ok(())
}
