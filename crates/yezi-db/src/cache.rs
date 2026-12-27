use super::{clean, now_secs, Database};
use rusqlite::{params, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

impl Database {
    /// The filenames must come from a complete directory inventory made without
    /// the SQLite lock. No filesystem access is performed here.
    pub fn prune_orphan_icon_cache_meta(&self, existing_files: &HashSet<String>) -> Result<usize> {
        self.prune_icon_cache_meta_missing(existing_files, None)
    }

    /// Metadata written after (or in the same second as) the start of a scan
    /// may not be represented in its inventory. Leave it for a later pass.
    pub fn prune_orphan_icon_cache_meta_before(
        &self,
        existing_files: &HashSet<String>,
        scan_started_at: i64,
    ) -> Result<usize> {
        self.prune_icon_cache_meta_missing(existing_files, Some(scan_started_at))
    }

    fn prune_icon_cache_meta_missing(
        &self,
        existing_files: &HashSet<String>,
        before: Option<i64>,
    ) -> Result<usize> {
        self.with_immediate_transaction(|| {
            let keys = self.query_vec(
                "SELECT cache_key FROM icon_cache_meta WHERE ?1 IS NULL OR cached_at<?1",
                [before],
                |row| row.get::<_, String>(0),
            )?;
            let mut n = 0;
            for key in keys.into_iter().filter(|key| !existing_files.contains(key)) {
                n += self.exec_write("DELETE FROM icon_cache_meta WHERE cache_key=?1", [key])?;
            }
            Ok(n)
        })
    }

    pub fn save_icon_cache_url(&self, cache_key: &str, remote_url: &str) -> Result<()> {
        let clean_key = clean(cache_key);
        let clean_url = clean(remote_url);
        if clean_key.is_empty() || clean_url.is_empty() {
            return Ok(());
        }
        let now = now_secs();
        self.exec_write(
            "INSERT INTO icon_cache_meta (cache_key, remote_url, cached_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(cache_key) DO UPDATE SET remote_url = excluded.remote_url, cached_at = excluded.cached_at",
            params![clean_key, clean_url, now],
        )?;
        Ok(())
    }

    /// Backfill missing metadata without overwriting a writer that won during the file read.
    pub fn insert_icon_cache_url_if_absent(&self, filename: &str, remote_url: &str) -> Result<()> {
        self.exec_write(
            "INSERT INTO icon_cache_meta (cache_key, remote_url, cached_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(cache_key) DO NOTHING",
            params![filename, remote_url, now_secs()],
        )?;
        Ok(())
    }

    /// 内容扩展名与推断不一致纠正时，删除推断错误的缓存键。
    pub fn delete_icon_cache_url(&self, cache_key: &str) -> Result<()> {
        let clean_key = clean(cache_key);
        if clean_key.is_empty() {
            return Ok(());
        }
        self.exec_write(
            "DELETE FROM icon_cache_meta WHERE cache_key = ?1",
            params![clean_key],
        )?;
        Ok(())
    }
}

/// 榜缓存二级落盘单条至多 64 KiB（`v: 2` 瘦排行索引），超限拒绝。
pub const TREND_BOARD_CACHE_MAX_BYTES: usize = 64 * 1024;
/// 榜缓存最多保留的行数（覆盖 6 榜及筛选组合，按 `cached_at DESC`）。
pub const TREND_BOARD_CACHE_MAX_ROWS: usize = 30;
/// 列表快照离线保留期：7 天（三张瘦索引快照表同口径）。
const LIST_SNAPSHOT_RETENTION_SECS: i64 = 7 * 86400;
pub use super::details::APP_DETAILS_CACHE_MAX_ROWS;
pub use super::etag::API_ETAG_CACHE_MAX_ROWS;

impl Database {
    /// 统一裁剪 `api_etag_cache` 与 `app_details` 容量上限，返回 `(etag_deleted, detail_deleted)`；
    /// 同时清除已收录的单仓富卡并按 LRU 裁剪 `repo_card_cache`，清扫超期/超量搜索列表快照。
    pub fn prune_bounded_caches(
        &self,
        max_etag_rows: usize,
        max_detail_rows: usize,
    ) -> Result<(usize, usize)> {
        let etag_deleted = self.prune_api_etag_cache(max_etag_rows)?;
        let detail_deleted = self.prune_app_details(max_detail_rows)?;
        let _ = self.purge_cataloged_repo_cards();
        let _ = self.prune_repo_card_cache(super::REPO_CARD_CACHE_MAX_ROWS);
        let _ = self.prune_search_list_cache(now_secs());
        let _ = self.prune_launchpad_feed_cache(now_secs());
        Ok((etag_deleted, detail_deleted))
    }

    /// 榜缓存二级落盘读。
    pub fn get_trend_board_cache(&self, cache_key: &str) -> Result<Option<(String, i64)>> {
        let key = clean(cache_key);
        if key.is_empty() {
            return Ok(None);
        }
        self.query_row_opt_cached(
            "SELECT payload_json, cached_at FROM trend_board_cache WHERE cache_key = ?1 LIMIT 1",
            params![key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// 榜缓存二级落盘写。
    pub fn save_trend_board_cache(
        &self,
        cache_key: &str,
        board: &str,
        payload: &str,
    ) -> Result<()> {
        let key = clean(cache_key);
        let board_clean = clean(board);
        if key.is_empty() || board_clean.is_empty() || payload.is_empty() {
            return Ok(());
        }
        if payload.len() > TREND_BOARD_CACHE_MAX_BYTES {
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "trend_board_payload_too_large",
                ),
            )));
        }
        let now = now_secs();
        self.exec_write(
            r#"
            INSERT INTO trend_board_cache (cache_key, board, payload_json, payload_bytes, cached_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(cache_key) DO UPDATE SET
                board = excluded.board,
                payload_json = excluded.payload_json,
                payload_bytes = excluded.payload_bytes,
                cached_at = excluded.cached_at;
            "#,
            params![key, board_clean, payload, payload.len() as i64, now],
        )?;
        Ok(())
    }

    /// 榜缓存二级落盘清扫：保留 7 天软过期窗口供弱网/离线回退（新鲜度由前端 TTL 控制），
    /// 再按 `cached_at DESC` 只保留最近 30 行。
    pub fn prune_expired_trend_board_cache(&self, now: i64) -> Result<usize> {
        let cutoff = now.saturating_sub(LIST_SNAPSHOT_RETENTION_SECS);
        let expired = self.conn.execute(
            "DELETE FROM trend_board_cache WHERE cached_at <= ?1",
            params![cutoff],
        )?;
        let overflow = self.conn.execute(
            r#"
            DELETE FROM trend_board_cache
            WHERE cache_key NOT IN (
                SELECT cache_key FROM trend_board_cache
                ORDER BY cached_at DESC, cache_key ASC
                LIMIT ?1
            )
            "#,
            params![TREND_BOARD_CACHE_MAX_ROWS as i64],
        )?;
        Ok(expired + overflow)
    }
}

/// Star 同步快照单条至多 64 KiB（`v: 2` 按页 id 索引），超限拒绝。
pub const STARRED_FEED_CACHE_MAX_BYTES: usize = 64 * 1024;
/// Star 同步快照最多保留的查询目标数（按 `cached_at DESC`）。
pub const STARRED_FEED_CACHE_MAX_ROWS: usize = 15;
const STARRED_FEED_CACHE_RETENTION_SECS: i64 = LIST_SNAPSHOT_RETENTION_SECS;

impl Database {
    /// 读取 Star 同步快照：返回 `(payload_json, cached_at)`。
    pub fn get_starred_feed_cache(&self, cache_key: &str) -> Result<Option<(String, i64)>> {
        let key = clean(cache_key);
        if key.is_empty() {
            return Ok(None);
        }
        self.query_row_opt_cached(
            "SELECT payload_json, cached_at FROM starred_feed_cache WHERE cache_key = ?1 LIMIT 1",
            params![key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// 写入 Star 同步快照（键/范围/载荷 trim 后为空即跳过，超 64 KiB 拒绝）。
    pub fn save_starred_feed_cache(
        &self,
        cache_key: &str,
        owner_scope: &str,
        payload: &str,
    ) -> Result<()> {
        let key = clean(cache_key);
        let scope = clean(owner_scope);
        let payload = payload.trim();
        if key.is_empty() || scope.is_empty() || payload.is_empty() {
            return Ok(());
        }
        if payload.len() > STARRED_FEED_CACHE_MAX_BYTES {
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "starred_feed_payload_too_large",
                ),
            )));
        }
        self.exec_write(
            r#"
            INSERT INTO starred_feed_cache (cache_key, owner_scope, payload_json, payload_bytes, cached_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(cache_key) DO UPDATE SET
                owner_scope = excluded.owner_scope,
                payload_json = excluded.payload_json,
                payload_bytes = excluded.payload_bytes,
                cached_at = excluded.cached_at;
            "#,
            params![key, scope, payload, payload.len() as i64, now_secs()],
        )?;
        Ok(())
    }

    /// 按 `owner_scope` 精确前缀删除快照（登出时清 `@me:` 私有快照），返回删除行数。
    pub fn delete_starred_feed_cache_by_scope_prefix(&self, prefix: &str) -> Result<usize> {
        if prefix.is_empty() {
            return Ok(0);
        }
        let deleted = self.conn.execute(
            "DELETE FROM starred_feed_cache WHERE substr(owner_scope, 1, length(?1)) = ?1 OR substr(cache_key, 1, length(?1)) = ?1",
            params![prefix],
        )?;
        Ok(deleted)
    }

    /// 启动清扫：删除超 7 天的快照，再按 `cached_at DESC` 只保留最近 15 个目标。
    pub fn prune_starred_feed_cache(&self, now: i64) -> Result<usize> {
        let cutoff = now.saturating_sub(STARRED_FEED_CACHE_RETENTION_SECS);
        let expired = self.conn.execute(
            "DELETE FROM starred_feed_cache WHERE cached_at <= ?1",
            params![cutoff],
        )?;
        let overflow = self.conn.execute(
            r#"
            DELETE FROM starred_feed_cache
            WHERE cache_key NOT IN (
                SELECT cache_key FROM starred_feed_cache
                ORDER BY cached_at DESC, cache_key ASC
                LIMIT ?1
            )
            "#,
            params![STARRED_FEED_CACHE_MAX_ROWS as i64],
        )?;
        Ok(expired + overflow)
    }
}

/// 在线搜索列表快照单条至多 64 KiB（`v: 2` 分页 id 索引），超限拒绝。
pub const SEARCH_LIST_CACHE_MAX_BYTES: usize = 64 * 1024;
/// 在线搜索列表快照最多保留的 `(norm_query, page, per_page)` 分页数（按 `cached_at DESC`）。
pub const SEARCH_LIST_CACHE_MAX_ROWS: usize = 100;
const SEARCH_LIST_CACHE_RETENTION_SECS: i64 = LIST_SNAPSHOT_RETENTION_SECS;

impl Database {
    /// 读取在线搜索列表快照：返回 `(payload_json, cached_at, has_private)`。
    pub fn get_search_list_cache(&self, cache_key: &str) -> Result<Option<(String, i64, bool)>> {
        let key = clean(cache_key);
        if key.is_empty() {
            return Ok(None);
        }
        self.query_row_opt_cached("SELECT payload_json, cached_at, has_private FROM search_list_cache WHERE cache_key = ?1 LIMIT 1", params![key], |r|Ok((r.get(0)?,r.get(1)?,r.get::<_, i64>(2)? != 0)))
    }

    /// 写入在线搜索列表快照（键/查询/载荷 trim 后为空即跳过，超 64 KiB 拒绝），写后裁剪超量行。
    pub fn save_search_list_cache(
        &self,
        cache_key: &str,
        norm_query: &str,
        payload: &str,
        has_private: bool,
    ) -> Result<()> {
        let key = clean(cache_key);
        let query = clean(norm_query);
        let payload = payload.trim();
        if key.is_empty() || query.is_empty() || payload.is_empty() {
            return Ok(());
        }
        if payload.len() > SEARCH_LIST_CACHE_MAX_BYTES {
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "search_list_payload_too_large",
                ),
            )));
        }
        self.exec_write(
            r#"
            INSERT INTO search_list_cache (cache_key, norm_query, payload_json, payload_bytes, has_private, cached_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(cache_key) DO UPDATE SET
                norm_query = excluded.norm_query,
                payload_json = excluded.payload_json,
                payload_bytes = excluded.payload_bytes,
                has_private = excluded.has_private,
                cached_at = excluded.cached_at;
            "#,
            params![
                key,
                query,
                payload,
                payload.len() as i64,
                has_private as i64,
                now_secs()
            ],
        )?;
        self.prune_search_list_overflow()?;
        Ok(())
    }

    fn prune_search_list_overflow(&self) -> Result<usize> {
        self.exec_write(
            r#"
            DELETE FROM search_list_cache
            WHERE cache_key NOT IN (
                SELECT cache_key FROM search_list_cache
                ORDER BY cached_at DESC, cache_key ASC
                LIMIT ?1
            )
            "#,
            params![SEARCH_LIST_CACHE_MAX_ROWS as i64],
        )
    }

    /// 启动清扫：删除超 7 天的搜索列表快照，再按 `cached_at DESC` 只保留最近 100 页。
    pub fn prune_search_list_cache(&self, now: i64) -> Result<usize> {
        let cutoff = now.saturating_sub(SEARCH_LIST_CACHE_RETENTION_SECS);
        let expired = self.exec_write(
            "DELETE FROM search_list_cache WHERE cached_at <= ?1",
            params![cutoff],
        )?;
        Ok(expired + self.prune_search_list_overflow()?)
    }

    /// 登出 / 凭据失效：删除含私有仓库的搜索列表快照。
    pub fn delete_private_search_list_cache(&self) -> Result<usize> {
        self.exec_write("DELETE FROM search_list_cache WHERE has_private = 1", [])
    }
}

