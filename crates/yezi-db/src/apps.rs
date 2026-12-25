use super::{clean, Database};
use rusqlite::{params, Result};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;
use yezi_model::models::{InstallScope, InstalledApp, VersionSource};

#[derive(Default, Clone)]
pub(crate) struct Inventory {
    revision: Cell<u64>,
    // Transaction rollback snapshots share the set until a mutation changes it.
    missing: RefCell<Arc<HashSet<String>>>,
}

impl Inventory {
    pub(super) fn restore(&self, snapshot: &Self) {
        self.revision.set(snapshot.revision.get());
        self.missing.replace(snapshot.missing.borrow().clone());
    }

    fn changed(&self, id: &str) {
        let mut missing = self.missing.borrow_mut();
        if missing.contains(id) {
            Arc::make_mut(&mut missing).remove(id);
        }
        self.revision.set(self.revision.get().wrapping_add(1));
    }
}

const INSTALLED_COLS: &str =
    "app_id, app_name, version, version_source, installed_at, install_method, \
    install_scope, install_path, asset_name, asset_sha256, uninstall_command";

fn row_to_installed(row: &rusqlite::Row<'_>) -> Result<InstalledApp> {
    let version_source_raw: String = row.get(3)?;
    let install_scope_raw: String = row.get(6)?;
    Ok(InstalledApp {
        app_id: row.get(0)?,
        app_name: row.get(1)?,
        version: row.get(2)?,
        version_source: VersionSource::from_db(&version_source_raw),
        installed_at: row.get(4)?,
        install_method: row.get(5)?,
        install_scope: InstallScope::from_db(&install_scope_raw),
        install_path: row.get(7)?,
        asset_name: row.get(8)?,
        asset_sha256: row.get(9)?,
        uninstall_command: row.get(10)?,
        icon: None,
        icon_bg: None,
    })
}

impl Database {
    pub fn inventory_revision(&self) -> u64 {
        self.inventory.revision.get()
    }

    /// 扫描只更新本连接视图。无法确认的项目保留前次结论。
    pub fn publish_inventory(&self, missing: &[String], uncertain: &[String]) {
        let mut hidden = self.inventory.missing.borrow_mut();
        let mut next: HashSet<_> = missing.iter().cloned().collect();
        next.extend(uncertain.iter().filter(|id| hidden.contains(*id)).cloned());
        if **hidden != next {
            *hidden = Arc::new(next);
            self.inventory
                .revision
                .set(self.inventory_revision().wrapping_add(1));
        }
    }

    pub fn get_installed_apps(&self) -> Result<Vec<InstalledApp>> {
        let mut apps = self.get_managed_records()?;
        let hidden = self.inventory.missing.borrow();
        apps.retain(|app| !hidden.contains(&app.app_id));
        Ok(apps)
    }

    /// 自行更新的链接可能暂时消失。显式取消管理前，不能用另一个扫描来源顶替。
    pub fn reserved_import_ids(&self) -> Result<Vec<String>> {
        let hidden = self.inventory.missing.borrow();
        Ok(self
            .get_managed_records()?
            .into_iter()
            .filter(|app| app.is_self_managed() || !hidden.contains(&app.app_id))
            .map(|app| app.app_id)
            .collect())
    }

    /// 包括外部卸载后隐藏的记录，供重新盘点与管理记录的缓存维护使用。
    pub fn get_managed_records(&self) -> Result<Vec<InstalledApp>> {
        self.query_vec(
            &format!("SELECT {INSTALLED_COLS} FROM installed_apps ORDER BY installed_at DESC"),
            [],
            row_to_installed,
        )
    }

    /// 主键点查单个已安装应用。
    pub fn get_installed_app(&self, app_id: &str) -> Result<Option<InstalledApp>> {
        let id = clean(app_id);
        if self.inventory.missing.borrow().contains(id) {
            return Ok(None);
        }
        self.get_managed_record(id)
    }

    /// 原始管理记录不代表软件仍存在，不能用于启动、升级或卸载。
    pub fn get_managed_record(&self, app_id: &str) -> Result<Option<InstalledApp>> {
        let id = clean(app_id);
        if id.is_empty() {
            return Ok(None);
        }
        Ok(self
            .query_vec(
                &format!("SELECT {INSTALLED_COLS} FROM installed_apps WHERE app_id = ?1 LIMIT 1"),
                params![id],
                row_to_installed,
            )?
            .into_iter()
            .next())
    }

