//! One history row per finished install or update. Publication records it in
//! the transaction that finishes the operation, including during recovery.
use super::{
    external_check,
    leftovers::{History, HistoryAction},
    review,
};
use crate::AppResult;
use yezi_db::Database;
use yezi_model::models::InstalledApp;

pub(super) const KIND: &str = "install";

/// The installation this run starts from, read while the app lock is held.
pub(super) struct Before {
    app: Option<InstalledApp>,
    revision: i64,
}

impl Before {
    pub fn new(app: Option<InstalledApp>, revision: i64) -> Self {
        Self { app, revision }
    }

    pub fn read(db: &Database, app_id: &str) -> AppResult<Self> {
        Ok(Self::new(
            db.get_installed_app(app_id)?,
            db.installation_revision(app_id)?,
        ))
    }

    /// Write last in the transaction so a rollback also discards the history
    /// row. An error writing history alone must not fail an installation.
    ///
    /// `requested_update` separates updating to a build that carries the same
    /// version label from installing that version again.
    pub fn record(&self, db: &Database, installed: &InstalledApp, requested_update: bool) {
        if let Err(err) = self.write(db, installed, requested_update) {
            log::warn!("安装记录未能写入历史：{err}");
        }
    }

    fn change(
        &self,
        installed: &InstalledApp,
        requested_update: bool,
    ) -> (HistoryAction, Option<String>) {
        let previous_version = self
            .app
            .as_ref()
            .map(|app| app.version.clone())
            .filter(|version| *version != installed.version);
        let action = if self.app.is_some() && (requested_update || previous_version.is_some()) {
            HistoryAction::Update
        } else {
            HistoryAction::Install
        };
        (action, previous_version)
    }