/// 图片磁盘缓存配额上限：2000 文件。
pub const ASSET_CACHE_MAX_FILES: usize = 2000;
/// 图片磁盘缓存配额上限：500MB。
pub const ASSET_CACHE_MAX_BYTES: u64 = 500 * 1024 * 1024;

/// 读取当前生效的图片缓存配额（文件数，字节数）。
/// 经 `get_asset_cache_max_*`（内用 `get_or_config`，DB 设置优先、缺省回退 config 基线）取值；
/// 此处常量回退仅为防御性兜底（config 基线本身为 0 的极端情形）。图标侧共用此口径。
pub fn asset_quota_limits(db: &Database) -> (u64, u64) {
    let files = db.get_asset_cache_max_files() as u64;
    let bytes = db.get_asset_cache_max_mb().saturating_mul(1024 * 1024);
    let files = if files > 0 {
        files
    } else {
        ASSET_CACHE_MAX_FILES as u64
    };
    let bytes = if bytes > 0 {
        bytes
    } else {
        ASSET_CACHE_MAX_BYTES
    };
    (files, bytes)
}

/// 图片磁盘缓存记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetCacheRecord {
    pub url: String,
    pub hash: String,
    pub local_path: String,
    pub content_type: String,
    pub size: i64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_used: i64,
    pub expires_at: i64,
    pub hits: i64,
}

