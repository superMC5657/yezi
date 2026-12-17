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
