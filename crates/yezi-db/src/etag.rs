//! `api_etag_cache` 持久化 DAO：HTTP 304 条件请求缓存与 LRU 淘汰。

use super::{dedup_non_empty, Database};
use rusqlite::{params, Result};
use std::collections::HashMap;

/// API ETag 缓存表最大保留行数（按 `last_checked_at DESC` LRU 淘汰）。
pub const API_ETAG_CACHE_MAX_ROWS: usize = 3000;

/// 单条 `api_etag_cache` 完整记录（供软 TTL 判断与条件请求复用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EtagCacheEntry {
    pub etag: String,
    pub payload_json: String,
    pub last_checked_at: i64,
}

impl Database {
    /// 检查同一仓库不同大小写的 API 键，避免一个命中掩盖其他键的可见性冲突。
    pub fn repository_metadata(&self, id: &str) -> Result<Vec<(String, i64)>> {
        let Some((owner, repo)) = id.split_once('/') else {
            return Ok(Vec::new());
        };
        self.repository_payloads(
            id,
            yezi_model::github_meta::github_repo_endpoint(owner, repo),
        )
    }

    pub fn latest_release_payloads(&self, id: &str) -> Result<Vec<(String, i64)>> {
        let Some((owner, repo)) = id.split_once('/') else {
            return Ok(Vec::new());
        };
        self.repository_payloads(
            id,
            yezi_model::github_meta::github_latest_release_endpoint(owner, repo),
        )
    }

    fn repository_payloads(&self, id: &str, endpoint: String) -> Result<Vec<(String, i64)>> {
        self.query_vec(
            "SELECT payload_json,last_checked_at FROM api_etag_cache
             WHERE repo_id=?1 AND endpoint_url=?2 COLLATE NOCASE",
            params![id.to_ascii_lowercase(), endpoint],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    pub fn has_private_repository_evidence(&self, id: &str) -> Result<bool> {
        self.record_exists(
            "SELECT 1 FROM app_details WHERE app_id=?1 AND is_private<>0
             UNION ALL SELECT 1 FROM repo_card_cache WHERE id=?1 AND is_private<>0
             UNION ALL SELECT 1 FROM release_evidence WHERE app_id=?1 AND is_private<>0",
            [id],
        )
    }

    pub fn get_etag(&self, endpoint_url: &str) -> Result<Option<String>> {
        self.query_scalar_opt(
            "SELECT etag FROM api_etag_cache WHERE endpoint_url = ?1",
            params![endpoint_url],
        )
    }

    pub fn get_cached_payload(&self, endpoint_url: &str) -> Result<Option<String>> {
        self.query_scalar_opt(
            "SELECT payload_json FROM api_etag_cache WHERE endpoint_url = ?1",
            params![endpoint_url],
        )
    }

    /// 单次读取端点的 `(etag, payload_json)`。
    pub fn get_etag_and_payload(&self, endpoint_url: &str) -> Result<Option<(String, String)>> {
        Ok(self
            .query_vec(
                "SELECT etag, payload_json FROM api_etag_cache WHERE endpoint_url = ?1",
                params![endpoint_url],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?
            .into_iter()
            .next())
    }

    /// 端点是否存在 ETag 缓存行。
    pub fn has_etag_entry(&self, endpoint_url: &str) -> Result<bool> {
        self.record_exists(
            "SELECT 1 FROM api_etag_cache WHERE endpoint_url = ?1",
            params![endpoint_url],
        )
    }

    /// 批量读取完整 `EtagCacheEntry`，按端点索引（`IN (...)` 分片，未命中端点缺席）。
    pub fn get_etag_entries_batch(
        &self,
        urls: &[String],
    ) -> Result<HashMap<String, EtagCacheEntry>> {
        let keys = dedup_non_empty(urls.iter().map(String::as_str));
        let rows = self.query_in_chunks(
            &keys,
            |ph| {
                format!(
                    "SELECT endpoint_url, etag, payload_json, last_checked_at FROM api_etag_cache \
                     WHERE endpoint_url IN ({ph})"
                )
            },
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    EtagCacheEntry {
                        etag: row.get(1)?,
                        payload_json: row.get(2)?,
                        last_checked_at: row.get(3)?,
                    },
                ))
            },
        )?;
        Ok(rows.into_iter().collect())
    }

