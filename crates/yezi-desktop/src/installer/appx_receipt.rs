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
        let current = appx_native::current(family)?;
        // Generic program candidate resolution deduplicates paths; two distinct
        // registrations must never become one even if their entry paths coincide.
        (current.len() <= 1).then(|| current.into_iter().map(|r| r.entry).collect())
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

pub(super) const IMPORTED: &str = "appx_observed";

pub(super) const CHOICE_PREFIX: &str = "appx-choice:";

pub(super) fn chosen_release(
    row: &yezi_model::models::InstalledApp,
    revision: i64,
    detail: &yezi_model::models::AppDetail,
    asset: &yezi_model::models::ReleaseAsset,
) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    (row.install_method == IMPORTED
        && detail.is_stale != Some(true)
        && super::capabilities::is_windows_app_package(std::path::Path::new(&asset.name)))
    .then_some(())?;
    let source = super::download::source_token(&detail.core.latest_version, asset)?;
    let fields = serde_json::to_vec(&(
        &row.app_id,
        revision,
        &row.version,
        &row.install_path,
        source,
        &asset.sha256,
    ))
    .ok()?;
    Some(Sha256::digest(fields).into())
}

pub(super) fn is_installed(app: &yezi_model::models::InstalledApp) -> bool {
    app.install_method == IMPORTED
        || super::capabilities::is_windows_app_package(std::path::Path::new(&app.asset_name))
}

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
#[derive(Serialize, Deserialize)]
pub(super) struct Binding {
    pub expected: ExpectedProduct,
    pub full: String,
    path: String,
    sha: String,
    asset: String,
}
impl Binding {
    pub fn load(db: &yezi_db::Database, app: &yezi_model::models::InstalledApp) -> Option<Self> {
        let raw:String=db.query_scalar_opt("SELECT o.snapshot FROM installation_instances i JOIN lifecycle_operations o USING(app_id,installation_id,generation)
            WHERE i.app_id=?1 AND ((?2=0 AND o.kind='appx_deploy' AND o.status='appx_done') OR (?2=1 AND o.kind='appx_observation' AND o.status='observed')) ORDER BY o.rowid DESC LIMIT 1",rusqlite::params![app.app_id,app.install_method==IMPORTED]).ok()??;
        let b: Self = serde_json::from_str(&raw).ok()?;
        if b.path != app.install_path || b.sha != app.asset_sha256 || b.asset != app.asset_name {
            return None;
        }
        b.aumid()?;
        Some(b)
    }
    #[cfg(any(windows, feature = "deb-fixture"))]
    pub fn is_current(&self, program: &Program) -> bool {
        self.expected.matches(&program.identity)
            && self.aumid().as_deref() == Some(program.identity.component.as_str())
            && program.native_stamp.as_deref() == Some(self.full.as_str())
            && program.entry == std::path::Path::new(&self.path)
    }
    pub fn aumid(&self) -> Option<String> {
        let allowed = Intent::read(&self.expected)?;
        let mut matches = allowed.members.into_iter().filter(|(n, _)| n == &self.full);
        let (_, id) = matches.next()?;
        matches.next().is_none().then_some(id)
    }
}

#[cfg(any(windows, test, feature = "deb-fixture"))]
impl Binding {
    #[cfg(any(windows, feature = "deb-fixture"))]
    pub fn observe(
        &self,
        reader: super::engine::ExternalEvidenceReader,
    ) -> Option<Option<Program>> {
        let entries = (reader.candidates)(&self.expected)?;
        match entries.as_slice() {
            [] => Some(None),
            [entry] => super::engine::program_evidence(entry, reader).map(Some),
            _ => None,
        }
    }

