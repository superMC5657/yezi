//! A preview is a session-only capability. SQLite holds a generation, never its secret.
use super::{
    blocking_io::{FileAccess, FileContext},
    leftovers::{History, Outcome},
    InstallerHost,
};
use crate::AppResult;
use rusqlite::params;
use std::{collections::HashMap, sync::Mutex, time::Instant};
use yezi_db::lifecycle::Installation;
use yezi_model::models::InstalledApp;

const STALE: &str = "安装记录或预览已改变，请重新确认";
/// A confirmation dialog may stay open while the user reads it.
const TTL: u64 = 1800;

pub(super) fn random_id() -> Result<String, String> {
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(hex::encode(bytes))
}

struct Preview {
    issued: Instant,
    app: InstalledApp,
    instance: Installation,
    purge: bool,
    binding: String,
}

#[derive(Default)]
pub(super) struct Reviews(Mutex<HashMap<String, Preview>>);

pub(super) struct PreviewSpec {
    pub purge: bool,
    pub package: Option<String>,
    pub uninstaller: Option<String>,
    pub binding: String,
}

impl Reviews {
    pub(super) fn revoke_app(&self, id: &str) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|_, p| p.app.app_id != id);
    }
    pub(super) fn revoke(&self, token: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(token)
            .is_some()
    }

    pub(super) fn begin(
        &self,
        state: &dyn InstallerHost,
        app: &InstalledApp,
        mut instance: Installation,
        spec: PreviewSpec,
    ) -> AppResult<Outcome> {
        let PreviewSpec {
            purge,
            package,
            uninstaller,
            binding,
        } = spec;
        let token = random_id()?;
        state.db()?.advance_preview(&instance)?;
        instance.preview_epoch += 1;
        let mut all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        all.retain(|_, p| p.app.app_id != app.app_id && p.issued.elapsed().as_secs() < TTL);
        if all.len() >= 128 {
            return Err("未完成的确认过多，请先关闭其他窗口".into());
        }
        let external_single_file =
            super::tools::external_file(app, &instance) && instance.removal_grant.is_some();
        all.insert(
            token.clone(),
            Preview {
                issued: Instant::now(),
                app: app.clone(),
                instance,
                purge,
                binding,
            },
        );
        Ok(Outcome::Confirm {
            token,
            app_id: app.app_id.clone(),
            name: app.app_name.clone(),
            version: app.version.clone(),
            source: app.install_method.clone(),
            external_single_file,
            target: app.install_path.clone(),
            package,
            uninstaller,
            purge,
        })
    }

    pub(super) fn claim(
        &self,
        state: &dyn InstallerHost,
        token: &str,
        app: &InstalledApp,
        instance: &Installation,
        purge: bool,
        binding: &str,
    ) -> AppResult<Operation> {
        let p = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(token)
            .ok_or(STALE)?;
        if p.issued.elapsed().as_secs() >= TTL
            || !same_target(&p.app, app)
            || &p.instance != instance
            || p.purge != purge
            || p.binding != binding
        {
            return Err(STALE.into());
        }
        let id = random_id()?;
        let db = state.db()?;
        let receipt:Option<String>=db.query_scalar_opt("SELECT receipt FROM installer_evidence JOIN receipt_bindings USING(app_id) JOIN installation_instances USING(app_id,installation_id,generation) WHERE app_id=?1 AND installed_at=?2 AND path=?3",params![app.app_id,app.installed_at,app.install_path])?;
        let snapshot = serde_json::to_string(&(
            app,
            &receipt,
            instance
                .removal_grant
                .as_ref()
                .or(instance.file_proof.as_ref()),
        ))
        .map_err(|e| e.to_string())?;
        let record = History {
            id: id.clone(),
            app_id: app.app_id.clone(),
            name: app.app_name.clone(),
            created: yezi_model::now_secs(),
            target: app.install_path.clone(),
            backup: None,
            status: "pending".into(),
            digest: None,
            installation_id: Some(instance.installation_id.clone()),
            version: Some(app.version.clone()),
            previous_version: None,
            action: None,
            size_bytes: None,
            can_restore: false,
            can_rescan: false,
            can_delete: false,
        };
        let detail = serde_json::to_string(&record).map_err(|e| e.to_string())?;
        db.durable(||{
            db.advance_preview(instance)?;
            db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status) VALUES(?1,?2,?3,?4,'uninstall',?5,'pending')",
                params![id,app.app_id,instance.installation_id,instance.generation,snapshot])?;
            db.save_uninstall_history(&id,"operation",&detail)
        })?;
        Ok(Operation {
            record,
            instance: instance.clone(),
            receipt,
        })
    }
}

/// Background inventory refreshes names, icons and detected versions. Only a
/// change to what would be removed, or how, invalidates a confirmation.
fn same_target(a: &InstalledApp, b: &InstalledApp) -> bool {
    (
        &a.app_id,
        &a.install_path,
        &a.install_method,
        &a.install_scope,
        a.installed_at,
        &a.uninstall_command,
    ) == (
        &b.app_id,
        &b.install_path,
        &b.install_method,
        &b.install_scope,
        b.installed_at,
        &b.uninstall_command,
    )
}

