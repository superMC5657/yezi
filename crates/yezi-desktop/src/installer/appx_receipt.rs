//! Full names include version, CPU and resource identity. A bundle gives a
//! bounded list, never a guessed device choice; the current user's registration
//! supplies the one main member Windows actually deployed.
use super::{external_check::Program, external_identity::ExpectedProduct};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Intent {
    pub members: Vec<(String, String)>, // (OS-computed package full name, AUMID)
}
impl Intent {
    pub fn read(expected: &ExpectedProduct) -> Option<Self> {
        let stamp = expected.native_stamp.as_deref()?.strip_prefix("appx.v1:")?;
        if stamp.len() > 256 * 1024 {
            return None;
        }
        let intent: Self = serde_json::from_str(stamp).ok()?;
        (expected.product.starts_with("appx:")
            && !intent.members.is_empty()
            && intent.members.len() <= 128
            && intent.members.iter().all(|(name, id)| {
                !name.is_empty() && !id.is_empty() && name.len() <= 256 && id.len() <= 256
            }))
        .then_some(intent)
    }
    pub fn successor(&self, expected: &ExpectedProduct, before: &Program) -> bool {
        before.native_stamp.is_some()
            && expected.matches(&before.identity)
            && self
                .members
                .iter()
                .any(|(_, id)| id == &before.identity.component)
    }
    pub fn registered(&self, expected: &ExpectedProduct, after: &Program) -> bool {
        expected.matches(&after.identity)
            && after.version.as_ref().is_some_and(|s| !s.is_empty())
            && self.members.iter().any(|(name, id)| {
                after.native_stamp.as_ref() == Some(name) && id == &after.identity.component
            })
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::installer::{
        external_identity::{ProductIdentity, ProgramEvidence},
        platform::windows::{app_package, appx_native},
    };
    use std::path::{Path, PathBuf};
    pub(in crate::installer) fn archive(path: &Path) -> Option<ExpectedProduct> {
        let data = appx_native::inspect(path)?;
        let intent = Intent {
            members: data
                .members
                .into_iter()
                .map(|m| (m.full, m.aumid))
                .collect(),
        };
        let expected = ExpectedProduct {
            product: format!("appx:{}", data.family),
            publisher: data.publisher,
            msi_related: vec![],
            msi_code: None,
            native_stamp: Some(format!("appx.v1:{}", serde_json::to_string(&intent).ok()?)),
        };
        Intent::read(&expected)?;
        Some(expected)
    }
    pub(in crate::installer) fn candidates(expected: &ExpectedProduct) -> Option<Vec<PathBuf>> {
        Intent::read(expected)?;
        let family = expected.product.strip_prefix("appx:")?;
        Some(
            appx_native::current(family)?
                .into_iter()
                .map(|r| r.entry)
                .collect(),
        )
    }
    pub(in crate::installer) fn program(path: &Path) -> Option<ProgramEvidence> {
        let family = app_package::registered_family(path)?;
        let mut rows = appx_native::current(&family)?
            .into_iter()
            .filter(|r| r.entry == path);
        let row = rows.next()?;
        if rows.next().is_some() {
            return None;
        }
        Some(ProgramEvidence {
            msi_registration: None,
            rpm_instance: None,
            native_stamp: Some(row.full),
            identity: ProductIdentity {
                product: format!("appx:{}", row.family),
                publisher: row.publisher,
                component: row.aumid,
            },
            version: Some(row.version),
        })
    }
}
#[cfg(windows)]
pub(super) use native::{archive, candidates, program};

// Bound to the generation in the same SQLite transaction as the installation.
// A newer family member or old executable path cannot inherit activation.
pub(super) fn bind(
    db: &yezi_db::Database,
    app: &yezi_model::models::InstalledApp,
    revision: i64,
    full: Option<&str>,
) -> rusqlite::Result<()> {
    let Some(full) = full else { return Ok(()) };
    let key = super::external_check::key(&app.app_id, revision);
    let n=db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,status,snapshot)
        SELECT 'appx-deployed-'||h.id,i.app_id,i.installation_id,i.generation,'appx_deploy','appx_done',
        json_object('expected',json_extract(h.detail,'$.fresh_before.expected'),'full',?3,'path',?4,'sha',?5,'asset',?6)
        FROM installation_instances i JOIN uninstall_history h ON h.id=?1 AND h.kind='external_install_check'
        WHERE i.app_id=?2 AND json_extract(h.detail,'$.status')='completed' AND json_extract(h.detail,'$.app_id')=i.app_id
        AND json_extract(h.detail,'$.asset_sha256')=?5 AND json_extract(h.detail,'$.asset.name')=?6",
        rusqlite::params![key,app.app_id,full,app.install_path,app.asset_sha256,app.asset_name])?;
    if n != 1 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}
#[cfg(windows)]
#[derive(Deserialize)]
pub(super) struct Binding {
    pub expected: ExpectedProduct,
    pub full: String,
    path: String,
    sha: String,
    asset: String,
}
#[cfg(windows)]
impl Binding {
    pub fn load(db: &yezi_db::Database, app: &yezi_model::models::InstalledApp) -> Option<Self> {
        let raw:String=db.query_scalar_opt("SELECT o.snapshot FROM installation_instances i JOIN lifecycle_operations o USING(app_id,installation_id,generation)
            WHERE i.app_id=?1 AND o.kind='appx_deploy' AND o.status='appx_done' ORDER BY o.rowid DESC LIMIT 1",[&app.app_id]).ok()??;
        let b: Self = serde_json::from_str(&raw).ok()?;
        if b.path != app.install_path || b.sha != app.asset_sha256 || b.asset != app.asset_name {
            return None;
        }
        b.aumid()?;
        Some(b)
    }
    pub fn aumid(&self) -> Option<String> {
        let allowed = Intent::read(&self.expected)?;
        let mut matches = allowed.members.into_iter().filter(|(n, _)| n == &self.full);
        let (_, id) = matches.next()?;
        matches.next().is_none().then_some(id)
    }
}
