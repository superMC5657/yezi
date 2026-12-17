//! A database commit can fail after dpkg exits. Never infer ownership from a
//! version, never re-run dpkg on startup, and never hold SQLite across polkit.
use super::install::{logical_path, Identity};
use crate::{
    installer::{leftovers::History, managed, review, InstallerHost},
    AppResult,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use yezi_db::Database;
use yezi_model::models::{InstallScope, InstalledApp, VersionSource};

const BLOCKED: &str = "之前的 deb 安装仍待核对。请刷新已安装列表或使用原包管理器。";
#[derive(Clone, Serialize, Deserialize)]
pub(in crate::installer) struct Intent {
    id: String,
    app: String,
    name: String,
    package: String,
    asset: String,
    digest: String,
    release: String,
    revision: i64,
    created: i64,
    before: Option<String>,
    hints: Vec<String>,
    observed: Option<(String, String)>,
}
pub(in crate::installer) struct Target<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub asset: &'a str,
    pub release: &'a str,
    pub revision: i64,
}
impl Intent {
    pub(super) fn repair_digest(
        state: &dyn InstallerHost,
        target: &Target<'_>,
        digest: &str,
    ) -> AppResult<Option<(String, bool)>> {
        let db = state.db()?;
        let Some((raw, phase)) = db.deb_repair_intent(target.id)? else {
            return Ok(None);
        };
        let op: Self = serde_json::from_str(&raw)?;
        if op.revision != target.revision || op.digest != digest || op.app != target.id {
            return Err(BLOCKED.into());
        }
        Ok(Some((op.package, phase == "deb_partial")))
    }
    pub(super) fn begin(
        state: &dyn InstallerHost,
        t: &Target<'_>,
        package: &Identity,
        digest: &str,
        before: Option<String>,
        hints: &[String],
    ) -> AppResult<Self> {
        let db = state.db()?;
        let pending=db.query_scalar_opt::<String,_>("SELECT snapshot FROM lifecycle_operations WHERE app_id=?1 AND kind='deb_install' AND status IN ('deb_wait','deb_partial','deb_observed','deb_unattributed') LIMIT 1",[t.id])?;
        if let Some(raw) = pending {
            let prev: Self = serde_json::from_str(&raw)?;
            let state = db.query_scalar_opt::<String, _>(
                "SELECT status FROM lifecycle_operations WHERE id=?1",
                [&prev.id],
            )?;
            if matches!(state.as_deref(), Some("deb_partial" | "deb_unattributed"))
                && prev.revision == t.revision
                && prev.digest == digest
                && prev.package == package.label()
            {
                return Ok(prev);
            }
            return Err(BLOCKED.into());
        }
        let info = Self {
            id: review::random_id()?,
            app: t.id.into(),
            name: t.name.into(),
            package: package.label(),
            asset: t.asset.into(),
            digest: digest.into(),
            release: t.release.into(),
            revision: t.revision,
            created: yezi_model::now_secs(),
            before,
            hints: hints.to_vec(),
            observed: None,
        };
        let raw = serde_json::to_string(&info)?;
        db.durable(||{
            if db.installation_revision(t.id)?!=t.revision {return Err(rusqlite::Error::InvalidQuery);}
            let instance=db.query_scalar_opt::<String,_>("SELECT installation_id FROM installation_instances WHERE app_id=?1",[t.id])?.unwrap_or_else(||info.id.clone());
            db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,status,snapshot) VALUES (?1,?2,?3,?4,'deb_install','deb_wait',?5)",params![info.id,info.app,instance,t.revision,raw])?;
            info.history(&db,"正在等待软件包安装或复核")
        }).map_err(|_|"无法持久保存 deb 安装意图，尚未启动安装。可选择仅下载。")?;
        Ok(info)
    }
    fn history(&self, db: &Database, reason: &str) -> rusqlite::Result<()> {
        let row = History {
            id: self.id.clone(),
            app_id: self.app.clone(),
            name: self.name.clone(),
            created: self.created,
            target: reason.to_owned(),
            backup: None,
            status: "needs_review".into(),
            digest: None,
            installation_id: None,
            version: Some(self.release.clone()),
            size_bytes: None,
            can_restore: false,
            can_delete: false,
            can_rescan: false,
        };
        let raw = serde_json::to_string(&row).map_err(|_| rusqlite::Error::InvalidQuery)?;
        db.save_uninstall_history(&self.id, "operation", &raw)
    }
    fn transition(
        &self,
        db: &Database,
        status: &str,
        reason: Option<&str>,
    ) -> rusqlite::Result<()> {
        let json = serde_json::to_string(self).map_err(|_| rusqlite::Error::InvalidQuery)?;
        if db.exec_write("UPDATE lifecycle_operations SET status=?2,snapshot=?3 WHERE id=?1 AND app_id=?4 AND kind='deb_install' AND status IN ('deb_wait','deb_partial','deb_observed','deb_unattributed')",params![self.id,status,json,self.app])?!=1 {return Err(rusqlite::Error::InvalidQuery);}
        if let Some(s) = reason {
            self.history(db, s)?;
        } else {
            db.exec_write(
                "DELETE FROM uninstall_history WHERE id=?1 AND kind='operation'",
                [&self.id],
            )?;
        }
        Ok(())
    }
    pub(super) fn failed(
        &self,
        state: &dyn InstallerHost,
        after: Result<Option<String>, String>,
    ) -> AppResult<()> {
        let db = state.db()?;
        db.durable(|| match after.as_ref() {
            Ok(v)
                if v.as_deref().is_some_and(|s| {
                    s.rsplit_once('|').is_some_and(|(label, v)| {
                        label == self.package && super::install::partial(v)
                    })
                }) =>
            {
                self.transition(
                    &db,
                    "deb_partial",
                    Some("软件包部分安装，请补齐依赖后用同一安装包重试"),
                )
            }
            Ok(v) if v == &self.before => self.transition(&db, "deb_unchanged", None),
            _ => self.transition(&db, "deb_wait", Some("软件包状态已变或未知，请刷新核对")),
        })?;
        Ok(())
    }
    pub(super) fn needs_review(&self, state: &dyn InstallerHost, reason: &str) -> AppResult<()> {
        let db = state.db()?;
        db.durable(|| self.transition(&db, "deb_wait", Some(reason)))?;
        Ok(())
    }
    pub(super) fn observed(
        &mut self,
        state: &dyn InstallerHost,
        path: &str,
        proof: &str,
    ) -> AppResult<()> {
        self.observed = Some((path.to_owned(), proof.to_owned()));
        let db = state.db()?;
        db.durable(|| self.transition(&db, "deb_observed", Some("安装已完成，等待保存管理记录")))?;
        Ok(())
    }
    pub(in crate::installer) fn finish(&self, db: &Database) -> rusqlite::Result<()> {
        self.transition(db, "deb_done", None)?;
        let instance = db.installation(&self.app)?;
        db.exec_write("UPDATE lifecycle_operations SET installation_id=?2,generation=?3 WHERE id=?1 AND kind='deb_install' AND status='deb_done'",params![self.id,instance.installation_id,instance.generation])?;
        Ok(())
    }
}

