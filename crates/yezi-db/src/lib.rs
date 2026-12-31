pub mod affinity;
mod apk_downloads;
pub mod apps;
pub mod cache;
pub mod catalog;
pub mod custom_apps;
pub mod details;
pub mod error;
pub mod etag;
pub mod history;
pub mod icon_cycle;
pub mod launchpad;
pub mod lifecycle;
pub mod local_releases;
pub mod release_evidence;
pub mod repo_cards;
pub mod rules;
pub mod schema;
pub mod settings;
pub mod update_results;
pub mod watch;

pub use error::{AppError, AppErrorKind, AppResult};

pub use affinity::{
    FeedFeedback, FeedbackScope, RawAffinitySignals, RepoRelation, UncatalogedSignalBrief,
    UserRepoSignal,
};
pub use cache::AssetCacheRecord;
pub use custom_apps::CustomAppEntry;
pub use details::APP_DETAILS_CACHE_MAX_ROWS;
pub use etag::API_ETAG_CACHE_MAX_ROWS;
pub use icon_cycle::AppIconCycle;
pub use launchpad::{LaunchpadDiscussionState, LaunchpadDiscussionUpsert};
pub use repo_cards::{
    RepoCardPlatformState, RepoCardSnapshot, RepoCardUpsert, StoredRepoCard,
    REPO_CARD_CACHE_MAX_ROWS, REPO_CARD_FRESH_TTL_SECS,
};
pub use settings::*;
pub use update_results::UpdateCheckRow;

#[cfg(test)]
mod dao_scope_tests;
#[cfg(test)]
mod maintenance_tests;
#[cfg(test)]
mod tests;

use rusqlite::{Connection, Result};
use std::collections::HashSet;
use std::path::Path;

pub struct Database {
    pub(crate) conn: Connection,
    // 仅当前连接的盘点视图；不改变磁盘管理记录、用户规则或备份格式。
    inventory: apps::Inventory,
    launchpad_loads: std::collections::HashMap<String, launchpad::FeedOrder>,
}

/// 连接级预编译语句 LRU 容量：覆盖各 DAO 的静态高频 SQL；动态 `IN (...)` 语句走 `*_uncached` 不入缓存。
const STATEMENT_CACHE_CAPACITY: usize = 256;

/// 单批 `IN (...)` 查询的最大占位符数（低于 SQLite 默认上限 999）。
pub(crate) const BATCH_CHUNK: usize = 400;

/// 输入清洗唯一落点：去首尾空白（db 内统一使用，避免 trim() 散写）。
#[inline]
pub(crate) fn clean(s: &str) -> &str {
    s.trim()
}

/// 去空、去重（保序），返回借用切片。
pub(crate) fn dedup_non_empty<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen: HashSet<&'a str> = HashSet::new();
    keys.into_iter()
        .filter(|k| !k.is_empty() && seen.insert(k))
        .collect()
}

/// 去首尾空白、去空、去重（保序），返回借用切片。
pub(crate) fn dedup_clean_refs(keys: &[String]) -> Vec<&str> {
    dedup_non_empty(keys.iter().map(|k| clean(k)))
}

/// 历史裁剪表白名单（防 SQL 注入：表名/排序列仅允许白名单常量，limit 为整数格式化）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValidatedTable {
    SearchHistory,
    ViewHistory,
}

impl ValidatedTable {
    fn table_name(self) -> &'static str {
        match self {
            Self::SearchHistory => "search_history",
            Self::ViewHistory => "view_history",
        }
    }

    fn order_col(self) -> &'static str {
        match self {
            Self::SearchHistory => "searched_at",
            Self::ViewHistory => "viewed_at",
        }
    }
}

/// SystemTime 唯一落点：返回当前 Unix 秒数（db 内统一使用，避免散落样板）。
pub fn now_secs() -> i64 {
    yezi_model::now_secs()
}