pub(super) struct Operation {
    pub(super) record: History,
    instance: Installation,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) receipt: Option<String>,
}

impl Operation {
    #[cfg(target_os = "macos")]
    pub(super) async fn remove_bundle(
        &mut self,
        state: &dyn InstallerHost,
        app: &InstalledApp,
    ) -> AppResult<()> {
        let expected = self.instance.file_proof.clone().ok_or("缺少原始包证明")?;
        self.save(state)?;
        let app = app.clone();
        super::run_blocking(move || super::bundle::remove(&app, &expected)).await?
    }

    /// Deletes the listed files outright; nothing is kept in a private store.
    pub(super) async fn remove(
        &mut self,
        state: &dyn InstallerHost,
        files: super::protected::Files,
    ) -> AppResult<()> {
        let (size, files) = super::run_blocking(move || {
            let size = files.entries.keys().try_fold(0u64, |total, rel| {
                total.checked_add(files.root.join(rel).metadata().ok()?.len())
            });
            (size, files)
        })
        .await?;
        self.record.size_bytes = size;
        self.save(state)?;
        let app_id = self.record.app_id.clone();
        let directory = self.instance.layout == "directory"
            || files
                .entries
                .contains_key(std::path::Path::new(super::portable::YEZI_MANIFEST_FILE));
        super::run_blocking(move || {
            if directory {
                super::protected::check_directory_owner(&files.root, &app_id)?;
            }
            files.remove()
        })
        .await?
    }

    fn save(&self, state: &dyn InstallerHost) -> AppResult<()> {
        let detail = serde_json::to_string(&self.record).map_err(|e| e.to_string())?;
        let db = state.db()?;
        db.durable(|| db.save_uninstall_history(&self.record.id, "operation", &detail))?;
        Ok(())
    }

    pub(super) async fn finish(
        &mut self,
        state: &dyn InstallerHost,
        status: &str,
        remove: bool,
    ) -> AppResult<()> {
        #[cfg(any(windows, test))]
        let guard = super::coordination::current_guard().ok_or("缺少卸载锁")?;
        self.record.status = status.into();
        let detail = serde_json::to_string(&self.record).map_err(|e| e.to_string())?;
        let access = FileContext::capture(state)?;
        let app_id = self.record.app_id.clone();
        let operation_id = self.record.id.clone();
        let instance = self.instance.clone();
        let status = status.to_owned();
        super::run_blocking(move || {
            #[cfg(any(windows, test))]
            let stamp = guard.app_revision(&app_id)?;
            let db = access.file_db()?;
            db.durable(|| {
                if remove {
                    let current = db.installation(&app_id)?;
                    if current.installation_id != instance.installation_id
                        || current.generation != instance.generation
                    {
                        return Err(rusqlite::Error::QueryReturnedNoRows);
                    }
                    db.remove_installed_app(&app_id)?;
                    #[cfg(any(windows, test))]
                    if db.exec_write(
                        "UPDATE lifecycle_operations SET removed_revision=?1,resource_stamp=?2 WHERE id=?3 AND status='pending'",
                        params![db.installation_revision(&app_id)?, stamp, operation_id],
                    )? != 1
                    {
                        return Err(rusqlite::Error::QueryReturnedNoRows);
                    }
                }
                db.exec_write(
                    "UPDATE lifecycle_operations SET status=?1 WHERE id=?2 AND status='pending'",
                    params![status, operation_id],
                )?;
                db.save_uninstall_history(&operation_id, "operation", &detail)
            })?;
            Ok(())
        }).await?
    }
}

/// A crash after uninstall and before the first scan must not replace the
/// original receipt with discovery of a later installation of the same name.
#[cfg(any(windows, all(test, target_os = "linux")))]
pub(super) fn removed_evidence(
    state: &dyn InstallerHost,
    row: &History,
    stamp: &str,
) -> AppResult<Vec<(String, String)>> {
    let db = state.db()?;
    let raw: String = db
        .query_scalar_opt(
            "SELECT snapshot FROM lifecycle_operations
        WHERE id=?1 AND app_id=?2 AND installation_id=?3 AND kind='uninstall'
          AND status='removed' AND removed_revision=?4 AND resource_stamp=?5",
            params![
                row.id,
                row.app_id,
                row.installation_id,
                db.installation_revision(&row.app_id)?,
                stamp
            ],
        )?
        .ok_or("安装记录已变化，无法恢复扫描")?;
    let (app, receipt, _): (InstalledApp, Option<String>, Option<String>) =
        serde_json::from_str(&raw)?;
    if app.app_id != row.app_id
        || app.install_path != row.target
        || app.app_name != row.name
        || row.version.as_ref() != Some(&app.version)
        || db.get_managed_record(&row.app_id)?.is_some()
    {
        return Err("卸载快照不一致，无法恢复扫描".into());
    }
    Ok(receipt
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default())
}