    /// The pending receipt is also the recovery checkpoint. Failure must
    /// roll back registration so that inventory can recheck it next time.
    pub fn complete_external(
        &self,
        db: &Database,
        installed: &InstalledApp,
    ) -> rusqlite::Result<()> {
        // A version change always means an update. A same-version run keeps
        // the action stored before handoff, not the intent of a later retry.
        let (action, previous) = self.change(installed, false);
        if !external_check::describe(
            db,
            installed,
            self.revision,
            action,
            previous.as_deref(),
            true,
        )? {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    fn write(
        &self,
        db: &Database,
        installed: &InstalledApp,
        requested_update: bool,
    ) -> AppResult<()> {
        let (action, previous_version) = self.change(installed, requested_update);
        // An external installer already owns a row for this run.
        if external_check::describe(
            db,
            installed,
            self.revision,
            action,
            previous_version.as_deref(),
            false,
        )? {
            return Ok(());
        }
        let row = History {
            id: review::random_id()?,
            app_id: installed.app_id.clone(),
            name: installed.app_name.clone(),
            created: yezi_model::now_secs(),
            target: installed.install_path.clone(),
            backup: None,
            status: "completed".into(),
            digest: None,
            installation_id: None,
            version: Some(installed.version.clone()),
            previous_version,
            action: Some(action),
            size_bytes: None,
            can_restore: false,
            can_delete: false,
            can_rescan: false,
        };
        db.save_uninstall_history(&row.id, KIND, &serde_json::to_string(&row)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::{leftovers::history, InstallerHost, TestInstallerHost};
    use yezi_model::models::VersionSource;

    fn app(version: &str) -> InstalledApp {
        InstalledApp {
            app_id: "demo/tool".into(),
            app_name: "Tool".into(),
            version: version.into(),
            version_source: VersionSource::Auto,
            installed_at: 1,
            install_method: "portable".into(),
            install_scope: None,
            install_path: "tools/tool.exe".into(),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        }
    }

    fn receipt(db: &Database, revision: i64, status: &str, target: &str) {
        let id = external_check::key("demo/tool", revision);
        let detail = serde_json::json!({
            "id": id, "app_id": "demo/tool", "name": "Tool", "created": 1,
            "target": target, "backup": null, "status": status, "version": "v2",
        });
        db.save_uninstall_history(&id, "external_install_check", &detail.to_string())
            .unwrap();
    }

    #[test]
    fn each_finished_run_is_labelled_by_what_it_replaced() {
        for (before, installed, requested_update, action, previous) in [
            (None, "2", false, HistoryAction::Install, None),
            (Some("1"), "2", true, HistoryAction::Update, Some("1")),
            // Installing another version over an existing one replaces it.
            (Some("1"), "2", false, HistoryAction::Update, Some("1")),
            (Some("2"), "2", true, HistoryAction::Update, None),
            (Some("2"), "2", false, HistoryAction::Install, None),
        ] {
            let host = TestInstallerHost::new(Database::open_in_memory().unwrap());
            Before::new(before.map(app), 0).record(
                &host.db().unwrap(),
                &app(installed),
                requested_update,
            );
            let rows = history(&host).unwrap();
            let [row] = rows.as_slice() else {
                panic!("{rows:?}")
            };
            assert_eq!(row.action, Some(action), "{before:?} {requested_update}");
            assert_eq!(row.previous_version.as_deref(), previous);
            assert_eq!(row.version.as_deref(), Some(installed));
            assert_eq!(
                (row.status.as_str(), row.target.as_str()),
                ("completed", "tools/tool.exe")
            );
            assert!(!row.can_restore && !row.can_delete && !row.can_rescan);
        }
    }

    #[test]
    fn an_activity_write_failure_does_not_abort_the_install_transaction() {
        let db = Database::open_in_memory().unwrap();
        db.exec_write(
            "CREATE TEMP TRIGGER refuse_activity BEFORE INSERT ON uninstall_history
             WHEN NEW.kind='install' BEGIN SELECT RAISE(ABORT,'history unavailable'); END",
            [],
        )
        .unwrap();
        let installed = app("1");
        db.in_write_scope(|| {
            crate::installer::managed::record_installed(&db, &installed)?;
            Before::new(None, 0).record(&db, &installed, false);
            Ok(())
        })
        .unwrap();
        let saved = db.get_managed_record(&installed.app_id).unwrap().unwrap();
        assert_eq!(saved.version, "1");
        assert!(db.uninstall_history().unwrap().is_empty());
    }

    #[test]
    fn same_version_recheck_uses_the_original_action_even_for_bound_programs() {
        for action in [
            Some(HistoryAction::Install),
            Some(HistoryAction::Update),
            None,
        ] {
            let host = TestInstallerHost::new(Database::open_in_memory().unwrap());
            let db = host.db().unwrap();
            receipt(&db, 4, "restart_required", "old.exe");
            db.exec_write(
                "UPDATE uninstall_history SET detail=json_set(detail,'$.installation_id','bound','$.action',json(?1))",
                [serde_json::to_string(&action).unwrap()],
            ).unwrap();
            Before::new(Some(app("2")), 4)
                .complete_external(&db, &app("2"))
                .unwrap();
            drop(db);
            let rows = history(&host).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(
                rows[0].action,
                Some(action.unwrap_or(HistoryAction::Install))
            );
            assert_eq!(rows[0].previous_version, None);
            assert_eq!(rows[0].target, "tools/tool.exe");
        }
    }

    #[test]
    fn a_completed_receipt_is_the_only_row_of_its_run() {
        let host = TestInstallerHost::new(Database::open_in_memory().unwrap());
        receipt(&host.db().unwrap(), 4, "completed", "");
        Before::new(Some(app("1")), 4).record(&host.db().unwrap(), &app("2"), true);
        let rows = history(&host).unwrap();
        let [row] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        assert_eq!(row.action, Some(HistoryAction::Update));
        assert_eq!(row.previous_version.as_deref(), Some("1"));
        assert_eq!(row.target, "tools/tool.exe");
        assert_eq!(row.version.as_deref(), Some("v2"));
    }

    #[test]
    fn an_earlier_failed_receipt_keeps_its_own_row() {
        let host = TestInstallerHost::new(Database::open_in_memory().unwrap());
        receipt(&host.db().unwrap(), 4, "failed", "");
        Before::new(None, 4).record(&host.db().unwrap(), &app("2"), false);
        let rows = history(&host).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].status.as_str(), rows[1].status.as_str()),
            ("completed", "failed")
        );
        assert!(rows
            .iter()
            .all(|r| r.action == Some(HistoryAction::Install)));
    }
}