impl Database {
    /// 由已有 `rusqlite::Connection` 构造实例（供跨 Crate 测试夹具使用）。
    pub fn from_connection(conn: Connection) -> Self {
        Self {
            conn,
            inventory: Default::default(),
            launchpad_loads: Default::default(),
        }
    }

    /// 只读访问底层 SQLite 连接（供跨 Crate 事务/集成测试直接执行语句）。
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn query_row_opt_cached<T>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
        read: impl FnOnce(&rusqlite::Row<'_>) -> Result<T>,
    ) -> Result<Option<T>> {
        use rusqlite::OptionalExtension;
        self.conn
            .prepare_cached(sql)?
            .query_row(params, read)
            .optional()
    }

    pub(crate) fn scoped_write_with_error<T, E: From<rusqlite::Error>>(
        &self,
        f: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        if self.conn.is_autocommit() {
            self.write_transaction(f)
        } else {
            f()
        }
    }

    /// 静态 SQL 查询：语句经 `prepare_cached` 复用（LRU 容量见 [`STATEMENT_CACHE_CAPACITY`]）。
    pub(crate) fn query_vec<T, P, F>(&self, sql: &str, params: P, f: F) -> Result<Vec<T>>
    where
        P: rusqlite::Params,
        F: FnMut(&rusqlite::Row<'_>) -> Result<T>,
    {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let rows = stmt.query_map(params, f)?;
        rows.collect()
    }

    /// 动态 SQL 查询（占位符个数随入参变化的 `IN (...)`）：不进语句缓存，避免挤出静态语句。
    pub(crate) fn query_vec_uncached<T, P, F>(&self, sql: &str, params: P, f: F) -> Result<Vec<T>>
    where
        P: rusqlite::Params,
        F: FnMut(&rusqlite::Row<'_>) -> Result<T>,
    {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, f)?;
        rows.collect()
    }

    /// 按 [`BATCH_CHUNK`] 分片执行 `IN (...)` 查询：`sql_for` 接收占位符串（如 `?, ?, ?`）返回整句。
    pub(crate) fn query_in_chunks<K, T, F>(
        &self,
        keys: &[K],
        sql_for: impl Fn(&str) -> String,
        mut f: F,
    ) -> Result<Vec<T>>
    where
        K: rusqlite::ToSql,
        F: FnMut(&rusqlite::Row<'_>) -> Result<T>,
    {
        let mut out = Vec::new();
        for chunk in keys.chunks(BATCH_CHUNK) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = sql_for(&placeholders);
            out.extend(self.query_vec_uncached(
                &sql,
                rusqlite::params_from_iter(chunk.iter()),
                &mut f,
            )?);
        }
        Ok(out)
    }

    /// Take a consistent local read without acquiring a writer reservation.
    pub fn with_read_snapshot<T>(&self, read: impl FnOnce() -> T) -> Result<T> {
        let transaction = self.conn.unchecked_transaction()?;
        let result = read();
        transaction.commit()?;
        Ok(result)
    }

    /// A conservative connection-local version for reusing a prepared read.
    /// Own changes and commits by other connections both invalidate the seed.
    pub fn read_revision(&self) -> Result<(u64, i64)> {
        let external = self
            .conn
            .pragma_query_value(None, "data_version", |row| row.get(0))?;
        Ok((self.conn.total_changes(), external))
    }

    /// 以 `BEGIN IMMEDIATE` 包裹一组写操作，失败时回滚并返回错误。
    pub fn with_immediate_transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.write_transaction(f)
    }

    /// Same owning transaction, preserving typed application/validation errors.
    pub fn with_immediate_app_transaction<T>(
        &self,
        f: impl FnOnce() -> AppResult<T>,
    ) -> AppResult<T> {
        self.write_transaction(f)
    }