/// 同一资源的缓存键归一：嵌套包装地址取最内层，直链恒等。
pub fn canonical_asset_url(url: &str) -> String {
    let mut current = url.trim().to_string();
    while let Some(scheme_pos) = current.find("://") {
        let after_scheme = &current[scheme_pos + 3..];
        let Some(slash_pos) = after_scheme.find('/') else {
            break;
        };
        let remainder = &after_scheme[slash_pos + 1..];
        if remainder.starts_with("http://") || remainder.starts_with("https://") {
            current = remainder.to_string();
        } else {
            break;
        }
    }
    current
}

/// 计算地址对应的缓存哈希。
pub fn asset_hash_for_url(url: &str) -> String {
    let canonical = canonical_asset_url(url);
    if canonical.is_empty() {
        return String::new();
    }
    let full = yezi_model::sha256_digest_hex(canonical.as_bytes());
    full[..16.min(full.len())].to_string()
}

/// 拼接哈希对应的磁盘相对路径。
pub fn asset_local_path(hash: &str, ext: &str) -> String {
    let h = hash.trim();
    if h.len() < 2 {
        return String::new();
    }
    let dir = &h[..2];
    let filtered: String = ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let truncated = if filtered.len() > 10 {
        filtered[..10].to_string()
    } else {
        filtered
    };
    let final_ext = if truncated.is_empty() {
        "bin".to_string()
    } else {
        truncated
    };
    format!("cache/assets/{}/{}.{}", dir, h, final_ext)
}