    // Only a unique trusted current-user registration may reach this conversion.
    // A family or a display name alone does not identify the original application.
    pub fn external_successor(
        &self,
        app: &yezi_model::models::InstalledApp,
        current: &Program,
    ) -> Option<(yezi_model::models::InstalledApp, Self)> {
        let id = self.aumid()?;
        let version = current.version.as_deref()?;
        let parse = |s: &str| -> Option<[u16; 4]> {
            s.split('.')
                .map(str::parse::<u16>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?
                .try_into()
                .ok()
        };
        let full = current.native_stamp.as_deref()?;
        if !self.expected.matches(&current.identity)
            || id != current.identity.component
            || full == self.full
            || parse(version)? <= parse(&app.version)?
            || !current.entry.is_absolute()
        {
            return None;
        }
        let mut row = app.clone();
        row.install_method = IMPORTED.into();
        row.install_scope = Some(yezi_model::models::InstallScope::SystemInstaller);
        row.version_source = yezi_model::models::VersionSource::Probed;
        row.version = version.into();
        row.install_path = current.entry.to_str()?.into();
        row.asset_name.clear();
        row.asset_sha256.clear();
        row.uninstall_command = None;
        let mut expected = self.expected.clone();
        expected.native_stamp = Some(format!(
            "appx.v1:{}",
            serde_json::to_string(&Intent {
                members: vec![(full.into(), id)]
            })
            .ok()?
        ));
        let binding = Self {
            expected,
            full: full.into(),
            path: row.install_path.clone(),
            sha: String::new(),
            asset: String::new(),
        };
        Some((row, binding))
    }

    pub fn save_observed(
        &self,
        db: &yezi_db::Database,
        app: &yezi_model::models::InstalledApp,
    ) -> rusqlite::Result<()> {
        if app.install_method != IMPORTED
            || app.install_path != self.path
            || !app.asset_name.is_empty()
            || !app.asset_sha256.is_empty()
            || app.uninstall_command.is_some()
            || self.aumid().is_none()
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let raw = serde_json::to_string(self).map_err(|_| rusqlite::Error::InvalidQuery)?;
        let n = db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,status,snapshot)
            SELECT 'appx-observed-'||i.installation_id||'-'||i.generation,i.app_id,i.installation_id,i.generation,'appx_observation','observed',?2
            FROM installation_instances i WHERE i.app_id=?1 AND i.removal_grant IS NULL", rusqlite::params![app.app_id,raw])?;
        if n != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        db.remove_update_result(&app.app_id)?;
        Ok(())
    }
}

#[test]
fn external_package_successor_rotates_generation_without_inheriting_release_sha_or_rights() {
    use super::external_identity::ProductIdentity;
    use yezi_model::models::{InstallScope, InstalledApp, VersionSource};
    let dir = tempfile::tempdir().unwrap();
    let entry = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("v2")
        .join("Start.exe");
    let old = InstalledApp {
        app_id: "acme/fixture".into(),
        app_name: "fixture".into(),
        version: "1.0.0.0".into(),
        version_source: VersionSource::Auto,
        installed_at: 0,
        install_scope: Some(InstallScope::SystemInstaller),
        install_method: "setup_exe".into(),
        install_path: dir
            .path()
            .join("v1")
            .join("Start.exe")
            .to_string_lossy()
            .into_owned(),
        asset_name: "release.msix".into(),
        asset_sha256: "old-release-hash".into(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    };
    let aumid = "Fixture_Family!Main";
    let binding = Binding {
        expected: ExpectedProduct {
            product: "appx:Fixture_Family".into(),
            publisher: "CN=Author".into(),
            native_stamp: Some(format!(
                "appx.v1:{}",
                serde_json::json!({"members":[["Fixture_v1",aumid]]})
            )),
            msi_related: vec![],
            msi_code: None,
        },
        full: "Fixture_v1".into(),
        path: old.install_path.clone(),
        sha: old.asset_sha256.clone(),
        asset: old.asset_name.clone(),
    };
    let mut program = Program {
        native_stamp: Some("Fixture_v2".into()),
        entry,
        sha256: "observed-exe".into(),
        identity: ProductIdentity {
            product: "appx:Fixture_Family".into(),
            publisher: "CN=Other".into(),
            component: aumid.into(),
        },
        version: Some("2.0.0.0".into()),
        rpm_instance: None,
        msi_registration: None,
    };
    assert!(binding.external_successor(&old, &program).is_none());
    program.identity.publisher = "CN=Author".into();
    program.identity.component = "Fixture_Family!Other".into();
    assert!(binding.external_successor(&old, &program).is_none());
    program.identity.component = aumid.into();
    program.identity.product = "appx:Foreign".into();
    assert!(binding.external_successor(&old, &program).is_none());
    program.identity.product = binding.expected.product.clone();
    let (new, proof) = binding.external_successor(&old, &program).unwrap();
    let db_path = dir.path().join("inventory.sqlite");
    let db = yezi_db::Database::open(&db_path).unwrap();
    db.save_installed_app(&old).unwrap();
    let prior = db.installation(&old.app_id).unwrap();
    db.in_write_scope(|| {
        db.save_installed_app(&new)?;
        proof.save_observed(&db, &new)
    })
    .unwrap();
    drop(db);
    let db = yezi_db::Database::open(&db_path).unwrap();
    let active = db.installation(&new.app_id).unwrap();
    assert!(active.generation > prior.generation && active.removal_grant.is_none());
    let saved = db.get_managed_record(&new.app_id).unwrap().unwrap();
    assert!(
        is_installed(&saved)
            && saved.asset_sha256.is_empty()
            && saved.asset_name.is_empty()
            && saved.uninstall_command.is_none()
    );
    assert_eq!(saved.version, "2.0.0.0");
    let recovered = Binding::load(&db, &saved).unwrap();
    assert_eq!(recovered.full, "Fixture_v2");
    assert_eq!(recovered.aumid().as_deref(), Some(aumid));
    assert!(Binding::load(&db, &old).is_none());
    assert!(recovered.external_successor(&saved, &program).is_none());
}
