use crate::Database;
use rusqlite::Result;

impl Database {
    /// Superseded attempts retain only their identity so a delayed cancel can
    /// never address a new file, even after process death.
    pub fn begin_apk_attempt(&self, app: &str, id: &str, task: &str) -> Result<bool> {
        self.with_immediate_transaction(|| {
            if self.exec_write(
                "INSERT INTO apk_downloads(app_id,attempt_id,task_json) VALUES (?1,?2,?3)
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
}