    pub fn save_etag(
        &self,
        endpoint_url: &str,
        etag: &str,
        payload_json: &str,
        timestamp: i64,
    ) -> Result<()> {
        self.exec_write(
            r#"
            INSERT INTO api_etag_cache (endpoint_url, etag, payload_json, last_checked_at,repo_id)
            VALUES (?1, ?2, ?3, ?4,?5)
            ON CONFLICT(endpoint_url) DO UPDATE SET
                etag = excluded.etag,
                payload_json = excluded.payload_json,
                repo_id=excluded.repo_id, last_checked_at = excluded.last_checked_at;
            "#,
            params![
                endpoint_url,
                etag,
                payload_json,
                timestamp,
                yezi_model::coord::repo_id_from_api_endpoint(endpoint_url)
            ],
        )?;
        Ok(())
    }

    /// 批量播种单仓 JSON（单事务边界，供搜索/Star 列表反哺趋势 enrich 复用，绝不覆盖非空 ETag）。
    pub fn seed_repo_payloads_batch(
        &self,
        entries: &[(String, String)],
        timestamp: i64,
    ) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        self.in_write_scope(|| {
            let mut stmt = self.conn.prepare_cached(
                r#"
                INSERT INTO api_etag_cache (endpoint_url, etag, payload_json, last_checked_at,repo_id)
                VALUES (?1, '', ?2, ?3,?4)
                ON CONFLICT(endpoint_url) DO UPDATE SET
                    payload_json = excluded.payload_json,
                    repo_id=excluded.repo_id, last_checked_at = excluded.last_checked_at
                WHERE api_etag_cache.etag = '';
                "#,
            )?;
            for (url, payload) in entries {
                if url.is_empty() || payload.is_empty() {
                    continue;
                }
                stmt.execute(params![url, payload, timestamp,yezi_model::coord::repo_id_from_api_endpoint(url)])?;
            }
            Ok(())
        })
    }

    /// 刷新指定端点 ETag 缓存的 `last_checked_at`（`304 Not Modified` 命中时保鲜 LRU 顺序）。
    pub fn touch_etag(&self, endpoint_url: &str, timestamp: i64) -> Result<()> {
        self.exec_write(
            "UPDATE api_etag_cache SET last_checked_at = ?2 WHERE endpoint_url = ?1",
            params![endpoint_url, timestamp],
        )?;
        Ok(())
    }

    /// Compare-and-touch only the representation validated by a 304 response.
    pub fn touch_etag_if_matches(
        &self,
        url: &str,
        etag: &str,
        payload: &str,
        timestamp: i64,
    ) -> Result<bool> {
        Ok(self.exec_write(
            "UPDATE api_etag_cache SET last_checked_at=?4
             WHERE endpoint_url=?1 AND etag=?2 AND payload_json=?3",
            params![url, etag, payload, timestamp],
        )? != 0)
    }

    /// 删除指定端点的 ETag 缓存记录（如分页收缩时清理不再存在的尾页缓存）。
    pub fn delete_etag(&self, endpoint_url: &str) -> Result<()> {
        self.exec_write(
            "DELETE FROM api_etag_cache WHERE endpoint_url = ?1",
            params![endpoint_url],
        )?;
        Ok(())
    }

    /// 按端点精确前缀清理 ETag 缓存（如退出登录时清理账号专属 `/user/` 端点缓存）。
    pub fn delete_etags_by_prefix(&self, prefix: &str) -> Result<()> {
        if prefix.is_empty() {
            return Ok(());
        }
        self.exec_write(
            "DELETE FROM api_etag_cache WHERE substr(endpoint_url, 1, length(?1)) = ?1",
            params![prefix],
        )?;
        Ok(())
    }

    /// 扫描 `api_etag_cache` 中 `/repos/{owner}/{repo}` 载荷标记为私有的仓库规范 id。
    pub fn list_private_repo_etag_ids(&self) -> Result<Vec<String>> {
        let rows: Vec<(String, String)> = self.query_vec(
            "SELECT endpoint_url, payload_json FROM api_etag_cache \
             WHERE substr(LOWER(endpoint_url), 1, 29) = 'https://api.github.com/repos/' \
               AND (payload_json LIKE '%\"private\"%' OR payload_json LIKE '%\"visibility\"%')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut ids = Vec::new();
        for (url, payload) in rows {
            if yezi_model::github_meta::repo_json_is_private(&payload) != Some(true) {
                continue;
            }
            let Some(rest) = url.get(29..) else {
                continue;
            };
            let rest = rest.split('?').next().unwrap_or(rest);
            let mut parts = rest.split('/');
            let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            if !owner.is_empty() && !repo.is_empty() {
                ids.push(yezi_model::canonical_app_id_from_parts(owner, repo));
            }
        }
        Ok(ids)
    }

    /// 清理指定仓库 id 对应的 `/repos/{owner}/{repo}` 及其子路径/查询参数 ETag 缓存（大小写不敏感）。
    /// 仅匹配精确端点、`/{owner}/{repo}/...` 与 `/{owner}/{repo}?...`，不误删同名长前缀仓库。
    pub fn delete_repo_etags_for_ids(&self, ids: &[String]) -> Result<usize> {
        let mut seen = std::collections::HashSet::new();
        let ids: Vec<_> = ids
            .iter()
            .filter_map(|id| yezi_model::canonical_app_id(id))
            .filter(|id| seen.insert(id.clone()))
            .collect();
        if ids.is_empty() {
            return Ok(0);
        }
        self.in_write_scope(|| {
            let mut removed = 0;
            for chunk in ids.chunks(super::BATCH_CHUNK) {
                let ph = vec!["?"; chunk.len()].join(",");
                removed += self.exec_write_uncached(
                    &format!("DELETE FROM api_etag_cache WHERE repo_id IN ({ph})"),
                    rusqlite::params_from_iter(chunk),
                )?;
            }
            Ok(removed)
        })
    }

    /// 按 `last_checked_at DESC` 保留最新 `max_rows` 条 ETag 缓存，清理超限陈旧行。
    pub fn prune_api_etag_cache(&self, max_rows: usize) -> Result<usize> {
        if max_rows == 0 {
            return Ok(0);
        }
        let deleted = self.conn.execute(
            r#"
            DELETE FROM api_etag_cache
            WHERE rowid IN (
                SELECT rowid FROM api_etag_cache
                ORDER BY last_checked_at DESC, endpoint_url ASC
                LIMIT -1 OFFSET ?1
            )
            "#,
            params![max_rows as i64],
        )?;
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_etag_entries_batch_returns_stored_entries() {
        let db = Database::open_in_memory().unwrap();
        db.save_etag("https://api/x", "W/1", "{\"a\":1}", 1)
            .unwrap();
        let hits = db
            .get_etag_entries_batch(&[
                "https://api/x".to_string(),
                "https://api/x".to_string(),
                "https://api/y".to_string(),
            ])
            .unwrap();
        assert_eq!(hits.len(), 1);
        let entry = &hits["https://api/x"];
        assert_eq!(entry.etag, "W/1");
        assert_eq!(entry.payload_json, "{\"a\":1}");
        assert_eq!(entry.last_checked_at, 1);
    }

    #[test]
    fn seed_repo_payloads_never_overwrites_non_empty_etag() {
        let db = Database::open_in_memory().unwrap();
        let tagged = "https://api.github.com/repos/a/tagged";
        let untagged = "https://api.github.com/repos/a/untagged";
        let absent = "https://api.github.com/repos/a/absent";

        db.save_etag(tagged, "W/\"e1\"", "{\"stars\":10}", 100)
            .unwrap();
        db.seed_repo_payloads_batch(&[(untagged.to_string(), "{\"stars\":1}".to_string())], 50)
            .unwrap();

        db.seed_repo_payloads_batch(
            &[
                (tagged.to_string(), "{\"stars\":99}".to_string()),
                (untagged.to_string(), "{\"stars\":2}".to_string()),
                (absent.to_string(), "{\"stars\":3}".to_string()),
            ],
            200,
        )
        .unwrap();

        let entries = db
            .get_etag_entries_batch(&[tagged.to_string(), untagged.to_string(), absent.to_string()])
            .unwrap();
        let tagged_entry = &entries[tagged];
        assert_eq!(tagged_entry.etag, "W/\"e1\"");
        assert_eq!(tagged_entry.payload_json, "{\"stars\":10}");
        assert_eq!(tagged_entry.last_checked_at, 100);

        let untagged_entry = &entries[untagged];
        assert_eq!(untagged_entry.etag, "");
        assert_eq!(untagged_entry.payload_json, "{\"stars\":2}");
        assert_eq!(untagged_entry.last_checked_at, 200);

        let absent_entry = &entries[absent];
        assert_eq!(absent_entry.etag, "");
        assert_eq!(absent_entry.payload_json, "{\"stars\":3}");
        assert_eq!(absent_entry.last_checked_at, 200);
    }
}