fn row_write(result: rusqlite::Result<()>) -> rusqlite::Result<()> {
    // A failed row constraint or changed instance rolls its own transaction
    // back; other rows and installed applications can still be read. Genuine
    // database errors (e.g. unreadable/corrupt storage) remain visible.
    match result {
        Err(rusqlite::Error::QueryReturnedNoRows | rusqlite::Error::InvalidQuery) => Ok(()),
        Err(rusqlite::Error::SqliteFailure(ref e, _))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Ok(())
        }
        result => result,
    }
}
pub(in crate::installer) fn reconcile(state: &dyn InstallerHost) -> AppResult<()> {
    // Empty in ordinary startup/refresh. No system queries in the common case.
    let rows = state.db()?.deb_pending_intents()?;
    for (id, app, raw, phase) in rows {
        let Ok(info) = serde_json::from_str::<Intent>(&raw) else {
            continue;
        };
        if id != info.id || app != info.app {
            continue;
        }
        let Ok(guard) = state.install_locks().try_acquire(&app) else {
            continue;
        };
        let Ok(ident) = Identity::parse(&info.package) else {
            continue;
        };
        if guard.lock_package(&ident.id()).is_err() {
            continue;
        }
        {
            let db = state.db()?;
            if db.installation_revision(&app)? != info.revision {
                row_write(db.durable(|| info.transition(&db, "deb_superseded", None)))?;
                continue;
            }
        }
        let Ok(sys) = super::host(state) else {
            continue;
        };
        let actual = ident.state(&*sys);
        let target = format!("{}|installed", ident.label());
        let Ok(actual) = actual else {
            continue;
        };
        if let Some((label, status)) = actual.as_deref().and_then(|s| s.rsplit_once('|')) {
            if label == info.package && super::install::partial(status) {
                if phase != "deb_partial" {
                    let db = state.db()?;
                    row_write(db.durable(|| {
                        info.transition(
                            &db,
                            "deb_partial",
                            Some("包管理器报告部分安装，请补齐依赖后用原摘要安装包重试"),
                        )
                    }))?;
                }
                continue;
            }
        }
        if actual == info.before && actual.as_deref() != Some(&target) && phase == "deb_wait" {
            let db = state.db()?;
            row_write(db.durable(|| info.transition(&db, "deb_unchanged", None)))?;
            continue;
        }
        if actual.as_deref() != Some(&target) {
            continue;
        }
        if info.observed.is_none() {
            if phase != "deb_unattributed" && phase != "deb_partial" {
                let msg = match ident.locate(&*sys, &info.hints) {
                    Ok(_) => "系统显示已配置，但未见证本次安装；核对或显式使用原包重装",
                    Err(_) => "系统包已配置，程序入口待核对；尚未授予移除权",
                };
                let db = state.db()?;
                row_write(db.durable(|| info.transition(&db, "deb_unattributed", Some(msg))))?;
            }
            continue;
        }
        let Ok(path) = ident.locate(&*sys, &info.hints) else {
            continue;
        };
        let Ok(live_receipt) =
            logical_path(&*sys, &path).and_then(|logical| ident.attest(&*sys, &logical))
        else {
            continue;
        };
        let receipt = if info
            .observed
            .as_ref()
            .is_some_and(|(_, r)| r.ends_with("|unbound"))
        {
            format!("{}|unbound", ident.label())
        } else {
            live_receipt
        };
        // A changed external package or an interrupted same-version reinstall
        // does not establish an exclusive new receipt. Only bind freshly
        // verified filesystem evidence matching the post-install observation.
        let verified = info.observed.as_ref() == Some(&(path.clone(), receipt.clone()));
        if !verified {
            continue;
        }
        let installed = InstalledApp {
            app_id: app.clone(),
            app_name: info.name.clone(),
            version: ident.display_version(),
            version_source: VersionSource::Auto,
            installed_at: info.created,
            install_method: "deb".into(),
            install_scope: Some(InstallScope::SystemInstaller),
            install_path: path,
            asset_name: info.asset.clone(),
            asset_sha256: info.digest.clone(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        };
        if guard.lock_installed(&installed).is_err() {
            continue;
        }
        let db = state.db()?;
        row_write(db.durable(|| {
            if db.installation_revision(&app)? != info.revision {
                return Err(rusqlite::Error::InvalidQuery);
            }
            if db.get_managed_record(&app)?.is_some() {
                managed::record_upgrade(&db, &installed)?;
            } else {
                managed::record_installed(&db, &installed)?;
            }
            managed::save_receipt(&db, &installed, &receipt)?;
            info.finish(&db)
        }))?;
    }
    Ok(())
}
