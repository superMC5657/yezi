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
    #[serde(default)]
    archive_observed: Option<bool>,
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
            archive_observed: None,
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
        db.durable(|| self.transition(&db, "deb_unattributed", Some(reason)))?;
        Ok(())
    }
    pub(super) fn observed(
        &mut self,
        state: &dyn InstallerHost,
        path: &str,
        proof: &str,
        archive_observed: bool,
    ) -> AppResult<()> {
        self.archive_observed = Some(archive_observed);
        self.observed = Some((path.to_owned(), proof.to_owned()));
        let db = state.db()?;
        db.durable(|| self.transition(&db, "deb_observed", Some("安装已完成，等待保存管理记录")))?;
        Ok(())
    }
    pub(in crate::installer) fn archive_observed(&self) -> bool {
        self.archive_observed.unwrap_or_else(|| {
            self.observed
                .as_ref()
                .is_some_and(|(_, r)| !r.ends_with("|unbound"))
        })
    }
    pub(in crate::installer) fn finish(&self, db: &Database) -> rusqlite::Result<()> {
        self.transition(db, "deb_done", None)?;
        let instance = db.installation(&self.app)?;
        db.exec_write("UPDATE lifecycle_operations SET installation_id=?2,generation=?3 WHERE id=?1 AND kind='deb_install' AND status='deb_done'",params![self.id,instance.installation_id,instance.generation])?;
        Ok(())
    }
}