impl Database {
    /// 按原始地址读取缓存记录。
    pub fn get_asset(&self, url: &str) -> Result<Option<AssetCacheRecord>> {
        let key = clean(url);
        if key.is_empty() {
            return Ok(None);
        }
        self.query_row_opt_cached(
            &format!("SELECT {ASSET_CACHE_COLUMNS} FROM asset_cache WHERE url = ?1 LIMIT 1"),
            params![key],
            asset_record_from_row,
        )
    }

    /// 写入或更新缓存记录，经 `RETURNING` 一次返回落库后的完整行（含冲突更新保留的 `hits`）。
    /// 不触发磁盘配额淘汰：运行期由调用方节流触发，启动期全量执行一次。
    pub fn save_asset(
        &self,
        url: &str,
        content_type: &str,
        size: i64,
        etag: Option<&str>,
        last_modified: Option<&str>,
        expires_at: i64,
    ) -> Result<AssetCacheRecord> {
        let raw = clean(url).to_string();
        if raw.is_empty() {
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "asset_url_empty"),
            )));
        }
        let canonical = canonical_asset_url(&raw);
        let hash = asset_hash_for_url(&raw);
        // 落盘扩展名：地址后缀优先命中即用，否则按 content-type 映射，未知回退 `png`。
        let ext = yezi_model::image_sniff::infer_ext_from_url(&canonical)
            .unwrap_or_else(|| yezi_model::image_sniff::mime_to_ext(content_type));
        let local_path = asset_local_path(&hash, ext);
        let content_type_clean = clean(content_type).to_string();
        let size_clean = size.max(0);
        let etag_clean = etag.map(|s| s.trim()).filter(|s| !s.is_empty());
        let last_modified_clean = last_modified.map(|s| s.trim()).filter(|s| !s.is_empty());
        let now = now_secs();
        let sql = format!(
            r#"
            INSERT INTO asset_cache (url, hash, local_path, content_type, size, etag, last_modified, last_used, expires_at, hits)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0)
            ON CONFLICT(url) DO UPDATE SET
                hash = excluded.hash,
                local_path = excluded.local_path,
                content_type = excluded.content_type,
                size = excluded.size,
                etag = excluded.etag,
                last_modified = excluded.last_modified,
                last_used = excluded.last_used,
                expires_at = excluded.expires_at
            RETURNING {ASSET_CACHE_COLUMNS}
            "#
        );
        self.conn.prepare_cached(&sql)?.query_row(
            params![
                raw,
                hash,
                local_path,
                content_type_clean,
                size_clean,
                etag_clean,
                last_modified_clean,
                now,
                expires_at,
            ],
            asset_record_from_row,
        )
    }

    /// 刷新缓存命中状态并记录引用关系。
    pub fn touch_asset(&self, hash: &str, app_id: &str) -> Result<()> {
        self.touch_asset_with_clock(hash, app_id, now_secs)
    }

    fn touch_asset_with_clock(
        &self,
        hash: &str,
        app_id: &str,
        clock: impl FnOnce() -> i64,
    ) -> Result<()> {
        let hash = clean(hash);
        let app_id = clean(app_id);
        if hash.is_empty() || app_id.is_empty() {
            return Ok(());
        }
        self.with_immediate_transaction(|| {
            let now = clock();
            let touched = self.exec_write(
                "UPDATE asset_cache SET last_used = ?1, hits = hits + 1 WHERE hash = ?2",
                params![now, hash],
            )?;
            if touched == 0 {
                // A delayed reader must not recreate references after quota eviction.
                return Ok(());
            }
            self.exec_write(
                r#"
                INSERT INTO asset_refs (hash, app_id, last_seen)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(hash, app_id) DO UPDATE SET last_seen = excluded.last_seen
                WHERE asset_refs.last_seen <> excluded.last_seen;
                "#,
                params![hash, app_id, now],
            )?;
            Ok(())
        })
    }

    /// 条件请求命中刷新：更新使用时间与过期时间并计数。
    pub fn refresh_asset_revalidated(&self, hash: &str, expires_at: i64) -> Result<()> {
        let h = clean(hash).to_string();
        if h.is_empty() {
            return Ok(());
        }
        let now = now_secs();
        self.exec_write(
            "UPDATE asset_cache SET last_used = ?1, expires_at = ?2, hits = hits + 1 WHERE hash = ?3",
            params![now, expires_at, h],
        )?;
        Ok(())
    }

    /// Decide and commit eviction using only database state and the supplied file scan.
    /// Return paths only after the transaction commits successfully.
    pub fn plan_asset_quota_lru(
        &self,
        assets_dir: &std::path::Path,
        scanned: &[AssetFile],
    ) -> Result<AssetEviction> {
        use std::collections::{HashMap, HashSet};
        self.with_immediate_transaction(|| {
            let (max_files, max_bytes) = asset_quota_limits(self);
            let rows = self.query_vec(
                "SELECT hash, local_path, size FROM asset_cache ORDER BY last_used, hash, url",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )?;
            let by_path: HashMap<_, _> = scanned.iter().map(|f| (&f.path, f)).collect();
            let mut by_hash: HashMap<&str, Vec<(&str, i64)>> = HashMap::new();
            for (hash, path, size) in &rows {
                by_hash.entry(hash).or_default().push((path, *size));
            }
            let mut db_count = rows.len() as u64;
            let mut db_bytes: u64 = rows.iter().fold(0_u64, |bytes, (_, _, n)| {
                bytes.saturating_add((*n).max(0) as u64)
            });
            let mut fs_count = scanned.len() as u64;
            let mut fs_bytes: u64 = scanned
                .iter()
                .fold(0_u64, |bytes, f| bytes.saturating_add(f.len));
            let mut plan = AssetEviction::default();
            let mut selected = HashSet::new();
            let mut choose = |file: &AssetFile, count: &mut u64, bytes: &mut u64| {
                if selected.insert(file.path.clone()) {
                    *count = count.saturating_sub(1);
                    *bytes = bytes.saturating_sub(file.len);
                    plan.files.push(file.clone());
                }
            };

            for (hash, _, _) in &rows {
                if db_count <= max_files
                    && db_bytes <= max_bytes
                    && fs_count <= max_files
                    && fs_bytes <= max_bytes
                {
                    break;
                }
                let Some(entries) = by_hash.remove(hash.as_str()) else {
                    continue;
                };
                for (path, size) in entries {
                    db_count = db_count.saturating_sub(1);
                    db_bytes = db_bytes.saturating_sub(size.max(0) as u64);
                    for candidate in asset_abs_candidates(assets_dir, path) {
                        if let Some(file) = by_path.get(&candidate) {
                            choose(file, &mut fs_count, &mut fs_bytes);
                        }
                    }
                }
                plan.removed_rows +=
                    self.exec_write("DELETE FROM asset_cache WHERE hash = ?1", params![hash])?;
                self.exec_write("DELETE FROM asset_refs WHERE hash = ?1", params![hash])?;
            }

            if fs_count > max_files || fs_bytes > max_bytes {
                let mut oldest: Vec<_> = scanned.iter().collect();
                oldest
                    .sort_unstable_by(|a, b| a.modified.cmp(&b.modified).then(a.path.cmp(&b.path)));
                for file in oldest {
                    if fs_count <= max_files && fs_bytes <= max_bytes {
                        break;
                    }
                    if file
                        .path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|stem| by_hash.contains_key(stem))
                    {
                        continue;
                    }
                    choose(file, &mut fs_count, &mut fs_bytes);
                }
            }
            Ok(plan)
        })
    }
}