    fn write_transaction<T, E: From<rusqlite::Error>>(
        &self,
        f: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let inventory = self.inventory.clone();
        let restore = || self.inventory.restore(&inventory);
        let res = f();
        match res {
            Ok(v) => {
                // COMMIT 失败（如延迟约束/IO 错误）时事务仍处于打开态：
                // 先尽力 ROLLBACK，避免后续写落在隐式事务里。
                if let Err(e) = self.conn.execute_batch("COMMIT") {
                    restore();
                    let _ = self.conn.execute_batch("ROLLBACK");
                    return Err(e.into());
                }
                Ok(v)
            }
            Err(e) => {
                restore();
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Run related reads against one deferred SQLite snapshot without a write lock.
    pub fn in_read_scope<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f();
        }
        let tx = self.conn.unchecked_transaction()?;
        let value = f()?;
        tx.commit()?;
        Ok(value)
    }

    pub fn require_transaction(&self) -> Result<()> {
        if self.conn.is_autocommit() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }

    /// 统一写入口（静态 SQL）：INSERT/UPDATE/DELETE 经 `prepare_cached` 复用编译后的语句。
    pub fn exec_write<P: rusqlite::Params>(&self, sql: &str, params: P) -> Result<usize> {
        self.conn.prepare_cached(sql)?.execute(params)
    }

    /// 动态 SQL 写入（占位符个数随入参变化的 `IN (...)`）：不进语句缓存。
    pub(crate) fn exec_write_uncached<P: rusqlite::Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<usize> {
        self.conn.execute(sql, params)
    }

    /// 历史裁剪唯一落点：白名单表名防注入，limit 为整数格式化（调用方需 `as u64` 传入配置值）。
    /// 先比对行数，仅超限时才执行排序 + `NOT IN` 子查询删除（常态写入只付一次计数）。
    pub(crate) fn prune_history_table(&self, table: ValidatedTable, limit: u64) -> Result<()> {
        let count: i64 = self
            .query_scalar_opt(&format!("SELECT COUNT(*) FROM {}", table.table_name()), [])?
            .unwrap_or(0);
        if count.max(0) as u64 <= limit {
            return Ok(());
        }
        let sql = format!(
            "DELETE FROM {} WHERE id NOT IN (SELECT id FROM {} ORDER BY {} DESC, id DESC LIMIT {})",
            table.table_name(),
            table.table_name(),
            table.order_col(),
            limit
        );
        self.exec_write(&sql, [])?;
        Ok(())
    }

    /// 首行首列；无行为 None。列可能为 NULL 时 `T` 须取 `Option<_>` 再 `flatten`，
    /// 否则 NULL 会报 `InvalidColumnType`。
    pub fn query_scalar_opt<T, P>(&self, sql: &str, params: P) -> Result<Option<T>>
    where
        T: rusqlite::types::FromSql,
        P: rusqlite::Params,
    {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let mut rows = stmt.query(params)?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    pub fn record_exists<P: rusqlite::Params>(&self, sql: &str, params: P) -> Result<bool> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        stmt.exists(params)
    }

    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        Self::open_connection(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::open_connection(Connection::open_in_memory()?)
    }

    fn open_connection(conn: Connection) -> Result<Self> {
        use std::time::{Duration, Instant};
        const TIMEOUT: Duration = Duration::from_secs(5);
        conn.busy_timeout(TIMEOUT)?;
        // When two readers both upgrade the journal mode, SQLite can return
        // BUSY without calling the busy handler. Retry only that autocommit step.
        let start = Instant::now();
        loop {
            match conn.execute_batch("PRAGMA journal_mode = WAL") {
                Err(e)
                    if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                        && start.elapsed() < TIMEOUT =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                result => break result?,
            }
        }
        conn.execute_batch(
            "PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA cache_size = -16000;
             PRAGMA temp_store = MEMORY;",
        )?;
        conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE_CAPACITY);
        let db = Self::from_connection(conn);
        db.init_schema()?;
        Ok(db)
    }
}