/// Only paths which identify exactly one validated command are selectable by
/// the existing path picker; two distinct argv arrays at the same path need a
/// richer explicit choice, never an arbitrary tie break.
fn selectable(
    ident: &Identity,
    sys: &dyn super::Host,
    hints: &[String],
) -> Result<Vec<String>, String> {
    let mut counts = std::collections::BTreeMap::new();
    for (path, _) in ident.ranked_entries(sys, hints)? {
        *counts.entry(path).or_insert(0usize) += 1;
    }
    Ok(counts
        .into_iter()
        .filter_map(|(path, n)| (n == 1).then_some(path))
        .collect())
}
pub fn scanner_choices(
    state: &dyn InstallerHost,
    id: &str,
) -> AppResult<Option<yezi_scanner::AppMatchResult>> {
    use yezi_scanner::{
        AppMatchResult, ConfidenceTier, MatchReason, MatchedSourceCandidate, ScannedRawApp,
        SourceKind,
    };
    let Some((raw, phase)) = state.db()?.deb_entry_intent(id)? else {
        return Ok(None);
    };
    if !matches!(phase.as_str(), "deb_unattributed" | "deb_entry_selected") {
        return Ok(None);
    }
    let intent: Intent = serde_json::from_str(&raw)?;
    if intent.app != id
        || (phase != "deb_entry_selected"
            && state.db()?.installation_revision(id)? != intent.revision)
    {
        return Ok(None);
    }
    let ident = Identity::parse(&intent.package)?;
    let sys = super::host(state)?;
    if ident.state(&*sys)?.as_deref() != Some(&format!("{}|installed", ident.label())) {
        return Ok(None);
    }
    if phase == "deb_entry_selected" {
        let Some(app) = state.db()?.get_managed_record(id)? else {
            return Ok(None);
        };
        let old = logical_path(&*sys, &app.install_path)?;
        if ident.locate(&*sys, &[old]).as_deref() == Ok(app.install_path.as_str()) {
            return Ok(None);
        }
    }
    let mut rows = selectable(&ident, &*sys, &intent.hints)?
        .into_iter()
        .map(|path| MatchedSourceCandidate {
            local_version: ident.display_version(),
            scanned: ScannedRawApp {
                display_name: std::path::Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&intent.name)
                    .to_string(),
                display_version: ident.display_version(),
                install_location: Some(path.clone()),
                source_kind: Some(SourceKind::Desktop),
                package_name: Some(ident.id()),
                ..Default::default()
            },
            confidence: 0.75,
            confidence_tier: ConfidenceTier::Medium,
            resolved_executable_path: Some(path),
            match_reasons: vec![MatchReason::Executable],
        });
    let Some(first) = rows.next() else {
        return Ok(None);
    };
    let alternatives = rows.collect();
    let (owner, repo) = id.split_once('/').ok_or("无效的应用标识")?;
    let cat = state.get_catalog_item(id);
    Ok(Some(AppMatchResult {
        scanned: first.scanned,
        catalog_id: id.into(),
        name: intent.name,
        owner: owner.into(),
        repo: repo.into(),
        icon: cat.as_ref().map(|c| c.icon.clone()).unwrap_or_default(),
        icon_bg: cat.as_ref().map(|c| c.icon_bg.clone()).unwrap_or_default(),
        description: cat
            .as_ref()
            .map(|c| c.description.clone())
            .unwrap_or_default(),
        local_version: ident.display_version(),
        catalog_version: String::new(),
        confidence: first.confidence,
        confidence_tier: first.confidence_tier,
        resolved_executable_path: first.resolved_executable_path,
        match_reasons: first.match_reasons,
        alternative_sources: alternatives,
    }))
}
/// Prepared through the existing scanner dialog: select a package-owned executable.
/// The user's choice binds launch to this installation instance, never ownership
/// of the original archive or a right to remove it.
pub struct DebEntrySelection {
    intent: Intent,
    snapshot: String,
    phase: String,
}
impl DebEntrySelection {
    pub fn finish(&self, db: &Database) -> rusqlite::Result<()> {
        let current = db.installation(&self.intent.app)?;
        let changed=db.exec_write("UPDATE lifecycle_operations SET status='deb_entry_selected',installation_id=?4,generation=?5 WHERE id=?1 AND status=?2 AND snapshot=?3",params![self.intent.id,self.phase,self.snapshot,current.installation_id,current.generation])?;
        if changed != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }
}
pub fn prepare_entry_selection(
    state: &dyn InstallerHost,
    guard: &crate::installer::coordination::InstallLockGuard,
    app: &mut InstalledApp,
    selected_package: Option<&str>,
) -> AppResult<Option<(DebEntrySelection, String)>> {
    if app.install_method != "system_import" {
        return Ok(None);
    }
    let pending = state.db()?.deb_entry_intent(&app.app_id)?;
    let Some((snapshot, phase)) = pending else {
        return Ok(None);
    };
    match phase.as_str() {
        "deb_unattributed" => {}
        "deb_entry_selected" => {}
        "deb_partial" => return Err("软件包尚未完整配置，请先完成修复".into()),
        _ => return Err("上次安装仍待核对，请先刷新已安装列表".into()),
    }
    let intent: Intent = serde_json::from_str(&snapshot)?;
    if intent.app != app.app_id
        || (phase != "deb_entry_selected"
            && intent.revision != state.db()?.installation_revision(&app.app_id)?)
    {
        return Err("待选择的软件包安装实例已变化，请重新扫描".into());
    }
    let ident = Identity::parse(&intent.package)?;
    if selected_package.is_some_and(|p| !p.is_empty() && p != ident.id() && p != ident.name()) {
        return Err("所选扫描项不是等待核对的软件包".into());
    }
    guard.lock_package(&ident.id())?;
    let sys = super::host(state)?;
    if ident.state(&*sys)?.as_deref() != Some(&format!("{}|installed", ident.label())) {
        return Err("此 deb 安装实例已变化，请重新核对".into());
    }
    if phase == "deb_entry_selected" {
        // The DB query bound the earlier choice to the live generation. Keep
        // that choice until its actual entry goes away or ceases to be valid.
        let old = state
            .db()?
            .get_managed_record(&app.app_id)?
            .ok_or("旧入口记录已消失，请重新扫描")?;
        let previous = logical_path(&*sys, &old.install_path)?;
        if ident
            .locate(&*sys, std::slice::from_ref(&previous))
            .as_deref()
            == Ok(&old.install_path)
        {
            return Err("这个安装实例已有有效的所选入口".into());
        }
    }
    let logical = logical_path(&*sys, &app.install_path)?;
    // A path alone must not skip desktop Exec/argv validation or accept an
    // unrelated executable. Existing launch validation rechecks it on every use.
    let path = ident.locate(&*sys, std::slice::from_ref(&logical))?;
    if path != app.install_path
        || !selectable(&ident, &*sys, &intent.hints)?.contains(&path)
        || !ident.owns(&*sys, &path)?
    {
        return Err("所选路径不是这个软件包的有效入口".into());
    }
    app.install_method = "deb".into();
    app.install_scope = Some(InstallScope::SystemInstaller);
    app.version = ident.display_version();
    app.version_source = VersionSource::Auto;
    app.app_name = intent.name.clone();
    app.installed_at = intent.created;
    app.asset_name.clear();
    app.asset_sha256.clear();
    app.uninstall_command = None;
    Ok(Some((
        DebEntrySelection {
            intent,
            snapshot,
            phase,
        },
        format!("{}|choice|unbound", ident.label()),
    )))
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
            asset_name: if info.archive_observed() {
                info.asset.clone()
            } else {
                String::new()
            },
            asset_sha256: if info.archive_observed() {
                info.digest.clone()
            } else {
                String::new()
            },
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