/// `asset_cache` 行的列顺序（与 [`asset_record_from_row`] 一致）。
const ASSET_CACHE_COLUMNS: &str =
    "url, hash, local_path, content_type, size, etag, last_modified, last_used, expires_at, hits";

fn asset_record_from_row(row: &rusqlite::Row<'_>) -> Result<AssetCacheRecord> {
    Ok(AssetCacheRecord {
        url: row.get(0)?,
        hash: row.get(1)?,
        local_path: row.get(2)?,
        content_type: row.get(3)?,
        size: row.get(4)?,
        etag: row.get(5)?,
        last_modified: row.get(6)?,
        last_used: row.get(7)?,
        expires_at: row.get(8)?,
        hits: row.get(9)?,
    })
}

/// A scanned file generation. Never follows a symlink during scan or deletion.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetFile {
    path: std::path::PathBuf,
    len: u64,
    modified: std::time::SystemTime,
    created: Option<std::time::SystemTime>,
    #[cfg(unix)]
    unix_id: (u64, u64, i64, i64),
    #[cfg(windows)]
    windows_id: (u64, u64),
}

impl AssetFile {
    fn inspect(path: std::path::PathBuf) -> std::io::Result<Option<Self>> {
        #[cfg(windows)]
        let (meta, windows_id) = {
            use cap_fs_ext::MetadataExt;
            use std::os::windows::fs::OpenOptionsExt;

            // Read the volume and file index from the same handle as the timestamps.
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            let file = std::fs::File::options()
                .access_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)?;
            let id = cap_fs_ext::Metadata::from_file(&file)?;
            (file.metadata()?, (id.dev(), id.ino()))
        };
        #[cfg(not(windows))]
        let meta = std::fs::symlink_metadata(&path)?;
        if !meta.is_file() {
            return Ok(None);
        }
        Ok(Some(Self {
            path,
            len: meta.len(),
            modified: meta.modified()?,
            created: meta.created().ok(),
            #[cfg(windows)]
            windows_id,
            #[cfg(unix)]
            unix_id: {
                use std::os::unix::fs::MetadataExt;
                (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
            },
        }))
    }

