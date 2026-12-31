use crate::Database;
use rusqlite::{params, Result};

impl Database {
    /// Superseded attempts retain only their identity so a delayed cancel can
    /// never address a new file, even after process death.
    pub fn begin_apk_attempt(&self, app: &str, id: &str, task: &str) -> Result<bool> {
        self.with_immediate_transaction(|| {
            if self.exec_write(
                "INSERT INTO apk_downloads(app_id,attempt_id,task_json)
                 SELECT ?1,?2,?3 WHERE NOT EXISTS (
                     SELECT 1 FROM apk_installs JOIN apk_downloads USING(attempt_id)
                     WHERE app_id=?1 AND active=1
                 )
                 ON CONFLICT(attempt_id) DO NOTHING",
                [app, id, task],
            )? == 0
            {
                return Ok(false);
            }
            self.exec_write(
                "UPDATE apk_downloads SET task_json=NULL
                 WHERE app_id=?1 AND attempt_id<>?2 AND task_json IS NOT NULL",
                [app, id],
            )?;
            Ok(true)
        })
    }

    pub fn save_apk_attempt(&self, id: &str, task: &str) -> Result<bool> {
        self.exec_write(
            "UPDATE apk_downloads SET task_json=?2 WHERE attempt_id=?1 AND task_json IS NOT NULL",
            [id, task],
        )
        .map(|count| count == 1)
    }

    pub fn current_apk_attempts(&self) -> Result<Vec<(String, String, String)>> {
        self.query_vec(
            "SELECT app_id,attempt_id,task_json FROM apk_downloads
             WHERE task_json IS NOT NULL ORDER BY seq DESC",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
    }

    /// A retry names the exact predecessor the user saw. Keep used IDs as
    /// tombstones even after their failed receipt has been superseded.
    pub fn begin_apk_install(
        &self,
        attempt: &str,
        install: &str,
        previous: Option<&str>,
        package: &str,
        receipt: &str,
    ) -> Result<bool> {
        self.with_immediate_transaction(|| {
            if self.exec_write(
                "INSERT INTO apk_installs(attempt_id,install_id,package_name,active,receipt)
                 SELECT ?1,?2,?4,1,?5 FROM apk_downloads
                 WHERE attempt_id=?1 AND task_json IS NOT NULL AND ?3 IS (
                     SELECT install_id FROM apk_installs WHERE attempt_id=?1 ORDER BY seq DESC LIMIT 1
                 ) AND NOT EXISTS (
                     SELECT 1 FROM apk_installs WHERE attempt_id=?1 AND (active=1 OR installed=1)
                 ) ON CONFLICT DO NOTHING",
                params![attempt, install, previous, package, receipt],
            )? == 0 {
                return Ok(false);
            }
            self.exec_write(
                "UPDATE apk_installs SET receipt=NULL WHERE install_id=?1",
                [previous],
            )?;
            Ok(true)
        })
    }

    pub fn save_apk_install(
        &self,
        install: &str,
        receipt: &str,
        active: bool,
        installed: bool,
    ) -> Result<bool> {
        self.exec_write(
            "UPDATE apk_installs SET receipt=?2,active=?3,installed=?4
             WHERE install_id=?1 AND active=1",
            params![install, receipt, active, installed],
        )
        .map(|count| count == 1)
    }

    pub fn active_apk_install(&self, app: &str, package: &str) -> Result<bool> {
        self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM apk_installs JOIN apk_downloads USING(attempt_id)
             WHERE active=1 AND (app_id=?1 OR package_name=?2))",
            [app, package],
            |row| row.get(0),
        )
    }

    pub fn apk_inventory_token(&self) -> Result<String> {
        self.conn()
            .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
    }

    /// NULL is a deliberate unlink. Only import the latest confirmed session
    /// when no inventory entry exists, including on databases from older builds.
    pub fn apk_inventory(&self) -> Result<Vec<(String, bool)>> {
        self.query_vec(
            "SELECT evidence, 0 FROM apk_inventory WHERE evidence IS NOT NULL
             UNION ALL
             SELECT receipt, 1 FROM apk_installs AS i
             WHERE installed=1 AND receipt IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM apk_inventory WHERE package_name=i.package_name)
               AND seq=(SELECT MAX(seq) FROM apk_installs WHERE installed=1 AND package_name=i.package_name)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    pub fn set_apk_inventory(&self, package: &str, evidence: Option<&str>) -> Result<()> {
        self.exec_write(
            "INSERT INTO apk_inventory(package_name, evidence) VALUES (?1,?2)
             ON CONFLICT(package_name) DO UPDATE SET evidence=excluded.evidence",
            params![package, evidence],
        )?;
        Ok(())
    }

    /// Confirmed package evidence survives replacement of the download.
    pub fn apk_install_receipts(&self) -> Result<Vec<String>> {
        self.query_vec(
            "SELECT receipt FROM apk_installs JOIN apk_downloads USING(attempt_id)
             WHERE receipt IS NOT NULL AND (active=1 OR installed=1 OR task_json IS NOT NULL)
             ORDER BY apk_installs.seq DESC",
            [],
            |row| row.get(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_project_can_reserve_a_package_and_a_late_write_cannot_unlock_it() {
        let db = Database::open_in_memory().unwrap();
        assert!(db.begin_apk_attempt("org/first", "a", "task A").unwrap());
        assert!(db.begin_apk_attempt("org/other", "b", "task B").unwrap());
        let package = "org.yezi.sample";
        assert!(db.begin_apk_install("a", "1", None, package, "A").unwrap());
        assert!(!db.begin_apk_install("b", "2", None, package, "B").unwrap());
        assert!(db.save_apk_install("1", "cancelled", false, false).unwrap());
        assert!(db.begin_apk_install("b", "2", None, package, "B").unwrap());
        assert!(!db.save_apk_install("1", "late", false, true).unwrap());
        assert!(!db
            .begin_apk_install("a", "3", Some("1"), package, "retry")
            .unwrap());
        assert_eq!(db.apk_install_receipts().unwrap(), ["B", "cancelled"]);
    }
}
