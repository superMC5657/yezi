//! 本地库发布信息只叠加在目录投影上，不改变草稿、备份或用户编辑时间。
use crate::Database;
use rusqlite::{params, Result};
use std::collections::HashMap;
use yezi_model::{catalog_models::CatalogItem, date_utils};

#[derive(Debug, PartialEq, Eq)]
pub struct LocalRelease {
    pub id: String,
    pub stars: u64,
    pub forks: u64,
    pub tag: Option<String>,
    pub released_at: Option<String>,
    pub published_at: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LocalReleaseSnapshot {
    pub day: String,
    pub tag: Option<String>,
    pub stars: u64,
    pub forks: u64,
}

impl Database {
    pub fn expire_detail_for_asset(
        &self,
        id: &str,
        tag: &str,
        name: &str,
        digest: &str,
    ) -> Result<()> {
        self.exec_write(
            "UPDATE app_details SET cached_at=0 WHERE app_id=?1 AND latest_version=?2
             AND cached_at>0 AND NOT EXISTS (
               SELECT 1 FROM json_each(CASE WHEN json_valid(releases_json) THEN releases_json END)
               WHERE json_extract(value,'$.name')=?3 AND lower(json_extract(value,'$.sha256'))=?4
             )",
            params![id, tag, name, digest],
        )?;
        Ok(())
    }

    pub fn pending_local_releases(&self, cycle: &str) -> Result<Vec<String>> {
        self.query_vec(
            "SELECT a.id FROM custom_apps a LEFT JOIN local_release_cache c ON a.id = c.app_id
             WHERE a.archived=0 AND a.status IN ('collected','local_collected','submitted')
               AND (c.cycle_day IS NULL OR c.cycle_day < ?1) ORDER BY a.id",
            [cycle],
            |row| row.get(0),
        )
    }

    /// 初次写入保留目录统计，空同步日仍允许当日刷新。
    pub fn patch_local_release_version(
        &self,
        id: &str,
        tag: Option<&str>,
        date: Option<&str>,
        started: i64,
        stats: (u64, u64),
    ) -> Result<bool> {
        let changed = self.exec_write(
            "INSERT INTO local_release_cache(app_id,cycle_day,checked_at,stars,forks,tag,released_at)
             SELECT id,'',?4,?5,?6,?2,?3 FROM custom_apps WHERE id=?1 AND archived=0
               AND status IN ('collected','local_collected','submitted')
             ON CONFLICT(app_id) DO UPDATE SET tag=?2,released_at=?3,checked_at=?4
             WHERE local_release_cache.checked_at<=?4",
            params![id, tag, date, started, stats.0,stats.1],
        )?;
        Ok(changed > 0)
    }

    /// 同一仓库每个同步日只写一次，日期用于识别详情请求期间提交的发布快照。
    pub fn local_release_snapshot(&self, id: &str) -> Result<Option<LocalReleaseSnapshot>> {
        self.query_row_opt_cached(
            "SELECT cycle_day,tag,stars,forks FROM local_release_cache WHERE app_id=?1",
            [id],
            |row| {
                Ok(LocalReleaseSnapshot {
                    day: row.get(0)?,
                    tag: row.get(1)?,
                    stars: row.get(2)?,
                    forks: row.get(3)?,
                })
            },
        )
    }

    /// 只更新发布信息，不推进目录版本：收录成员没有变化，进行中的详情请求不必作废。
    /// 调用方在同一事务内核对目录版本。
    pub fn save_local_releases_in_tx(
        &self,
        rows: &[LocalRelease],
        day: &str,
        checked_at: i64,
    ) -> Result<bool> {
        self.save_local_releases_with_ids(rows, day, checked_at, &HashMap::new())
    }

    pub fn save_local_stats_in_tx(&self, id: &str, stars: u64, forks: u64) -> Result<()> {
        self.require_transaction()?;
        self.exec_write(
            "INSERT OR REPLACE INTO local_release_stats(app_id,stars,forks) VALUES(?1,?2,?3)",
            params![id, stars, forks],
        )?;
        Ok(())
    }