    /// Reject paths that were replaced or edited. The caller serializes managed
    /// writes and cleanup for this cache root through the same publication gate.
    fn same_generation(&self, root: &std::path::Path) -> std::io::Result<bool> {
        if !self.path.starts_with(root) {
            return Ok(false);
        }
        // Check every parent. A cached path must not delete files through a symlinked directory.
        let Some(parent) = self.path.parent() else {
            return Ok(false);
        };
        for dir in parent.ancestors() {
            if !std::fs::symlink_metadata(dir)?.is_dir() {
                return Ok(false);
            }
            if dir == root {
                break;
            }
        }
        let Some(current) = Self::inspect(self.path.clone())? else {
            return Ok(false);
        };
        Ok(self == &current)
    }
}

/// A committed set of file generations eligible for removal outside the DB lock.
#[derive(Default, Debug)]
pub struct AssetEviction {
    pub files: Vec<AssetFile>,
    pub removed_rows: usize,
}

/// Apply a committed plan; transient errors are returned so the caller can retry
/// even if later reads are already below quota. A replaced file is never retried.
pub fn remove_evicted_assets(
    root: &std::path::Path,
    files: Vec<AssetFile>,
) -> (usize, Vec<AssetFile>) {
    remove_evicted_assets_with(root, files, |p| std::fs::remove_file(p))
}

fn remove_evicted_assets_with(
    root: &std::path::Path,
    files: Vec<AssetFile>,
    remove: impl Fn(&std::path::Path) -> std::io::Result<()>,
) -> (usize, Vec<AssetFile>) {
    let mut count = 0;
    let mut retry = Vec::new();
    for file in files {
        let deleted = match file.same_generation(root) {
            Ok(true) => remove(&file.path),
            Ok(false) => continue,
            Err(err) => Err(err),
        };
        match deleted {
            Ok(()) => count += 1,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => retry.push(file),
        }
    }
    (count, retry)
}

/// Scan quota files on a blocking worker, without holding a database connection lock.
pub fn scan_asset_files(dir: &std::path::Path) -> Vec<AssetFile> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if !std::fs::symlink_metadata(&current).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&current) else {
            continue;
        };
        for ent in rd.flatten() {
            let p = ent.path();
            let Ok(ty) = ent.file_type() else {
                continue;
            };
            if ty.is_dir() {
                stack.push(p);
            } else if ty.is_file() {
                if let Ok(Some(file)) = AssetFile::inspect(p) {
                    out.push(file);
                }
            }
        }
    }
    out
}

/// 解析缓存行对应的磁盘候选路径。
fn asset_abs_candidates(assets_dir: &std::path::Path, local_path: &str) -> Vec<std::path::PathBuf> {
    let trimmed = local_path.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let rel = std::path::Path::new(trimmed);
    if rel.is_absolute() {
        return vec![rel.to_path_buf()];
    }
    let stripped = trimmed
        .strip_prefix("cache/assets/")
        .or_else(|| trimmed.strip_prefix("cache/assets"))
        .unwrap_or(trimmed);
    let mut out = vec![assets_dir.join(stripped)];
    if let Some(app_dir) = assets_dir.parent().and_then(|p| p.parent()) {
        let via_app_dir = app_dir.join(trimmed);
        if via_app_dir != out[0] {
            out.push(via_app_dir);
        }
    }
    out
}

#[cfg(test)]
mod cache_quota_tests {
    use super::*;

