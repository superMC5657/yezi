//! Read-only rechecks survive app/process restarts. A platform exit that requests
//! a reboot must never be interpreted as permission to launch the runner again.
use super::engine::{
    candidate_entries, matches_release, observe_program, program_entry, program_evidence,
    ExternalEvidenceReader,
};
use super::{
    external_identity::{ExpectedProduct, ProductIdentity},
    leftovers::{History, HistoryAction},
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
    // Receipts without asset metadata are display-only. A new request must
    // retain them as history and cannot reuse their installation evidence.
    #[serde(default)]
    pub bound_before: Option<Program>,
    #[serde(default)]
    pub fresh_before: Option<FreshBaseline>,
    asset_sha256: String,
    #[serde(default)]
    pub asset: Option<ExternalAsset>,
    revision: i64,
    pub restart_code: Option<i32>,
    /// The installer ran to a successful exit. Only then may the result be
    /// recorded from a located entry instead of exact product evidence.
    #[serde(default)]
    pub exited: bool,
    /// App Installer returned to YeZi, but Windows has not yet registered the
    /// package. A prepared receipt alone is never enough to repeat a handoff.
    #[serde(default)]
    appx_handoff_returned: bool,
}

pub(super) fn key(app_id: &str, revision: i64) -> String {
    format!(
        "external-{:x}",
        Sha256::digest(format!("{revision}:{app_id}").as_bytes())
    )
}

/// A different strategy must not advance the installation revision under
/// an unresolved external installer, which would orphan its recheck evidence.
pub fn ensure_no_pending_external(db: &Database, app_id: &str, revision: i64) -> AppResult<()> {
    if let Some(raw) = db.uninstall_detail(&key(app_id, revision), KIND)? {
        if let Some(prior) = pending_receipt(&raw)? {
            return Err(prior.pending_error());
        }
    }
    Ok(())
}

// Reconciliation needs the original asset. Readable pre-asset history can be
// archived, but a damaged receipt with asset metadata must not be discarded.
fn pending_receipt(raw: &str) -> AppResult<Option<Receipt>> {
    let value: serde_json::Value = serde_json::from_str(raw)?;
    if value["asset"].is_null() {
        serde_json::from_value::<History>(value)?;
        return Ok(None);
    }
    let receipt: Receipt = serde_json::from_value(value)?;
    Ok(matches!(
        receipt.row.status.as_str(),
        "restart_required" | "install_needs_verification"
    )
    .then_some(receipt))
}

