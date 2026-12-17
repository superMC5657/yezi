//! An upstream release label is useful only while its exact installed package,
//! executable, and YeZi installation instance are still observable.
use super::{engine::ExternalEvidenceReader, external_identity::ExpectedProduct};
use rusqlite::params;
use serde::Deserialize;
use std::path::Path;
use yezi_db::Database;
use yezi_model::models::InstalledApp;

pub(super) fn bind(
    db: &Database,
    app: &InstalledApp,
    revision: i64,
    instance: Option<&str>,
) -> rusqlite::Result<()> {
    if app.install_method != "rpm" || instance.is_none() {
        return Ok(());
    }
    let id = super::external_check::key(&app.app_id, revision);
    db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,status,snapshot)
      SELECT 'rpm-deployed-'||h.id,i.app_id,i.installation_id,i.generation,'rpm_deploy','rpm_done',
        json_object('release', json_extract(h.detail,'$.version'), 'expected', json_extract(h.detail,'$.fresh_before.expected'),
                    'entry',?3,'asset',?4,'sha',?5,'rpm_instance',?6)
      FROM installation_instances i JOIN uninstall_history h ON h.id=?1 AND h.kind='external_install_check'
      WHERE i.app_id=?2 AND json_extract(h.detail,'$.app_id')=i.app_id
      AND json_extract(h.detail,'$.status')='completed' AND json_extract(h.detail,'$.asset_sha256')=?5
      AND json_extract(h.detail,'$.fresh_before.expected.publisher')='system:rpmdb'
      AND length(json_extract(h.detail,'$.fresh_before.expected.native_stamp'))>0",
      params![id, app.app_id, app.install_path, app.asset_name, app.asset_sha256, instance])?;
    Ok(())
}

#[derive(Deserialize)]
pub struct RpmReleaseProof {
    rpm_instance: String,
    release: String,
    expected: ExpectedProduct,
    entry: String,
    asset: String,
    sha: String,
}
impl RpmReleaseProof {
    pub fn load(db: &Database, app: &InstalledApp) -> rusqlite::Result<Option<Self>> {
        if app.install_method != "rpm" {
            return Ok(None);
        }
        let raw:Option<String>=db.query_scalar_opt("SELECT o.snapshot FROM installation_instances i JOIN lifecycle_operations o USING(app_id,installation_id,generation) WHERE i.app_id=?1 AND o.kind='rpm_deploy' AND o.status='rpm_done' ORDER BY o.rowid DESC LIMIT 1",[&app.app_id])?;
        Ok(raw
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .filter(|r| {
                r.asset == app.asset_name
                    && !r.release.is_empty()
                    && r.sha == app.asset_sha256
                    && r.entry == app.install_path
                    && r.expected.publisher == "system:rpmdb"
                    && r.expected.native_stamp.is_some()
            }))
    }
    pub fn confirmed_release(self, reader: ExternalEvidenceReader) -> Option<String> {
        let path = Path::new(&self.entry);
        if !path.is_absolute()
            || !path.symlink_metadata().ok()?.is_file()
            || path.canonicalize().ok()? != path
        {
            return None;
        }
        let evidence = (reader.program)(path)?;
        if evidence.rpm_instance.as_deref() != Some(&self.rpm_instance)
            || evidence.identity.component != self.entry
            || !self.expected.matches(&evidence.identity)
            || self.expected.native_stamp != evidence.native_stamp
        {
            return None;
        }
        Some(self.release)
    }
}

/// Same package identity as the deployment, but not proof of any release archive.
#[cfg(target_os = "linux")]
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
pub(super) struct InventoryBinding {
    product: String,
    stamp: String,
    instance: String,
    entry: String,
}

#[cfg(target_os = "linux")]
#[derive(PartialEq, Eq)]
pub(super) enum InventoryObservation {
    Present(InventoryBinding, String),
    Missing,
    Uncertain,
}

#[cfg(target_os = "linux")]
impl InventoryBinding {
    pub(super) fn load(db: &Database, app: &InstalledApp) -> rusqlite::Result<Option<Self>> {
        let raw: Option<String> = db.query_scalar_opt(
            "SELECT o.snapshot FROM installation_instances i JOIN lifecycle_operations o USING(app_id,installation_id,generation)
             WHERE i.app_id=?1 AND o.kind='rpm_observation' AND o.status='observed' ORDER BY o.rowid DESC LIMIT 1",
            [&app.app_id],
        )?;
        if let Some(raw) = raw {
            return Ok(serde_json::from_str::<Self>(&raw)
                .ok()
                .filter(|v| v.entry == app.install_path));
        }
        Ok(RpmReleaseProof::load(db, app)?.and_then(|p| {
            Some(Self {
                product: p.expected.product,
                stamp: p.expected.native_stamp?,
                instance: p.rpm_instance,
                entry: p.entry,
            })
        }))
    }

    pub(super) fn observe(&self, reader: ExternalEvidenceReader) -> InventoryObservation {
        use InventoryObservation::*;
        let expected = ExpectedProduct {
            product: self.product.clone(),
            publisher: "system:rpmdb".into(),
            native_stamp: None,
            msi_related: vec![],
            msi_code: None,
        };
        let inspect = || -> Option<InventoryObservation> {
            let candidates = (reader.candidates)(&expected)?;
            if candidates.is_empty() {
                return Some(Missing);
            }
            let old = Path::new(&self.entry);
            // Prefer the exact old entry; never resolve a relocated tool by a fuzzy
            // name. If it has moved there must be a single eligible owned entry.
            let candidate = if let Some(same) = candidates.iter().find(|p| p.as_path() == old) {
                same
            } else {
                let [only] = candidates.as_slice() else {
                    return None;
                };
                only
            };
            if !candidate.is_absolute()
                || !candidate.symlink_metadata().ok()?.is_file()
                || candidate.canonicalize().ok()? != *candidate
            {
                return None;
            }
            let proof = (reader.program)(candidate)?;
            let entry = candidate.to_str()?;
            if proof.identity.component != entry || !expected.matches(&proof.identity) {
                return None;
            }
            Some(Present(
                Self {
                    product: self.product.clone(),
                    stamp: proof.native_stamp?,
                    instance: proof.rpm_instance?,
                    entry: entry.into(),
                },
                proof.version?,
            ))
        };
        inspect().unwrap_or(Uncertain)
    }

    pub(super) fn save(&self, db: &Database, app: &InstalledApp) -> rusqlite::Result<()> {
        let raw = serde_json::to_string(self).map_err(|_| rusqlite::Error::InvalidQuery)?;
        let n = db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,status,snapshot)
          SELECT 'rpm-observed-'||i.installation_id||'-'||i.generation,i.app_id,i.installation_id,i.generation,'rpm_observation','observed',?2
          FROM installation_instances i WHERE i.app_id=?1 AND i.removal_grant IS NULL",params![app.app_id,raw])?;
        if n != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        db.remove_update_result(&app.app_id)?;
        Ok(())
    }

    pub(super) fn successor(&self, old: &InstalledApp, version: String) -> InstalledApp {
        let mut row = old.clone();
        row.install_path.clone_from(&self.entry);
        row.version = version;
        row.version_source = yezi_model::models::VersionSource::Probed;
        row.asset_sha256.clear();
        row.uninstall_command = None;
        row
    }
}