    #[test]
    fn asset_touches_count_every_hit_but_only_update_changed_references() {
        let db = Database::open_in_memory().unwrap();
        let url = "https://example.com/shared.png";
        let rec = db
            .save_asset(url, "image/png", 10, None, None, i64::MAX)
            .unwrap();
        let touch = |app: &str, now| {
            db.touch_asset_with_clock(&rec.hash, app, || {
                assert!(
                    !db.conn().is_autocommit(),
                    "read the clock after acquiring the write lock"
                );
                now
            })
        };
        let refs = || {
            db.query_vec(
                "SELECT app_id, last_seen FROM asset_refs WHERE hash = ?1 ORDER BY app_id",
                [&rec.hash],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .unwrap()
        };
        touch("o/a", 10).unwrap();
        assert_eq!(refs(), [("o/a".into(), 10)]);
        let before = db.conn().total_changes();
        touch(" o/a ", 10).unwrap();
        assert_eq!(
            db.conn().total_changes() - before,
            1,
            "only asset_cache changes"
        );
        touch("o/b", 10).unwrap();
        let row = db.get_asset(url).unwrap().unwrap();
        assert_eq!((row.hits, row.last_used), (3, 10));
        assert_eq!(refs(), [("o/a".into(), 10), ("o/b".into(), 10)]);
        touch("o/a", 11).unwrap();
        assert_eq!(refs(), [("o/a".into(), 11), ("o/b".into(), 10)]);

        db.conn()
            .execute_batch(
                "CREATE TRIGGER refuse_ref_update BEFORE UPDATE ON asset_refs
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        assert!(touch("o/a", 12).is_err());
        let row = db.get_asset(url).unwrap().unwrap();
        assert_eq!((row.hits, row.last_used), (4, 11));
        assert_eq!(refs(), [("o/a".into(), 11), ("o/b".into(), 10)]);
    }

    #[test]
    fn save_and_touch_asset_increments_hits_and_enforces_lru_quota() {
        let db = Database::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("assets");
        std::fs::create_dir_all(assets.join("ab")).unwrap();
        std::fs::create_dir_all(assets.join("cd")).unwrap();
        std::fs::write(assets.join("ab").join("x.png"), vec![7u8; 10]).unwrap();
        std::fs::write(assets.join("cd").join("y.png"), vec![7u8; 10]).unwrap();
        let expires = yezi_model::now_secs() + 3600;
        let rec = db
            .save_asset(
                "https://example.com/stale.png",
                "image/png",
                100,
                None,
                None,
                expires,
            )
            .unwrap();
        // 冲突更新经 RETURNING 返回同一行：hits 保留、元数据刷新。
        db.touch_asset(&rec.hash, "o/r").unwrap();
        let resaved = db
            .save_asset(
                "https://example.com/stale.png",
                "image/png",
                120,
                Some("\"e2\""),
                None,
                expires,
            )
            .unwrap();
        assert_eq!(resaved.hits, rec.hits + 1);
        assert_eq!(resaved.size, 120);
        assert_eq!(resaved.etag.as_deref(), Some("\"e2\""));
        assert_eq!(
            db.get_asset("https://example.com/stale.png")
                .unwrap()
                .unwrap()
                .hits,
            resaved.hits
        );
        let rec = resaved;
        // 默认配额宽松，不触发淘汰。
        assert!(db
            .plan_asset_quota_lru(&assets, &scan_asset_files(&assets))
            .unwrap()
            .files
            .is_empty());
        // touch 后 hits +1。
        db.touch_asset(&rec.hash, "o/r").unwrap();
        let touched = db
            .get_asset("https://example.com/stale.png")
            .unwrap()
            .unwrap();
        assert_eq!(touched.hits, rec.hits + 1);

        // 收紧配额上限为 1，触发 LRU 清理直至磁盘文件数落回水位线内。
        db.set_setting("asset_cache_max_files", "1").unwrap();
        let plan = db
            .plan_asset_quota_lru(&assets, &scan_asset_files(&assets))
            .unwrap();
        assert_eq!(scan_asset_files(&assets).len(), 2);
        assert!(remove_evicted_assets(&assets, plan.files).0 >= 1);
        assert!(scan_asset_files(&assets).len() <= 1);
    }

    #[test]
    fn asset_quota_rolls_back_metadata_and_leaves_files_untouched_when_refs_cannot_be_deleted() {
        let db = Database::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("cache/assets");
        let old_url = "https://example.com/old.png";
        let old = db
            .save_asset(old_url, "image/png", 10, None, None, i64::MAX)
            .unwrap();
        db.touch_asset(&old.hash, "o/r").unwrap();
        db.exec_write(
            "UPDATE asset_cache SET last_used = 1 WHERE hash = ?1",
            params![old.hash],
        )
        .unwrap();
        let new = db
            .save_asset(
                "https://example.com/new.png",
                "image/png",
                10,
                None,
                None,
                i64::MAX,
            )
            .unwrap();
        for row in [&old, &new] {
            let file = dir.path().join(&row.local_path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"0123456789").unwrap();
        }
        db.set_setting("asset_cache_max_files", "1").unwrap();
        db.conn().execute_batch(
            "CREATE TRIGGER fail_asset_ref_delete BEFORE DELETE ON asset_refs BEGIN SELECT RAISE(ABORT, 'test quota failure'); END;"
        ).unwrap();
        assert!(db
            .plan_asset_quota_lru(&assets, &scan_asset_files(&assets))
            .is_err());
        assert!(db.get_asset(old_url).unwrap().is_some());
        assert_eq!(scan_asset_files(&assets).len(), 2);
        db.conn()
            .execute_batch("DROP TRIGGER fail_asset_ref_delete")
            .unwrap();
        let plan = db
            .plan_asset_quota_lru(&assets, &scan_asset_files(&assets))
            .unwrap();
        assert_eq!(plan.removed_rows, 1);
        assert_eq!(plan.files.len(), 1);
        assert!(db.get_asset(old_url).unwrap().is_none());
        db.touch_asset(&old.hash, "o/late").unwrap();
        assert_eq!(
            db.query_scalar_opt::<i64, _>(
                "SELECT count(*) FROM asset_refs WHERE hash = ?1",
                [&old.hash]
            )
            .unwrap(),
            Some(0)
        );
        assert_eq!(scan_asset_files(&assets).len(), 2);
        assert_eq!(remove_evicted_assets(&assets, plan.files).0, 1);
        assert!(dir.path().join(new.local_path).is_file());
    }

    #[test]
    fn asset_quota_does_not_unlink_a_replacement_and_retries_a_failed_removal() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("same-key.png");
        std::fs::write(&path, b"old").unwrap();
        let old = scan_asset_files(root);
        let alt = root.join("replacement.png");
        std::fs::write(&alt, b"new").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTimesExt;
            // A rapid replacement can have the same size and both timestamps.
            let times = std::fs::FileTimes::new()
                .set_created(old[0].created.unwrap())
                .set_modified(old[0].modified);
            std::fs::File::options()
                .write(true)
                .open(&alt)
                .unwrap()
                .set_times(times)
                .unwrap();
        }
        std::fs::rename(&alt, &path).unwrap();
        assert_eq!(remove_evicted_assets(root, old).0, 0);
        assert_eq!(std::fs::read(&path).unwrap(), b"new");

        let (removed, retry) = remove_evicted_assets_with(root, scan_asset_files(root), |_| {
            Err(std::io::ErrorKind::PermissionDenied.into())
        });
        assert_eq!(removed, 0);
        assert_eq!(retry.len(), 1);
        assert!(path.is_file());
        let (removed, retry) = remove_evicted_assets(root, retry);
        assert_eq!(removed, 1);
        assert!(retry.is_empty());
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn asset_quota_scan_and_delete_do_not_follow_linked_directories() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let shard = root.path().join("shard");
        std::fs::create_dir(&shard).unwrap();
        std::fs::write(shard.join("entry.png"), b"inside").unwrap();
        let scan = scan_asset_files(root.path());
        std::fs::rename(&shard, root.path().join("old-shard")).unwrap();
        std::fs::write(outside.path().join("entry.png"), b"outside").unwrap();
        symlink(outside.path(), &shard).unwrap();
        assert_eq!(scan_asset_files(root.path()).len(), 1);
        assert_eq!(remove_evicted_assets(root.path(), scan).0, 0);
        assert_eq!(
            std::fs::read(outside.path().join("entry.png")).unwrap(),
            b"outside"
        );
    }

