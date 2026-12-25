//! One history row per finished install or update. The engine writes it where
//! every install path returns, and startup recovery writes it when it commits
//! an installation that outlived the previous process.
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

    /// Call after the installation is committed: a history row that cannot be
    /// written is logged and never turns a finished install into a failure.
    ///
    /// `requested_update` separates updating to a build that carries the same
    /// version label from installing that version again.
    pub fn record(&self, db: &Database, installed: &InstalledApp, requested_update: bool) {
        if let Err(err) = self.write(db, installed, requested_update) {
            log::warn!("安装记录未能写入历史：{err}");
        }
    }

    fn write(
        &self,
        db: &Database,
        installed: &InstalledApp,
        requested_update: bool,
    ) -> AppResult<()> {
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
        // An external installer already owns a row for this run.
        if external_check::describe(
            db,
            installed,
            self.revision,
            action,
            previous_version.as_deref(),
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