/// A parked program is data, not disposable staging. Persist its destination
/// before moving the old object, and make the receipt final only together
/// with the installation it belongs to. Uncertain entries stay read-only.
#[derive(Clone, Default)]
pub(super) struct Previous {
    intent: Option<std::sync::Arc<PreviousIntent>>,
    #[cfg(test)]
    fixture: bool,
    pub(super) publication: Option<super::publication::Publication>,
}
struct PreviousIntent {
    db: std::sync::Arc<Mutex<yezi_db::Database>>,
    row: History,
    instance: Installation,
}
impl Previous {
    pub(super) fn new(
        state: &dyn InstallerHost,
        existing: Option<&InstalledApp>,
    ) -> AppResult<Self> {
        let Some(app) = existing else {
            return Ok(Self::default());
        };
        let instance = state.db()?.installation(&app.app_id)?;
        let row = History {
            id: random_id()?,
            app_id: app.app_id.clone(),
            name: app.app_name.clone(),
            created: yezi_model::now_secs(),
            target: app.install_path.clone(),
            backup: None,
            status: "needs_review".into(),
            digest: None,
            installation_id: Some(instance.installation_id.clone()),
            version: Some(app.version.clone()),
            previous_version: None,
            action: None,
            size_bytes: None,
            can_restore: false,
            can_rescan: false,
            can_delete: false,
        };
        Ok(Self {
            intent: Some(std::sync::Arc::new(PreviousIntent {
                db: state.history_db().ok_or("缺少恢复数据库")?,
                row,
                instance,
            })),
            ..Self::default()
        })
    }

    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        Self {
            fixture: true,
            ..Self::default()
        }
    }

    pub(super) fn for_publication(
        state: &dyn InstallerHost,
        app_id: &str,
        existing: Option<&InstalledApp>,
        revision: i64,
        replaces_instance: bool,
        shortcut: Option<(std::path::PathBuf, String)>,
    ) -> AppResult<Self> {
        let mut previous = Self::new(state, existing)?;
        previous.publication = Some(super::publication::Publication::new(
            state,
            app_id,
            revision,
            replaces_instance,
            shortcut,
        )?);
        Ok(previous)
    }

    pub(super) fn prepare_switch(
        &self,
        kind: super::publication::Object,
        target: &std::path::Path,
        staged: &std::path::Path,
        backup: Option<&std::path::Path>,
        program: &std::path::Path,
    ) -> AppResult<()> {
        let Some(publication) = &self.publication else {
            return match backup {
                Some(path) => self.prepare(path).map_err(Into::into),
                None => Ok(()),
            };
        };
        let proven = super::publication::Proven {
            kind,
            target,
            new: kind.prepare(staged)?,
            backup: backup
                .map(|path| {
                    let old = self.intent.as_ref().ok_or("缺少原安装及恢复凭据")?;
                    Ok::<_, crate::AppError>((path, kind.proof(target)?, old.row.id.clone()))
                })
                .transpose()?,
            shortcut: publication.shortcut_for(program),
        };
        publication.begin(proven, |db| {
            if let Some(path) = backup {
                self.prepare_in(db, path)?;
            }
            Ok(())
        })
    }

    pub(super) fn prepare(&self, path: &std::path::Path) -> Result<(), String> {
        let Some(intent) = &self.intent else {
            #[cfg(test)]
            if self.fixture {
                return Ok(());
            }
            return Err("缺少原安装及恢复凭据".into());
        };
        let db = intent.db.lock().map_err(|_| "恢复数据库不可用")?;
        db.durable(|| self.prepare_in(&db, path))
            .map_err(|e| format!("无法保全恢复记录，未替换：{e}"))
    }

    fn prepare_in(&self, db: &yezi_db::Database, path: &std::path::Path) -> rusqlite::Result<()> {
        let intent = self.intent.as_ref().ok_or(rusqlite::Error::InvalidQuery)?;
        let mut row = intent.row.clone();
        row.backup = Some(path.to_str().ok_or(rusqlite::Error::InvalidQuery)?.into());
        let raw = serde_json::to_string(&row).map_err(|_| rusqlite::Error::InvalidQuery)?;
        if db.installation(&row.app_id)? != intent.instance {
            return Err(rusqlite::Error::InvalidQuery);
        }
        db.exec_write(
            "INSERT INTO uninstall_history VALUES(?1,'previous',?2,unixepoch())",
            params![row.id, raw],
        )?;
        Ok(())
    }
    pub(super) fn finish(
        &self,
        db: &yezi_db::Database,
        path: &std::path::Path,
    ) -> rusqlite::Result<()> {
        let intent = self.intent.as_ref().ok_or(rusqlite::Error::InvalidQuery)?;
        let mut row = intent.row.clone();
        row.backup = Some(path.to_str().ok_or(rusqlite::Error::InvalidQuery)?.into());
        let json =
            |r: &History| serde_json::to_string(r).map_err(|_| rusqlite::Error::InvalidQuery);
        let pending = json(&row)?;
        row.status = "available".into();
        if db.exec_write(
            "UPDATE uninstall_history SET detail=?1 WHERE id=?2 AND kind='previous' AND detail=?3",
            params![json(&row)?, row.id, pending],
        )? != 1
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }
}