    #[test]
    fn prune_etag_and_detail_caches_respect_lru_and_protected_assets() {
        let db = Database::open_in_memory().unwrap();
        db.save_etag("https://api.github.com/1", "e1", "{}", 100)
            .unwrap();
        db.save_etag("https://api.github.com/2", "e2", "{}", 200)
            .unwrap();
        db.save_etag("https://api.github.com/3", "e3", "{}", 300)
            .unwrap();

        let deleted_etags = db.prune_api_etag_cache(2).unwrap();
        assert_eq!(deleted_etags, 1);
        assert!(db.get_etag("https://api.github.com/1").unwrap().is_none());
        assert!(db.get_etag("https://api.github.com/2").unwrap().is_some());
        assert!(db.get_etag("https://api.github.com/3").unwrap().is_some());

        let mk_detail = |id: &str| yezi_model::models::AppDetail {
            release_target: None,
            release: None,
            core: yezi_model::models::AppCore {
                id: id.to_string(),
                name: id.to_string(),
                owner: "o".to_string(),
                repo: id.to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                description_en: None,
                stars: 1,
                forks: 0,
                license: "MIT".to_string(),
                latest_version: "v1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec![],
                added_at: None,
                released_at: None,
                is_cataloged: Some(false),
                source: None,
                status: None,
                alternatives: Vec::new(),
            },
            readme_markdown: String::new(),
            readme_variants: None,
            changelog: String::new(),
            releases: vec![],
            is_stale: None,
            cached_at: None,
            is_private: false,
        };

        db.save_app_detail("o/old-protected", &mk_detail("o/old-protected"))
            .unwrap();
        db.touch_app_detail("o/old-protected", 10).unwrap();
        db.add_favorite("o/old-protected", false).unwrap();

        db.save_app_detail("o/old-evict", &mk_detail("o/old-evict"))
            .unwrap();
        db.touch_app_detail("o/old-evict", 20).unwrap();

        db.save_app_detail("o/newest", &mk_detail("o/newest"))
            .unwrap();
        db.touch_app_detail("o/newest", 30).unwrap();

        let deleted_details = db.prune_app_details(1).unwrap();
        assert_eq!(deleted_details, 1);
        assert!(db.get_app_detail("o/old-evict", None).unwrap().is_none());
        assert!(db
            .get_app_detail("o/old-protected", None)
            .unwrap()
            .is_some());
        assert!(db.get_app_detail("o/newest", None).unwrap().is_some());
    }
}