    pub fn save_local_releases_with_ids(
        &self,
        rows: &[LocalRelease],
        day: &str,
        checked_at: i64,
        release_ids: &HashMap<String, String>,
    ) -> Result<bool> {
        let mut saved = Vec::new();
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO local_release_cache(app_id,cycle_day,checked_at,stars,forks,tag,released_at)
             SELECT id,?2,?3,?4,?5,?6,?7 FROM custom_apps WHERE id=?1 AND archived=0
                AND status IN ('collected','local_collected','submitted')
             ON CONFLICT(app_id) DO UPDATE SET cycle_day=excluded.cycle_day,checked_at=excluded.checked_at,
                stars=excluded.stars,forks=excluded.forks,tag=excluded.tag,released_at=excluded.released_at
             WHERE local_release_cache.cycle_day < excluded.cycle_day AND local_release_cache.checked_at <= excluded.checked_at")?;
        for row in rows {
            if stmt.execute(params![
                row.id,
                day,
                checked_at,
                row.stars,
                row.forks,
                row.tag,
                row.released_at
            ])? > 0
            {
                self.exec_write("DELETE FROM local_release_stats WHERE app_id=?1", [&row.id])?;
                saved.push(row);
            }
        }
        if saved.is_empty() {
            return Ok(false);
        }
        let ids: Vec<_> = saved.iter().map(|r| r.id.clone()).collect();
        let rest = self.newer_local_rest_releases(&ids)?;
        for row in saved {
            let evidence = crate::release_evidence::ReleaseEvidence {
                release_id: release_ids.get(&row.id).cloned(),
                tag: row.tag.clone(),
                published_at: row.published_at,
                ..Default::default()
            };
            if let Some((tag, _)) = rest.get(&row.id) {
                self.expire_app_detail_if_version_differs(&row.id, tag)?;
            } else {
                self.confirm_release(&row.id, &evidence, checked_at)?;
            }
        }
        Ok(true)
    }

    // 同一仓库的原始大小写和小写 URL 可同时存在。按时间升序收集，最后一份有效载荷胜出。
    fn newer_local_rest_releases(
        &self,
        ids: &[String],
    ) -> Result<HashMap<String, (String, String)>> {
        let rows = self.query_in_chunks(
            ids,
            |keys| {
                format!(
                    "SELECT a.id, e.payload_json, e.endpoint_url, e.repo_id FROM custom_apps a
             LEFT JOIN split_release_sources s ON s.app_id=a.id
             JOIN api_etag_cache e ON e.repo_id=COALESCE(s.target,a.id)
             LEFT JOIN local_release_cache c ON c.app_id=a.id
             WHERE a.id IN ({keys})
               AND e.endpoint_url LIKE '%/releases/latest'
               AND (c.checked_at IS NULL OR e.last_checked_at>c.checked_at)
             ORDER BY e.last_checked_at, e.endpoint_url"
                )
            },
            |r| {
                let id: String = r.get(0)?;
                let target: String = r.get(3)?;
                let Some((owner, repo)) = target.split_once('/') else {
                    return Ok(None);
                };
                let url = yezi_model::github_meta::github_latest_release_endpoint(owner, repo);
                if !url.eq_ignore_ascii_case(&r.get::<_, String>(2)?) {
                    return Ok(None);
                }
                Ok(cached_release(&r.get::<_, String>(1)?).map(|release| (id, release)))
            },
        )?;
        Ok(rows.into_iter().flatten().collect())
    }

    pub fn list_local_library_items(&self) -> Result<Vec<CatalogItem>> {
        let entries = self.list_local_library_apps()?;
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<_> = entries.iter().map(|e| e.item.id.clone()).collect();
        let mut rest = self.newer_local_rest_releases(&ids)?;
        let mut cache: std::collections::HashMap<_, _> = self
            .query_vec(
                "SELECT app_id,stars,forks,tag,released_at FROM local_release_cache",
                [],
                |r| {
                    let row = LocalRelease {
                        id: r.get(0)?,
                        stars: r.get(1)?,
                        forks: r.get(2)?,
                        tag: r.get(3)?,
                        released_at: r.get(4)?,
                        published_at: None,
                    };
                    Ok((row.id.clone(), row))
                },
            )?
            .into_iter()
            .collect();
        let stats: HashMap<String, (u64, u64)> = self
            .query_vec(
                "SELECT app_id,stars,forks FROM local_release_stats",
                [],
                |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))),
            )?
            .into_iter()
            .collect();
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut item = entry.item;
            if let Some(snapshot) = cache.remove(&item.id) {
                item.stars = snapshot.stars;
                item.forks = snapshot.forks;
                if let Some(tag) = snapshot.tag {
                    item.default_version = tag;
                }
                item.released_at = snapshot.released_at;
            }
            if let Some((tag, date)) = rest.remove(&item.id) {
                item.default_version = tag;
                item.released_at = Some(date);
            }
            if let Some(&(stars, forks)) = stats.get(&item.id) {
                item.stars = stars;
                item.forks = forks;
            }
            items.push(item);
        }
        Ok(items)
    }
}

pub fn cached_release(payload: &str) -> Option<(String, String)> {
    #[derive(serde::Deserialize)]
    struct Release {
        tag_name: String,
        published_at: String,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        draft: bool,
    }
    let r: Release = serde_json::from_str(payload).ok()?;
    if r.draft || r.prerelease || r.tag_name.trim().is_empty() {
        return None;
    }
    let ms = date_utils::parse_iso_timestamp_ms(&r.published_at)?;
    Some((
        r.tag_name.trim().to_owned(),
        date_utils::format_epoch_secs_ymd(ms.div_euclid(1000)),
    ))
}