impl Receipt {
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        host: &dyn InstallerHost,
        app_id: &str,
        name: &str,
        release: &str,
        requested_update: bool,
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
        // Only the active receipt uses the revision key for rechecks and
        // package bindings. A failed or cancelled run is history in its own right.
        let mut archive_as = None;
        if let Some(raw) = db.uninstall_detail(&id, KIND)? {
            if let Some(prior) = pending_receipt(&raw)? {
                if prior.row.id != id
                    || prior.row.app_id != app_id
                    || prior.revision != revision
                    || prior.row.target != target
                    || prior.row.version.as_deref() != Some(release)
                    || prior.asset_sha256 != asset_sha256
                    || prior
                        .asset
                        .as_ref()
                        .is_some_and(|old| old.name != asset.name || old.method != asset.method)
                {
                    return Err(prior.pending_error());
                }
                // A restart or an unobserved exit allows only a recheck. Retrying a
                // finished installer or a manual App Installer handoff must preserve
                // the original baseline until installation has been confirmed.
                if prior.row.status == "restart_required"
                    || !(prior.exited || (prior.is_appx() && prior.appx_handoff_returned))
                {
                    return Ok((prior, true));
                }
                let mut retry = prior;
                retry.asset = Some(asset);
                retry.exited = false;
                retry.appx_handoff_returned = false;
                retry.persist(&db, None)?;
                return Ok((retry, false));
            }
            archive_as = Some((
                format!("archived-external-{}", super::review::random_id()?),
                raw,
            ));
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
                previous_version: None,
                action: Some(if requested_update {
                    HistoryAction::Update
                } else {
                    HistoryAction::Install
                }),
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
            exited: false,
            appx_handoff_returned: false,
        };
        receipt.persist(&db, archive_as)?;
        Ok((receipt, false))
    }
    fn persist(&self, db: &Database, archive_as: Option<(String, String)>) -> AppResult<()> {
        let raw = serde_json::to_string(self)?;
        db.durable(|| {
            if db.installation_revision(&self.row.app_id)? != self.revision {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            if let Some((archive_id, previous)) = archive_as {
                // Keep the original timestamp and rowid. Moving the old run and
                // reserving its key for the new one must commit together.
                let moved = db.exec_write(
                    "UPDATE uninstall_history SET id=?3,detail=json_set(detail,'$.id',?3)
                     WHERE id=?1 AND kind=?2 AND detail=?4",
                    params![self.row.id, KIND, archive_id, previous],
                )?;
                if moved != 1 {
                    return Err(rusqlite::Error::QueryReturnedNoRows);
                }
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
            AppError::InstallNeedsVerification => {
                self.appx_handoff_returned = self.is_appx();
                "install_needs_verification"
            }
            _ => "failed",
        }
        .into();
        self.persist(&*host.db()?, None)
    }
    pub fn exited_successfully(&mut self, host: &dyn InstallerHost) -> AppResult<()> {
        self.exited = true;
        self.persist(&*host.db()?, None)
    }
    pub fn is_appx(&self) -> bool {
        self.asset
            .as_ref()
            .is_some_and(|a| super::capabilities::is_windows_app_package(Path::new(&a.name)))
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

/// Returns `true` only when `old` still exists on disk and resolves to the same
/// executable as `new`. When an external installer relocates a program, this
/// returns `false` so the verified new path is locked and persisted.
pub(super) fn same_existing_executable(old: &Path, new: &Path) -> bool {
    if !old.is_file() {
        return false;
    }
    let norm = |p: &Path| {
        let p = super::paths::canonical(p).unwrap_or_else(|_| p.to_path_buf());
        if cfg!(windows) {
            PathBuf::from(p.to_string_lossy().to_lowercase())
        } else {
            p
        }
    };
    norm(old) == norm(new)
}

/// Exact evidence first; after a successful installer exit, any executable
/// entry found at the original path, through the product's registry rows or
/// by a loose name lookup. For MSIX/AppX packages (where App Installer opens
/// asynchronously), never accept pre-existing baseline entries. For
/// `restart_required` without exact installer metadata (`fresh_before == None`),
/// accept a changed binary or newly located entry after reboot so incomplete
/// installers never deadlock. The newest candidate wins.
pub(super) async fn locate(
    check: &Receipt,
    reader: ExternalEvidenceReader,
    allow_versionless: bool,
) -> AppResult<Option<Program>> {
    if let Some(found) = observe(check, reader, allow_versionless).await? {
        return Ok(Some(found));
    }
    let restart_fallback = check.restart_code.is_some() && check.fresh_before.is_none();
    let Some(release) = check
        .row
        .version
        .clone()
        .filter(|_| check.exited || restart_fallback)
    else {
        return Ok(None);
    };
    let target = check.row.target.clone();
    let (name, id) = (check.row.name.clone(), check.row.app_id.clone());
    let expected = check.fresh_before.as_ref().map(|b| b.expected.clone());
    let baseline_entries = check
        .fresh_before
        .as_ref()
        .map(|b| b.entries.clone())
        .unwrap_or_default();
    let prior_sha256 = check.bound_before.as_ref().map(|b| b.sha256.clone());
    let prior_identity = check.bound_before.as_ref().map(|b| b.identity.clone());
    let appx = check.is_appx();
    super::run_blocking(move || {
        fn add(entries: &mut Vec<PathBuf>, entry: Option<PathBuf>) {
            if let Some(entry) = entry.filter(|e| !entries.contains(e)) {
                entries.push(entry);
            }
        }
        let mut entries = Vec::new();
        if !target.is_empty() && !appx {
            add(&mut entries, program_entry(Path::new(&target), &name, &id));
        }
        if entries.is_empty() {
            if let Some(expected) = &expected {
                for entry in candidate_entries(reader, expected, &name, &id).unwrap_or_default() {
                    if appx && baseline_entries.contains(&entry) {
                        continue;
                    }
                    add(&mut entries, Some(entry));
                }
            }
        }
        if entries.is_empty() && !appx {
            for path in (reader.located)(&name, &id).unwrap_or_default() {
                add(&mut entries, program_entry(&path, &name, &id));
            }
        }
        let entry = entries
            .into_iter()
            .max_by_key(|e| std::fs::metadata(e).and_then(|m| m.modified()).ok())?;
        let observed = (reader.program)(&entry);
        let located = located_program_from(&entry, observed.clone(), reader, &name, &release)?;
        if restart_fallback {
            if let Some(old_sha) = &prior_sha256 {
                if located.sha256 == *old_sha {
                    return None;
                }
            }
            if let (Some(old_id), Some(now)) = (&prior_identity, &observed) {
                if now.identity != *old_id {
                    return None;
                }
            }
        }
        Some(located)
    })
    .await
}

fn located_program_from(
    entry: &Path,
    observed: Option<super::engine::ProgramEvidence>,
    reader: ExternalEvidenceReader,
    name: &str,
    release: &str,
) -> Option<Program> {
    let (_, sha256) = super::downloader_progress::sha256_of_file_blocking(entry).ok()?;
    let version = observed
        .as_ref()
        .and_then(|p| p.version.clone())
        .or_else(|| (reader.version)(entry))
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| release.to_owned());
    Some(match observed {
        Some(p) => Program {
            msi_registration: p.msi_registration,
            rpm_instance: p.rpm_instance,
            native_stamp: p.native_stamp,
            entry: entry.to_owned(),
            sha256,
            identity: p.identity,
            version: Some(version),
        },
        None => Program {
            msi_registration: None,
            rpm_instance: None,
            native_stamp: None,
            entry: entry.to_owned(),
            sha256,
            identity: ProductIdentity {
                product: name.to_lowercase(),
                publisher: String::new(),
                component: String::new(),
            },
            version: Some(version),
        },
    })
}

/// Generic inventory repair cannot decide a pending install or retarget its old instance.
pub fn pending_inventory_ids(db: &Database) -> rusqlite::Result<std::collections::HashSet<String>> {
    let mut pending = std::collections::HashSet::new();
    for (id, raw) in db.pending_external_installations()? {
        let Ok(check) = serde_json::from_str::<Receipt>(&raw) else {
            continue;
        };
        if check.asset.is_some()
            && id == check.row.id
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
    let Some(evidence) = locate(&check, reader, false).await? else {
        return Ok(());
    };
    guard.lock_path(&evidence.entry)?;
    super::protected::owned(state, id, &evidence.entry)?;
    // Repeat the exact evidence after taking the path lease; do not commit a
    // vanished, replaced, or newly ambiguous candidate.
    if locate(&check, reader, false).await?.as_ref() != Some(&evidence) {
        return Ok(());
    }
    let Some(version) = evidence.version else {
        return Ok(());
    };
    let path = old
        .as_ref()
        .filter(|a| {
            !check.is_appx()
                && same_existing_executable(Path::new(&a.install_path), &evidence.entry)
        })
        .map(|a| a.install_path.clone())
        .or_else(|| {
            yezi_model::path_utils::strip_verbatim_drive(evidence.entry.clone())
                .to_str()
                .map(str::to_owned)
        });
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
                    let path = super::paths::canonical(path).unwrap_or_else(|_| path.to_owned());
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
            super::activity::Before::new(old, check.revision).complete_external(&db, &app)?;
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

/// Only registration may finish a pending receipt. Update the status and
/// details together, preserving the original release label and evidence.
pub(super) fn describe(
    db: &Database,
    installed: &InstalledApp,
    revision: i64,
    action: HistoryAction,
    previous_version: Option<&str>,
    finish_pending: bool,
) -> rusqlite::Result<bool> {
    let action = serde_json::to_string(&action)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    Ok(db.exec_write(
        "UPDATE uninstall_history SET detail=json_set(detail,'$.status','completed','$.target',?3,
           '$.previous_version',?4,'$.action',CASE
             WHEN ?6 AND ?4 IS NULL AND json_extract(detail,'$.action')='update' THEN 'update'
             ELSE json(?5) END)
         WHERE id=?1 AND kind=?2 AND CASE WHEN ?6
             THEN json_extract(detail,'$.status') IN ('install_needs_verification','restart_required')
             ELSE json_extract(detail,'$.status')='completed' END",
        params![
            key(&installed.app_id, revision),
            KIND,
            installed.install_path,
            previous_version,
            action,
            finish_pending
        ],
    )? > 0)
}

#[cfg(test)]
mod review_fix_tests {
    use super::*;
    use crate::installer::engine::{ExpectedProduct, ProductIdentity, ProgramEvidence};

    #[test]
    fn lifecycle_guard_asset_switch_preserves_pending_evidence() {
        use crate::installer::{leftovers, TestInstallerHost};
        for error in [
            AppError::RestartRequired(3010),
            AppError::InstallNeedsVerification,
        ] {
            let temp = tempfile::tempdir().unwrap();
            let host =
                TestInstallerHost::new(Database::open(temp.path().join("install.db")).unwrap());
            let id = "owner/tool";
            let revision = host.db().unwrap().installation_revision(id).unwrap();
            let prepare = |version: &str| {
                Receipt::prepare(
                    &host,
                    id,
                    "Tool",
                    version,
                    false,
                    None,
                    None,
                    None,
                    version,
                    ExternalAsset {
                        name: format!("setup-{version}.exe"),
                        method: "setup_exe".into(),
                        verifies_download: true,
                        attempt: None,
                    },
                    revision,
                )
            };
            let (mut first, _) = prepare("v1").unwrap();
            assert!(prepare("v1").unwrap().1);
            first.returned(&host, &error).unwrap();
            let before = host.db().unwrap().pending_external_installations().unwrap();
            assert!(prepare("v2").is_err());
            assert!(prepare("v1").unwrap().1);
            assert!(ensure_no_pending_external(&*host.db().unwrap(), id, revision).is_err());
            let rows = leftovers::history(&host).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].status, first.row.status);
            assert_eq!(rows[0].version.as_deref(), Some("v1"));
            assert_eq!(rows[0].action, Some(HistoryAction::Install));
            drop(host);
            let reopened = Database::open(temp.path().join("install.db")).unwrap();
            assert_eq!(reopened.pending_external_installations().unwrap(), before);
        }
    }

    #[test]
    fn lifecycle_guard_appx_only_completed_handoffs_can_retry_identical_bytes() {
        use crate::installer::TestInstallerHost;
        let temp = tempfile::tempdir().unwrap();
        let host = TestInstallerHost::new(Database::open(temp.path().join("install.db")).unwrap());
        let id = "owner/tool";
        let revision = host.db().unwrap().installation_revision(id).unwrap();
        let prepare = |digest: &str| {
            Receipt::prepare(
                &host,
                id,
                "Tool",
                "2.0.0",
                false,
                None,
                None,
                None,
                digest,
                ExternalAsset {
                    name: "tool.msix".into(),
                    method: "setup_exe".into(),
                    verifies_download: true,
                    attempt: Some(1),
                },
                revision,
            )
        };
        let (mut current, replay) = prepare("original").unwrap();
        assert!(!replay);
        assert!(
            prepare("original").unwrap().1,
            "an in-flight handoff is read-only"
        );
        current
            .returned(&host, &AppError::InstallNeedsVerification)
            .unwrap();
        let before = host.db().unwrap().pending_external_installations().unwrap();
        assert!(prepare("different").is_err());
        assert_eq!(
            host.db().unwrap().pending_external_installations().unwrap(),
            before
        );
        assert!(!prepare("original").unwrap().1);
        assert!(prepare("original").unwrap().1);
    }

    #[test]
    fn lifecycle_guard_legacy_pending_without_asset_is_archived_without_losing_history() {
        use crate::installer::{leftovers, TestInstallerHost};
        for (history_only, status) in [
            (false, "restart_required"),
            (true, "install_needs_verification"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let host =
                TestInstallerHost::new(Database::open(tmp.path().join("legacy.db")).unwrap());
            let app = "owner/tool";
            let revision = host.db().unwrap().installation_revision(app).unwrap();
            let id = key(app, revision);
            let mut legacy = serde_json::json!({
                "id": id, "app_id": app, "name": "Tool", "created": 7,
                "target": "", "backup": null, "status": status, "version": "v1",
                "custom_evidence": {"product": "prior"}
            });
            if !history_only {
                legacy["asset_sha256"] = "v1-digest".into();
                legacy["revision"] = revision.into();
                legacy["restart_code"] = 3010.into();
            }
            host.db()
                .unwrap()
                .save_uninstall_history(&id, KIND, &legacy.to_string())
                .unwrap();
            assert!(ensure_no_pending_external(&*host.db().unwrap(), app, revision).is_ok());
            assert!(pending_inventory_ids(&*host.db().unwrap())
                .unwrap()
                .is_empty());
            let (_, replay) = Receipt::prepare(
                &host,
                app,
                "Tool",
                "v2",
                false,
                None,
                None,
                None,
                "new",
                ExternalAsset {
                    name: "new.exe".into(),
                    method: "setup_exe".into(),
                    verifies_download: true,
                    attempt: Some(2),
                },
                revision,
            )
            .unwrap();
            assert!(!replay);
            let history = leftovers::history(&host).unwrap();
            assert_eq!(history.len(), 2);
            let archived = history.iter().find(|row| row.id != id).unwrap();
            assert_eq!(archived.status, status);
            assert_eq!(archived.action, Some(HistoryAction::Install));
            legacy["id"] = archived.id.clone().into();
            let db = host.db().unwrap();
            let saved = db.uninstall_detail(&archived.id, KIND).unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&saved).unwrap(),
                legacy
            );
            assert_eq!(db.pending_external_installations().unwrap().len(), 1);
        }
    }

    #[test]
    fn a_failed_retry_reservation_keeps_the_original_receipt_and_order() {
        use crate::installer::{leftovers, TestInstallerHost};
        let temp = tempfile::tempdir().unwrap();
        let host = TestInstallerHost::new(Database::open(temp.path().join("install.db")).unwrap());
        let app_id = "owner/tool";
        let revision = host.db().unwrap().installation_revision(app_id).unwrap();
        let prepare = |version: &str| {
            Receipt::prepare(
                &host,
                app_id,
                "Tool",
                version,
                false,
                None,
                None,
                None,
                "digest",
                ExternalAsset {
                    name: format!("setup-{version}.exe"),
                    method: "setup_exe".into(),
                    verifies_download: true,
                    attempt: None,
                },
                revision,
            )
        };
        let (mut first, _) = prepare("v1").unwrap();
        first
            .returned(&host, &AppError::cancelled("cancel"))
            .unwrap();
        // Keep the display fields but no private installation evidence.
        host.db()
            .unwrap()
            .save_uninstall_history(
                &first.row.id,
                KIND,
                &serde_json::to_string(&first.row).unwrap(),
            )
            .unwrap();
        let original = host.db().unwrap().uninstall_history().unwrap();
        host.db()
            .unwrap()
            .exec_write(
                "CREATE TEMP TRIGGER refuse_retry BEFORE INSERT ON uninstall_history
                 BEGIN SELECT RAISE(ABORT,'cannot write'); END",
                [],
            )
            .unwrap();
        assert!(prepare("v2").is_err());
        assert_eq!(host.db().unwrap().uninstall_history().unwrap(), original);
        host.db()
            .unwrap()
            .exec_write("DROP TRIGGER refuse_retry", [])
            .unwrap();
        let (mut second, _) = prepare("v2").unwrap();
        second
            .returned(&host, &AppError::RestartRequired(3010))
            .unwrap();
        let (_, recheck) = prepare("v2").unwrap();
        assert!(recheck);
        let rows = leftovers::history(&host).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].status, "restart_required");
        assert_eq!(rows[0].version.as_deref(), Some("v2"));
        assert_eq!(rows[1].status, "cancelled");
        assert_eq!(rows[1].version.as_deref(), Some("v1"));
        assert_ne!(rows[0].id, rows[1].id);
    }

    fn test_reader() -> ExternalEvidenceReader {
        ExternalEvidenceReader {
            #[cfg(target_os = "linux")]
            rpm_inventory: |_| None,
            installer: |_, _| None,
            candidates: |_| None,
            program: |_| None,
            located: |_, _| None,
            version: |_| None,
        }
    }

    #[tokio::test]
    async fn appx_update_locate_does_not_commit_against_still_present_v1_target() {
        let dir = tempfile::tempdir().unwrap();
        let v1 = dir.path().join("App.exe");
        std::fs::write(&v1, b"v1-binary").unwrap();
        let receipt = Receipt {
            row: History {
                id: "ext:acme/app:1".into(),
                app_id: "acme/app".into(),
                name: "App".into(),
                created: 1,
                target: v1.display().to_string(),
                backup: None,
                status: "install_needs_verification".into(),
                digest: None,
                installation_id: Some("inst-1".into()),
                version: Some("2.0.0".into()),
                previous_version: None,
                action: None,
                size_bytes: None,
                can_restore: false,
                can_delete: false,
                can_rescan: false,
            },
            bound_before: None,
            fresh_before: Some(FreshBaseline {
                expected: ExpectedProduct {
                    product: "appx:Acme_123".into(),
                    publisher: "CN=Acme".into(),
                    msi_code: None,
                    msi_related: vec![],
                    native_stamp: Some("Acme_2.0.0.0_x64__123".into()),
                },
                entries: vec![v1.clone()],
            }),
            asset_sha256: "abc".into(),
            asset: Some(ExternalAsset {
                name: "App-2.0.0.msixbundle".into(),
                method: "setup_exe".into(),
                verifies_download: true,
                attempt: None,
            }),
            revision: 1,
            restart_code: None,
            exited: true,
            appx_handoff_returned: false,
        };
        assert!(locate(&receipt, test_reader(), true)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn restart_required_without_exact_metadata_settles_only_when_binary_changes() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Tool.exe");
        std::fs::write(&exe, b"v1-bytes").unwrap();
        let (_, v1_sha) = super::super::downloader_progress::sha256_of_file_blocking(&exe).unwrap();
        let receipt = Receipt {
            row: History {
                id: "ext:acme/tool:1".into(),
                app_id: "acme/tool".into(),
                name: "Tool".into(),
                created: 1,
                target: exe.display().to_string(),
                backup: None,
                status: "restart_required".into(),
                digest: None,
                installation_id: Some("inst-1".into()),
                version: Some("2.0.0".into()),
                previous_version: None,
                action: None,
                size_bytes: None,
                can_restore: false,
                can_delete: false,
                can_rescan: false,
            },
            bound_before: Some(Program {
                entry: exe.clone(),
                identity: ProductIdentity {
                    product: "Tool".into(),
                    publisher: String::new(),
                    component: String::new(),
                },
                version: Some("1.0.0".into()),
                sha256: v1_sha,
                msi_registration: None,
                rpm_instance: None,
                native_stamp: None,
            }),
            fresh_before: None,
            asset_sha256: "abc".into(),
            asset: Some(ExternalAsset {
                name: "Tool-2.0.0-setup.exe".into(),
                method: "setup_exe".into(),
                verifies_download: true,
                attempt: None,
            }),
            revision: 1,
            restart_code: Some(3010),
            exited: false,
            appx_handoff_returned: false,
        };
        // Unchanged binary before reboot must NOT settle.
        assert!(locate(&receipt, test_reader(), false)
            .await
            .unwrap()
            .is_none());
        // Once reboot replaces the file, incomplete-metadata installer settles cleanly.
        std::fs::write(&exe, b"v2-bytes-after-reboot").unwrap();
        let found = locate(&receipt, test_reader(), false)
            .await
            .unwrap()
            .expect("changed binary should settle restart_required without metadata");
        assert_eq!(found.version.as_deref(), Some("2.0.0"));
        let _ = std::marker::PhantomData::<ProgramEvidence>;
    }

    #[test]
    fn relocated_program_is_not_treated_as_same_existing_executable() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("v1").join("tool.exe");
        let new = tmp.path().join("v2").join("tool.exe");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        std::fs::write(&old, b"v1").unwrap();
        std::fs::write(&new, b"v2").unwrap();
        assert!(same_existing_executable(&old, &old));
        assert!(!same_existing_executable(&old, &new));
        std::fs::remove_file(&old).unwrap();
        assert!(!same_existing_executable(&old, &new));
    }
}
