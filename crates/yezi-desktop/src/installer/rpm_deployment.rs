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
#[doc(hidden)]
pub struct InventoryBinding {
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
    /// Establishes a new observation only for an explicit system import with
    /// a current, uniquely attributed RPM owner. A legacy unbound row cannot
    /// silently adopt whatever happens to be at its old path later.
    pub fn prepare_import(
        reader: ExternalEvidenceReader,
        ownership: fn(&str) -> Option<Option<super::AssetKind>>,
        app: &mut InstalledApp,
    ) -> Option<Self> {
        if app.install_method != "system_import"
            || ownership(&app.install_path) != Some(Some(super::AssetKind::Rpm))
        {
            return None;
        }
        let path = Path::new(&app.install_path);
        if !path.is_absolute()
            || !path.symlink_metadata().ok()?.is_file()
            || path.canonicalize().ok()? != path
        {
            return None;
        }
        let proof = (reader.program)(path)?;
        if proof.identity.publisher != "system:rpmdb"
            || proof.identity.component != app.install_path
        {
            return None;
        }
        let version = proof.version?;
        let binding = Self {
            product: proof.identity.product,
            stamp: proof.native_stamp?,
            instance: proof.rpm_instance?,
            entry: app.install_path.clone(),
        };
        if binding.observe(reader)
            != InventoryObservation::Present(binding.clone(), version.clone())
        {
            return None;
        }
        app.install_method = "rpm".into();
        app.install_scope = Some(yezi_model::models::InstallScope::SystemInstaller);
        app.asset_name.clear();
        *app = binding.successor(app, version);
        Some(binding)
    }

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
        use super::platform::linux::RpmInventory;
        let inspect = || -> Option<InventoryObservation> {
            let RpmInventory::Installed {
                stamp,
                instance,
                version,
                candidates,
            } = (reader.rpm_inventory)(&expected)?
            else {
                return Some(Missing);
            };
            let old = Path::new(&self.entry);
            // Prefer the exact already bound entry; otherwise permit only one
            // usable, directly attributed executable. An empty or ambiguous
            // list means installed without a usable entry, not removed.
            let candidate = candidates.iter().find(|p| p.as_path() == old).or_else(|| {
                match candidates.as_slice() {
                    [one] => Some(one),
                    _ => None,
                }
            });
            let entry = if let Some(path) = candidate {
                if !path.is_absolute()
                    || !path.symlink_metadata().ok()?.is_file()
                    || path.canonicalize().ok()? != *path
                {
                    String::new()
                } else {
                    let proof = (reader.program)(path)?;
                    if !expected.matches(&proof.identity)
                        || proof.native_stamp.as_ref() != Some(&stamp)
                        || proof.rpm_instance.as_ref() != Some(&instance)
                        || Path::new(&proof.identity.component) != path
                    {
                        return None;
                    }
                    proof.identity.component
                }
            } else {
                String::new()
            };
            Some(Present(
                Self {
                    product: self.product.clone(),
                    stamp,
                    instance,
                    entry,
                },
                version,
            ))
        };
        inspect().unwrap_or(Uncertain)
    }

    pub fn save(&self, db: &Database, app: &InstalledApp) -> rusqlite::Result<()> {
        if app.install_method != "rpm"
            || app.install_path != self.entry
            || !app.asset_sha256.is_empty()
            || app.uninstall_command.is_some()
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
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

    pub(super) fn exact_launch_entry(&self, reader: ExternalEvidenceReader) -> Option<&str> {
        let InventoryObservation::Present(current, _) = self.observe(reader) else {
            return None;
        };
        (!self.entry.is_empty() && &current == self).then_some(self.entry.as_str())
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