    /// 无来源目录且尚未绑定的外部导入。已有操作凭据或删除授权的记录不参与回填。
    pub fn unbound_import_paths(&self) -> Result<Vec<(String, String)>> {
        self.query_vec(
            "SELECT app_id, install_path FROM installed_apps JOIN installation_instances USING(app_id)
             WHERE shared_import_dir IS NULL AND install_method='system_import'
               AND install_scope='external_inplace' AND layout='unknown'
               AND file_proof IS NULL AND removal_grant IS NULL
               AND NOT EXISTS (SELECT 1 FROM receipt_bindings b WHERE b.app_id=installed_apps.app_id)
               AND NOT EXISTS (SELECT 1 FROM installer_evidence e WHERE e.app_id=installed_apps.app_id)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    /// 目录只约束原位操作的范围，不授予替换或删除任何文件的权限。
    pub fn record_shared_import_dir(&self, app_id: &str, dir: &str) -> Result<()> {
        self.exec_write(
            "UPDATE installed_apps SET shared_import_dir=?2 WHERE app_id=?1 AND shared_import_dir IS NULL
             AND NOT EXISTS (SELECT 1 FROM receipt_bindings b WHERE b.app_id=installed_apps.app_id)
             AND NOT EXISTS (SELECT 1 FROM installer_evidence e WHERE e.app_id=installed_apps.app_id)",
            rusqlite::params![app_id, dir],
        )?;
        Ok(())
    }

    /// 原地更新沿用导入时的共享目录。全新安装或没有来源信息的旧记录使用当前设置。
    pub fn shared_dir_for_install(&self, app_id: Option<&str>) -> Result<Option<String>> {
        if let Some(id) = app_id {
            let dir = self.query_scalar_opt::<String, _>(
                "SELECT shared_import_dir FROM installed_apps WHERE app_id=?1 AND shared_import_dir IS NOT NULL",
                [id],
            )?;
            if dir.is_some() {
                return Ok(dir);
            }
        }
        self.get_setting("shared_dir")
    }

    pub fn save_installed_app(&self, app: &InstalledApp) -> Result<()> {
        let version_source = app.version_source.as_str();
        self.exec_write(
            r#"
            INSERT INTO installed_apps (app_id, app_name, version, version_source, installed_at, install_method, install_scope, install_path, asset_name, asset_sha256, uninstall_command)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(app_id) DO UPDATE SET
                app_name = excluded.app_name,
                version = excluded.version,
                version_source = excluded.version_source,
                installed_at = excluded.installed_at,
                install_method = excluded.install_method,
                install_scope = excluded.install_scope,
                install_path = excluded.install_path,
                asset_name = excluded.asset_name,
                asset_sha256 = excluded.asset_sha256,
                uninstall_command = excluded.uninstall_command;
            "#,
            params![
                app.app_id,
                app.app_name,
                app.version,
                version_source,
                app.installed_at,
                app.install_method,
                app.install_scope.map(InstallScope::as_str).unwrap_or(""),
                app.install_path,
                app.asset_name,
                app.asset_sha256,
                app.uninstall_command,
            ],
        )?;
        self.inventory.changed(&app.app_id);
        Ok(())
    }

    pub fn remove_installed_app(&self, app_id: &str) -> Result<bool> {
        let rows = self.exec_write(
            "DELETE FROM installed_apps WHERE app_id = ?1",
            params![clean(app_id)],
        )?;
        if rows > 0 {
            self.inventory.changed(clean(app_id));
        }
        Ok(rows > 0)
    }
}

impl Database {
    pub fn save_uninstall_history(&self, id: &str, kind: &str, detail: &str) -> Result<()> {
        self.exec_write(
            "INSERT OR REPLACE INTO uninstall_history VALUES (?1,?2,?3,unixepoch())",
            params![id, kind, detail],
        )?;
        Ok(())
    }
    pub fn uninstall_history(&self) -> Result<Vec<String>> {
        self.query_vec(
            "SELECT detail FROM uninstall_history ORDER BY created DESC,rowid DESC",
            [],
            |r| r.get(0),
        )
    }
    pub fn uninstall_detail(&self, id: &str, kind: &str) -> Result<Option<String>> {
        self.query_scalar_opt(
            "SELECT detail FROM uninstall_history WHERE id=?1 AND kind=?2",
            params![id, kind],
        )
    }
}

#[cfg(test)]
mod inventory_snapshot_tests {
    use super::*;

    #[test]
    fn unrelated_write_keeps_inventory_allocation_and_rollback_restores_it() {
        let db = Database::open_in_memory().unwrap();
        db.publish_inventory(&["hidden".to_owned()], &[]);
        let original = Arc::clone(&db.inventory.missing.borrow());
        db.with_immediate_transaction(|| {
            db.exec_write("INSERT INTO user_settings VALUES ('pref','value')", [])?;
            assert!(Arc::ptr_eq(&original, &db.inventory.missing.borrow()));
            Ok(())
        })
        .unwrap();
        let result: Result<()> = db.with_immediate_transaction(|| {
            db.inventory.changed("hidden");
            assert!(!Arc::ptr_eq(&original, &db.inventory.missing.borrow()));
            Err(rusqlite::Error::InvalidQuery)
        });
        assert!(result.is_err());
        assert!(Arc::ptr_eq(&original, &db.inventory.missing.borrow()));
    }
}
