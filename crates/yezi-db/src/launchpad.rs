use super::{clean, now_secs, Database};
use rusqlite::{params, Result};
use std::collections::HashMap;

/// 广场清单快照单条至多 512 KiB，超限拒绝落盘。
pub const LAUNCHPAD_FEED_CACHE_MAX_BYTES: usize = 512 * 1024;
/// 快照最多保留的行数（默认源 + 少量自定义源）。
pub const LAUNCHPAD_FEED_CACHE_MAX_ROWS: usize = 3;
/// 讨论与脉冲状态缓存最多保留的行数（按 `synced_at DESC` 裁剪）。
pub const LAUNCHPAD_DISCUSSION_CACHE_MAX_ROWS: usize = 500;
/// 快照离线保留期：14 天。
pub const LAUNCHPAD_SNAPSHOT_RETENTION_SECS: i64 = 14 * 86400;

fn feed_cutoff(now: i64) -> i64 {
    now.saturating_sub(LAUNCHPAD_SNAPSHOT_RETENTION_SECS)
}

#[derive(Default)]
pub(crate) struct FeedOrder {
    started: u64,
    committed: std::cell::Cell<u64>,
}

/// 同一清单源的请求按启动顺序排序，独立于账号、强刷和目录版本。
pub struct FeedRequest {
    source: String,
    serial: u64,
}

/// 单条广场讨论与源仓脉冲持久化状态（与 `catalog_apps` / `custom_apps` 物理隔离）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchpadDiscussionState {
    pub discussion_repo: String,
    pub discussion_number: u64,
    pub node_id: String,
    pub upvote_count: u64,
    pub comments_count: Option<u64>,
    pub viewer_has_upvoted: Option<bool>,
    pub stars: Option<u64>,
    pub forks: Option<u64>,
    pub latest_version: Option<String>,
    pub synced_at: i64,
    pub repo_synced_at: i64,
}

/// 讨论与脉冲写入载荷（支持局部或全量刷新）。
#[derive(Debug, Clone)]
pub struct LaunchpadDiscussionUpsert {
    pub discussion_repo: String,
    pub discussion_number: u64,
    pub node_id: Option<String>,
    pub upvote_count: u64,
    /// `true` 表示来自 GraphQL 或显式 `upvote_count` 字段的权威计数；
    /// `false` 表示匿名 REST `+1` Reaction 兜底或未取回讨论字段（只作下界，不将原生顶帖冲零）。
    pub authoritative_upvotes: bool,
    /// `Some(n)` 写入最新评论总数；`None` 保留库内或静态清单原值（局部失败不冲零）。
    pub comments_count: Option<u64>,
    /// `Some(b)` 写入本人顶帖态；`None` 保留库内原值（匿名刷新不抹除或伪造）。
    pub viewer_has_upvoted: Option<bool>,
    pub stars: Option<u64>,
    pub forks: Option<u64>,
    pub latest_version: Option<String>,
    pub synced_at: i64,
}

#[derive(Debug, Clone, Default)]
struct ManifestDiscussionBaseline {
    node_id: String,
    upvotes: u64,
    comments: Option<u64>,
}

// Filter to the newest feeds before filtering by project/discussion. Older
// cached feeds must not win merely because the newest three lack the project.
const TOP_FEEDS: &str = "WITH feeds AS (
    SELECT source_url, cached_at, rowid AS feed_order FROM launchpad_feed_cache
    WHERE cached_at > ?2
    ORDER BY cached_at DESC, feed_order ASC LIMIT ?1
)";
const BASELINE_ORDER: &str =
    "ORDER BY f.cached_at DESC, f.feed_order ASC, b.item_order ASC LIMIT 1";

fn resolve_node_id(
    incoming: Option<&str>,
    prev: Option<&LaunchpadDiscussionState>,
    baseline: Option<&ManifestDiscussionBaseline>,
) -> String {
    incoming
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| prev.map(|p| p.node_id.clone()).filter(|s| !s.is_empty()))
        .or_else(|| baseline.map(|b| b.node_id.clone()))
        .unwrap_or_default()
}

fn clean_version(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("latest"))
        .map(str::to_string)
}

fn norm_discussion_key(repo: &str, number: u64) -> Option<(String, i64)> {
    if number == 0 || number > i64::MAX as u64 {
        return None;
    }
    let key = clean(repo).to_ascii_lowercase();
    let mut parts = key.split('/');
    let (Some(owner), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    if owner.is_empty() || name.is_empty() {
        return None;
    }
    Some((key, number as i64))
}

/// 讨论脉冲表的规范键 `(小写 owner/repo, number)`；与 `get_launchpad_discussion_states_batch`
/// 返回映射的键同口径，非法坐标或编号为 0 返回 `None`。
pub fn discussion_state_key(repo: &str, number: u64) -> Option<(String, u64)> {
    norm_discussion_key(repo, number).map(|(r, n)| (r, n as u64))
}

fn row_to_discussion_state(row: &rusqlite::Row<'_>) -> Result<LaunchpadDiscussionState> {
    let number: i64 = row.get(1)?;
    let upvotes: i64 = row.get(3)?;
    let comments: i64 = row.get(4)?;
    let upvoted_raw: Option<i64> = row.get(5)?;
    let stars_raw: Option<i64> = row.get(6)?;
    let forks_raw: Option<i64> = row.get(7)?;
    let latest_version: Option<String> = row.get(8)?;
    Ok(LaunchpadDiscussionState {
        discussion_repo: row.get(0)?,
        discussion_number: number.max(0) as u64,
        node_id: row.get(2)?,
        upvote_count: upvotes.max(0) as u64,
        // Legacy NOT NULL default 0 also meant "not fetched". Reserve -1 for
        // verified empty (legacy readers clamp it to 0); no schema migration.
        comments_count: match comments {
            -1 => Some(0),
            n if n > 0 => Some(n as u64),
            _ => None,
        },
        viewer_has_upvoted: upvoted_raw.map(|v| v != 0),
        stars: stars_raw.map(|v| v.max(0) as u64),
        forks: forks_raw.map(|v| v.max(0) as u64),
        latest_version: latest_version.filter(|v| !v.trim().is_empty()),
        synced_at: row.get(9)?,
        repo_synced_at: row.get(10)?,
    })
}

impl Database {
    pub fn begin_launchpad_feed_request(&mut self, source_url: &str) -> FeedRequest {
        let source = clean(source_url).to_owned();
        let order = self.launchpad_loads.entry(source.clone()).or_default();
        order.started += 1;
        FeedRequest {
            source,
            serial: order.started,
        }
    }

    /// 在同一数据库锁内仲裁并提交快照和 ETag。失败或取消的请求不阻止其他成功结果落库。
    pub fn commit_launchpad_feed_request(
        &self,
        request: FeedRequest,
        write: impl FnOnce(&Database, &str) -> Result<bool>,
    ) -> Result<bool> {
        let Some(order) = self.launchpad_loads.get(&request.source) else {
            return Ok(false);
        };
        if order.committed.get() >= request.serial {
            return Ok(false);
        }
        let written = self.with_immediate_transaction(|| write(self, &request.source))?;
        if written {
            order.committed.set(request.serial);
        }
        Ok(written)
    }

    /// 只返回未满 14 天的快照，读取不依赖后台清理的运行时间。
    pub fn get_launchpad_feed_cache(&self, source_url: &str) -> Result<Option<(String, i64)>> {
        self.launchpad_feed_cache_at(source_url, now_secs())
    }

    fn launchpad_feed_cache_at(&self, source_url: &str, now: i64) -> Result<Option<(String, i64)>> {
        let key = clean(source_url);
        if key.is_empty() {
            return Ok(None);
        }
        self.query_row_opt_cached(
            "SELECT payload_json, cached_at FROM launchpad_feed_cache
             WHERE source_url = ?1 AND cached_at > ?2",
            params![key, feed_cutoff(now)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// 写入（覆盖）某清单源快照；载荷超过 `LAUNCHPAD_FEED_CACHE_MAX_BYTES` 时拒绝。
    pub fn save_launchpad_feed_cache(&self, source_url: &str, payload_json: &str) -> Result<()> {
        let key = clean(source_url);
        if key.is_empty() || payload_json.is_empty() {
            return Ok(());
        }
        if payload_json.len() > LAUNCHPAD_FEED_CACHE_MAX_BYTES {
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "launchpad_feed_payload_too_large",
                ),
            )));
        }
        self.in_write_scope(|| {
            self.exec_write(
                "INSERT INTO launchpad_feed_cache (source_url, payload_json, payload_bytes, cached_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(source_url) DO UPDATE SET
                    payload_json = excluded.payload_json,
                    payload_bytes = excluded.payload_bytes,
                    cached_at = excluded.cached_at",
                params![key, payload_json, payload_json.len() as i64, now_secs()],
            )?;
            self.exec_write("DELETE FROM launchpad_feed_baselines WHERE feed_key=?1", [key])?;
            self.index_launchpad_feed(key, payload_json)
        })
    }

    pub(crate) fn backfill_launchpad_feed_baselines(&self) -> Result<()> {
        self.require_transaction()?;
        let mut stmt = self
            .conn
            .prepare("SELECT source_url, payload_json FROM launchpad_feed_cache")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            self.index_launchpad_feed(&row.get::<_, String>(0)?, &row.get::<_, String>(1)?)?;
        }
        Ok(())
    }

    fn index_launchpad_feed(&self, key: &str, payload_json: &str) -> Result<()> {
        let Ok(manifest) = yezi_model::launchpad_models::parse_manifest(payload_json) else {
            return Ok(()); // historically invalid/unsupported feeds were skipped at read time
        };
        for (order, item) in manifest.items.into_iter().enumerate() {
            let Some((repo, num)) =
                norm_discussion_key(&item.discussion_repo, item.discussion_number)
            else {
                continue;
            };
            let forge = item.forge.trim();
            let repo_id = if forge.is_empty() || forge.eq_ignore_ascii_case("github") {
                yezi_model::launchpad_models::canonical_id(&item.id)
            } else {
                None
            };
            self.exec_write(
                "INSERT INTO launchpad_feed_baselines (feed_key,item_order,repo_id,discussion_repo,
                 discussion_number,node_id,base_upvotes,base_comments,base_stars,base_forks,latest_version)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![key, order as i64, repo_id, repo, num, item.discussion_node_id.as_deref().unwrap_or(""),
                    item.discussion_upvotes as i64, item.snapshot_comments_count().map(|n| n as i64),
                    item.stars as i64, item.forks as i64, clean_version(Some(&item.latest_version))],
            )?;
        }
        Ok(())
    }

    /// 刷新快照时间戳（304 命中时调用，延长离线窗口而不重写载荷）。
    pub fn touch_launchpad_feed_cache(&self, source_url: &str) -> Result<bool> {
        let key = clean(source_url);
        if key.is_empty() {
            return Ok(false);
        }
        let now = now_secs();
        Ok(self.exec_write(
            "UPDATE launchpad_feed_cache SET cached_at = ?2 WHERE source_url = ?1 AND cached_at > ?3",
            params![key, now, feed_cutoff(now)],
        )? != 0)
    }

    /// 读取单条讨论脉冲缓存。
    pub fn get_launchpad_discussion_state(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
    ) -> Result<Option<LaunchpadDiscussionState>> {
        let Some((repo_key, num)) = norm_discussion_key(discussion_repo, discussion_number) else {
            return Ok(None);
        };
        self.query_row_opt_cached(
            r#"
                SELECT discussion_repo, discussion_number, node_id, upvote_count, comments_count,
                       viewer_has_upvoted, stars, forks, latest_version, synced_at, repo_synced_at
                FROM launchpad_discussion_cache
                WHERE discussion_repo = ?1 AND discussion_number = ?2
                LIMIT 1
                "#,
            params![repo_key, num],
            row_to_discussion_state,
        )
    }

    /// 批量读取讨论脉冲缓存，键为 `(小写 discussion_repo, discussion_number)`。
    pub fn get_launchpad_discussion_states_batch(
        &self,
        keys: &[(String, u64)],
    ) -> Result<HashMap<(String, u64), LaunchpadDiscussionState>> {
        let normalized: Vec<(String, i64)> = keys
            .iter()
            .filter_map(|(r, n)| norm_discussion_key(r, *n))
            .collect();
        if normalized.is_empty() {
            return Ok(HashMap::new());
        }
        let mut out = HashMap::with_capacity(normalized.len());
        for chunk in normalized.chunks(super::BATCH_CHUNK / 2) {
            let pairs = vec!["(?,?)"; chunk.len()].join(",");
            let sql = format!("SELECT discussion_repo, discussion_number, node_id, upvote_count, comments_count,
                    viewer_has_upvoted, stars, forks, latest_version, synced_at, repo_synced_at
                FROM launchpad_discussion_cache WHERE (discussion_repo,discussion_number) IN (VALUES {pairs})");
            let args = chunk.iter().flat_map(|(repo, num)| {
                [repo as &dyn rusqlite::ToSql, num as &dyn rusqlite::ToSql]
            });
            for state in self.query_vec_uncached(
                &sql,
                rusqlite::params_from_iter(args),
                row_to_discussion_state,
            )? {
                out.insert(
                    (state.discussion_repo.clone(), state.discussion_number),
                    state,
                );
            }
        }
        Ok(out)
    }

    /// 从本地 `launchpad_feed_cache` 查找某讨论对应的静态基线（用于首次局部写时不从 0 起跳）。
    fn manifest_baseline_for_discussion(
        &self,
        repo_key: &str,
        number: u64,
    ) -> Option<ManifestDiscussionBaseline> {
        self.query_row_opt_cached(
            &format!(
                "{TOP_FEEDS}
                SELECT b.node_id, b.base_upvotes, b.base_comments
                FROM feeds f JOIN launchpad_feed_baselines b ON b.feed_key=f.source_url
                WHERE b.discussion_repo=?3 AND b.discussion_number=?4 {BASELINE_ORDER}"
            ),
            params![
                LAUNCHPAD_FEED_CACHE_MAX_ROWS as i64,
                feed_cutoff(now_secs()),
                repo_key,
                number as i64
            ],
            |r| {
                let node_id: String = r.get(0)?;
                Ok(ManifestDiscussionBaseline {
                    node_id: node_id.trim().to_owned(),
                    upvotes: r.get::<_, i64>(1)? as u64,
                    comments: r.get::<_, Option<i64>>(2)?.map(|n| n as u64),
                })
            },
        )
        .ok()
        .flatten()
    }

    fn prev_and_baseline(
        &self,
        repo_key: &str,
        number: u64,
        need_baseline: bool,
    ) -> Result<(
        Option<LaunchpadDiscussionState>,
        Option<ManifestDiscussionBaseline>,
    )> {
        let prev = self.get_launchpad_discussion_state(repo_key, number)?;
        let baseline = if prev.is_none() && need_baseline {
            self.manifest_baseline_for_discussion(repo_key, number)
        } else {
            None
        };
        Ok((prev, baseline))
    }

    /// 合并写入单条讨论与源仓脉冲状态。
    pub fn upsert_launchpad_discussion_state(&self, inc: &LaunchpadDiscussionUpsert) -> Result<()> {
        self.merge_launchpad_discussion_state(inc, 0).map(|_| ())
    }

    /// 不完整的页只能否定小于下界的旧数，不能把下界当成总数。
    pub fn merge_launchpad_discussion_state(
        &self,
        inc: &LaunchpadDiscussionUpsert,
        minimum: u64,
    ) -> Result<Option<u64>> {
        let Some((repo_key, num)) =
            norm_discussion_key(&inc.discussion_repo, inc.discussion_number)
        else {
            return Ok(None);
        };
        let (prev, baseline) = self.prev_and_baseline(
            &repo_key,
            inc.discussion_number,
            !inc.authoritative_upvotes || inc.comments_count.is_none(),
        )?;
        let prev_ref = prev.as_ref();
        let base_ref = baseline.as_ref();
        let upvote_count = if inc.authoritative_upvotes {
            inc.upvote_count
        } else {
            let floor = prev_ref
                .map(|p| p.upvote_count)
                .or_else(|| base_ref.map(|b| b.upvotes))
                .unwrap_or(0);
            floor.max(inc.upvote_count)
        };
        let comments_count = inc
            .comments_count
            .or_else(|| prev_ref.and_then(|p| p.comments_count))
            .or_else(|| base_ref.and_then(|b| b.comments))
            .filter(|&count| count >= minimum);
        let has_disc_update =
            inc.authoritative_upvotes || inc.comments_count.is_some() || minimum > 0;
        let has_repo_stats =
            inc.stars.is_some() || inc.forks.is_some() || inc.latest_version.is_some();
        let synced_at = if has_disc_update {
            inc.synced_at
        } else {
            prev_ref.map(|p| p.synced_at).unwrap_or(0)
        };
        let repo_synced_at = if has_repo_stats {
            inc.synced_at
        } else {
            prev_ref.map(|p| p.repo_synced_at).unwrap_or(0)
        };
        let st = LaunchpadDiscussionState {
            discussion_repo: repo_key,
            discussion_number: num as u64,
            node_id: resolve_node_id(inc.node_id.as_deref(), prev_ref, base_ref),
            upvote_count,
            comments_count,
            viewer_has_upvoted: inc
                .viewer_has_upvoted
                .or_else(|| prev_ref.and_then(|p| p.viewer_has_upvoted)),
            stars: inc.stars.or_else(|| prev_ref.and_then(|p| p.stars)),
            forks: inc.forks.or_else(|| prev_ref.and_then(|p| p.forks)),
            latest_version: clean_version(inc.latest_version.as_deref())
                .or_else(|| prev_ref.and_then(|p| p.latest_version.clone())),
            synced_at,
            repo_synced_at,
        };
        self.write_discussion_state(&st)?;
        Ok(comments_count)
    }

    /// 顶帖变更即时落盘（保留库内或静态清单已有的评论数与源仓统计）。
    pub fn record_launchpad_upvote(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        node_id: &str,
        upvote_count: u64,
        viewer_has_upvoted: bool,
        now: i64,
    ) -> Result<()> {
        let Some((repo_key, num)) = norm_discussion_key(discussion_repo, discussion_number) else {
            return Ok(());
        };
        let (prev, baseline) = self.prev_and_baseline(&repo_key, discussion_number, true)?;
        let prev_ref = prev.as_ref();
        let base_ref = baseline.as_ref();
        let st = LaunchpadDiscussionState {
            discussion_repo: repo_key,
            discussion_number: num as u64,
            node_id: resolve_node_id(Some(node_id), prev_ref, base_ref),
            upvote_count,
            comments_count: prev_ref
                .and_then(|p| p.comments_count)
                .or_else(|| base_ref.and_then(|b| b.comments)),
            viewer_has_upvoted: Some(viewer_has_upvoted),
            stars: prev_ref.and_then(|p| p.stars),
            forks: prev_ref.and_then(|p| p.forks),
            latest_version: prev_ref.and_then(|p| p.latest_version.clone()),
            synced_at: now,
            repo_synced_at: prev_ref.map(|p| p.repo_synced_at).unwrap_or(0),
        };
        self.write_discussion_state(&st)
    }

    pub fn record_launchpad_comment_added(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        node_id: Option<&str>,
        now: i64,
    ) -> Result<()> {
        self.record_launchpad_comment_with_minimum(
            discussion_repo,
            discussion_number,
            node_id,
            1,
            now,
        )
        .map(|_| ())
    }

    /// 已确认的新增只对可信基数累加。初次读取缺失或与已见行数冲突时仍然未知。
    pub fn record_launchpad_comment_with_minimum(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        node_id: Option<&str>,
        minimum: u64,
        now: i64,
    ) -> Result<Option<u64>> {
        let Some((repo_key, num)) = norm_discussion_key(discussion_repo, discussion_number) else {
            return Ok(None);
        };
        let (prev, baseline) = self.prev_and_baseline(&repo_key, discussion_number, true)?;
        let prev_ref = prev.as_ref();
        let base_ref = baseline.as_ref();
        let st = LaunchpadDiscussionState {
            discussion_repo: repo_key,
            discussion_number: num as u64,
            node_id: resolve_node_id(node_id, prev_ref, base_ref),
            upvote_count: prev_ref
                .map(|p| p.upvote_count)
                .or_else(|| base_ref.map(|b| b.upvotes))
                .unwrap_or(0),
            comments_count: prev_ref
                .and_then(|p| p.comments_count)
                .and_then(|n| n.checked_add(1))
                .filter(|&n| n >= minimum),
            viewer_has_upvoted: prev_ref.and_then(|p| p.viewer_has_upvoted),
            stars: prev_ref.and_then(|p| p.stars),
            forks: prev_ref.and_then(|p| p.forks),
            latest_version: prev_ref.and_then(|p| p.latest_version.clone()),
            synced_at: now,
            repo_synced_at: prev_ref.map(|p| p.repo_synced_at).unwrap_or(0),
        };
        self.write_discussion_state(&st)?;
        Ok(st.comments_count)
    }

    /// Star / 取消 Star 时同步微调广场绑定讨论行的缓存星数，保证断网重启也不回退。
    pub fn adjust_launchpad_repo_stars(&self, owner: &str, repo: &str, delta: i64) -> Result<()> {
        if delta == 0 {
            return Ok(());
        }
        self.update_launchpad_repo_stars(owner, repo, |base| {
            (base as i128 + delta as i128).max(0) as u64
        })
    }

    /// Cache a GitHub count as-is, including zero, without changing the vote timestamp.
    pub fn set_launchpad_repo_stars(&self, owner: &str, repo: &str, stars: u64) -> Result<()> {
        self.update_launchpad_repo_stars(owner, repo, |_| stars)
    }

    fn update_launchpad_repo_stars(
        &self,
        owner: &str,
        repo: &str,
        update: impl FnOnce(u64) -> u64,
    ) -> Result<()> {
        let target_id = format!(
            "{}/{}",
            clean(owner).to_ascii_lowercase(),
            clean(repo).to_ascii_lowercase()
        );
        self.in_write_scope(|| {
            let now = now_secs();
            let baseline = self.query_row_opt_cached(
                &format!(
                    "{TOP_FEEDS}
                    SELECT b.discussion_repo, b.discussion_number, b.node_id, b.base_upvotes,
                           b.base_comments, b.base_stars, b.base_forks, b.latest_version
                    FROM feeds f JOIN launchpad_feed_baselines b ON b.feed_key=f.source_url
                    WHERE b.repo_id=?3 {BASELINE_ORDER}"
                ),
                params![
                    LAUNCHPAD_FEED_CACHE_MAX_ROWS as i64,
                    feed_cutoff(now),
                    target_id
                ],
                |r| {
                    Ok(LaunchpadDiscussionState {
                        discussion_repo: r.get(0)?,
                        discussion_number: r.get::<_, i64>(1)? as u64,
                        node_id: r.get(2)?,
                        upvote_count: r.get::<_, i64>(3)? as u64,
                        comments_count: r.get::<_, Option<i64>>(4)?.map(|n| n as u64),
                        stars: Some(r.get::<_, i64>(5)? as u64),
                        forks: Some(r.get::<_, i64>(6)? as u64),
                        latest_version: r.get(7)?,
                        viewer_has_upvoted: None,
                        synced_at: 0,
                        repo_synced_at: now,
                    })
                },
            )?;
            if let Some(mut st) = baseline {
                if let Some(prev) =
                    self.get_launchpad_discussion_state(&st.discussion_repo, st.discussion_number)?
                {
                    if !prev.node_id.is_empty() {
                        st.node_id = prev.node_id;
                    }
                    st.upvote_count = prev.upvote_count;
                    st.comments_count = prev.comments_count;
                    st.viewer_has_upvoted = prev.viewer_has_upvoted;
                    st.stars = prev.stars.or(st.stars);
                    st.forks = prev.forks.or(st.forks);
                    st.latest_version = prev.latest_version.or(st.latest_version);
                    st.synced_at = prev.synced_at;
                }
                st.stars = Some(update(st.stars.unwrap_or(0)));
                self.write_discussion_state(&st)?;
            }
            Ok(())
        })
    }

    /// 登出时清除本人顶帖态，保留公开讨论与星数计数。
    pub fn clear_launchpad_viewer_upvotes(&self) -> Result<()> {
        self.exec_write(
            "UPDATE launchpad_discussion_cache SET viewer_has_upvoted = NULL WHERE viewer_has_upvoted IS NOT NULL",
            [],
        )?;
        Ok(())
    }

    fn write_discussion_state(&self, st: &LaunchpadDiscussionState) -> Result<()> {
        self.exec_write(
            r#"
            INSERT INTO launchpad_discussion_cache (
                discussion_repo, discussion_number, node_id, upvote_count, comments_count,
                viewer_has_upvoted, stars, forks, latest_version, synced_at, repo_synced_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(discussion_repo, discussion_number) DO UPDATE SET
                node_id = excluded.node_id,
                upvote_count = excluded.upvote_count,
                comments_count = excluded.comments_count,
                viewer_has_upvoted = excluded.viewer_has_upvoted,
                stars = excluded.stars,
                forks = excluded.forks,
                latest_version = excluded.latest_version,
                synced_at = excluded.synced_at,
                repo_synced_at = excluded.repo_synced_at
            "#,
            params![
                st.discussion_repo,
                st.discussion_number as i64,
                st.node_id,
                st.upvote_count as i64,
                match st.comments_count {
                    Some(0) => -1,
                    Some(n) => i64::try_from(n).unwrap_or(0),
                    None => 0,
                },
                st.viewer_has_upvoted.map(i64::from),
                st.stars.map(|v| v as i64),
                st.forks.map(|v| v as i64),
                st.latest_version.as_deref(),
                st.synced_at,
                st.repo_synced_at,
            ],
        )?;
        Ok(())
    }

    /// 清扫超过 14 天离线窗口的快照与讨论脉冲行，并限制容量上限。
    pub fn prune_launchpad_feed_cache(&self, now: i64) -> Result<usize> {
        let cutoff = feed_cutoff(now);
        let expired = self.conn.execute(
            "DELETE FROM launchpad_feed_cache WHERE cached_at <= ?1",
            params![cutoff],
        )?;
        let overflow = self.conn.execute(
            r#"
            DELETE FROM launchpad_feed_cache
            WHERE source_url NOT IN (
                SELECT source_url FROM launchpad_feed_cache
                ORDER BY cached_at DESC, source_url ASC
                LIMIT ?1
            )
            "#,
            params![LAUNCHPAD_FEED_CACHE_MAX_ROWS as i64],
        )?;
        let disc_expired = self.conn.execute(
            "DELETE FROM launchpad_discussion_cache WHERE MAX(synced_at, repo_synced_at) <= ?1",
            params![cutoff],
        )?;
        let disc_overflow = self.conn.execute(
            r#"
            DELETE FROM launchpad_discussion_cache
            WHERE rowid NOT IN (
                SELECT rowid FROM launchpad_discussion_cache
                ORDER BY MAX(synced_at, repo_synced_at) DESC, discussion_repo ASC, discussion_number ASC
                LIMIT ?1
            )
            "#,
            params![LAUNCHPAD_DISCUSSION_CACHE_MAX_ROWS as i64],
        )?;
        Ok(expired + overflow + disc_expired + disc_overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_get_roundtrip_and_oversize_rejected() {
        let db = Database::open_in_memory().unwrap();
        db.save_launchpad_feed_cache("https://x/launchpad.json", "{\"version\":1}")
            .unwrap();
        let (payload, _) = db
            .get_launchpad_feed_cache("https://x/launchpad.json")
            .unwrap()
            .unwrap();
        assert_eq!(payload, "{\"version\":1}");

        let huge = "x".repeat(LAUNCHPAD_FEED_CACHE_MAX_BYTES + 1);
        assert!(db.save_launchpad_feed_cache("https://y", &huge).is_err());
        assert!(db.get_launchpad_feed_cache("https://y").unwrap().is_none());
    }

    #[test]
    fn expired_feed_is_unavailable_before_maintenance() {
        let db = Database::open_in_memory().unwrap();
        let feed = r#"{"version":1,"items":[{"id":"o/r","discussion_repo":"board/feed","discussion_number":7}]}"#;
        db.save_launchpad_feed_cache("feed", feed).unwrap();
        let at = now_secs() - 14 * 86400;
        db.exec_write("UPDATE launchpad_feed_cache SET cached_at=?1", [at])
            .unwrap();
        for (age, visible) in [(1_209_599, true), (1_209_600, false), (1_209_601, false)] {
            assert_eq!(
                db.launchpad_feed_cache_at("feed", at + age)
                    .unwrap()
                    .is_some(),
                visible
            );
        }
        assert!(db.get_launchpad_feed_cache("feed").unwrap().is_none());
        assert!(db
            .manifest_baseline_for_discussion("board/feed", 7)
            .is_none());
        db.touch_launchpad_feed_cache("feed").unwrap();
        assert!(db.get_launchpad_feed_cache("feed").unwrap().is_none());
        assert_eq!(
            db.prune_launchpad_feed_cache(at + 14 * 86400 - 1).unwrap(),
            0
        );
        assert_eq!(db.prune_launchpad_feed_cache(at + 14 * 86400).unwrap(), 1);
    }

    #[test]
    fn prune_drops_overflow_rows_without_expiry() {
        let db = Database::open_in_memory().unwrap();
        let now = now_secs();
        for (i, url) in ["a", "b", "c", "d"].iter().enumerate() {
            db.conn
                .execute(
                    "INSERT INTO launchpad_feed_cache (source_url, payload_json, payload_bytes, cached_at) VALUES (?1, '{}', 2, ?2)",
                    params![url, now - 4 + i as i64],
                )
                .unwrap();
        }
        let removed = db.prune_launchpad_feed_cache(now).unwrap();
        assert_eq!(removed, 1);
        assert!(db.get_launchpad_feed_cache("a").unwrap().is_none());
        assert!(db.get_launchpad_feed_cache("d").unwrap().is_some());
    }

    #[test]
    fn legacy_unknown_zero_and_verified_empty_are_distinct_across_cache_reads() {
        let db = Database::open_in_memory().unwrap();
        db.conn.execute("INSERT INTO launchpad_discussion_cache (discussion_repo, discussion_number, synced_at) VALUES ('o/r', 7, 1)",[]).unwrap();
        let read = || {
            db.get_launchpad_discussion_state("o/r", 7)
                .unwrap()
                .unwrap()
                .comments_count
        };
        assert_eq!(read(), None);
        assert_eq!(
            db.record_launchpad_comment_with_minimum("o/r", 7, None, 1, 2)
                .unwrap(),
            None
        );
        db.upsert_launchpad_discussion_state(&LaunchpadDiscussionUpsert {
            discussion_repo: "o/r".into(),
            discussion_number: 7,
            node_id: None,
            upvote_count: 0,
            authoritative_upvotes: true,
            comments_count: Some(0),
            viewer_has_upvoted: None,
            stars: None,
            forks: None,
            latest_version: None,
            synced_at: 3,
        })
        .unwrap();
        db.record_launchpad_upvote("o/r", 7, "D_1", 4, true, 4)
            .unwrap();
        assert_eq!(read(), Some(0));
        assert_eq!(
            db.record_launchpad_comment_with_minimum("o/r", 7, None, 1, 5)
                .unwrap(),
            Some(1)
        );
        assert_eq!(read(), Some(1));
        assert_eq!(
            db.record_launchpad_comment_with_minimum("o/r", 7, None, 31, 6)
                .unwrap(),
            None
        );
        assert_eq!(read(), None);
    }

    #[test]
    fn discussion_state_persists_partial_mutations_and_clears_viewer_flag_on_logout() {
        let db = Database::open_in_memory().unwrap();
        db.save_launchpad_feed_cache(
            "https://x/launchpad.json",
            r#"{"version":1,"items":[{"id":"acme/hyper","owner":"acme","repo":"hyper","forge":"github",
                "discussion_repo":"superMC5657/yezi-launchpad","discussion_number":3,
                "discussion_node_id":"D_3","discussion_comments_count":2,"discussion_upvotes":4,"stars":10}]}"#,
        )
        .unwrap();

        // 首次局部顶帖：从静态快照继承已有评论数 2
        db.record_launchpad_upvote("superMC5657/yezi-launchpad", 3, "", 5, true, 200)
            .unwrap();
        let st = db
            .get_launchpad_discussion_state("supermc5657/yezi-launchpad", 3)
            .unwrap()
            .unwrap();
        assert_eq!(
            (st.upvote_count, st.comments_count, st.viewer_has_upvoted),
            (5, Some(2), Some(true))
        );
        assert_eq!(st.node_id, "D_3");

        // 发表评论：保留顶帖计数 5 与本人已顶态，评论数 +1 → 3
        db.record_launchpad_comment_added("superMC5657/yezi-launchpad", 3, None, 210)
            .unwrap();
        // 匿名非权威刷新（REST +1=0）不冲零已落盘的原生顶帖 5，也不虚增 repo_synced_at
        db.upsert_launchpad_discussion_state(&LaunchpadDiscussionUpsert {
            discussion_repo: "superMC5657/yezi-launchpad".to_string(),
            discussion_number: 3,
            node_id: None,
            upvote_count: 0,
            authoritative_upvotes: false,
            comments_count: Some(4),
            viewer_has_upvoted: None,
            stars: None,
            forks: None,
            latest_version: None,
            synced_at: 220,
        })
        .unwrap();
        let st = db
            .get_launchpad_discussion_state("supermc5657/yezi-launchpad", 3)
            .unwrap()
            .unwrap();
        assert_eq!(
            (st.upvote_count, st.comments_count, st.viewer_has_upvoted),
            (5, Some(4), Some(true))
        );
        assert_eq!(st.repo_synced_at, 0);

        // 局部仓库统计更新但 discussion 字段缺失（comments_count: None）时，保留已有评论数 4 与顶帖 5
        db.upsert_launchpad_discussion_state(&LaunchpadDiscussionUpsert {
            discussion_repo: "superMC5657/yezi-launchpad".to_string(),
            discussion_number: 3,
            node_id: None,
            upvote_count: 0,
            authoritative_upvotes: false,
            comments_count: None,
            viewer_has_upvoted: None,
            stars: Some(25),
            forks: Some(3),
            latest_version: Some("v0.5.0".to_string()),
            synced_at: 230,
        })
        .unwrap();
        let st = db
            .get_launchpad_discussion_state("supermc5657/yezi-launchpad", 3)
            .unwrap()
            .unwrap();
        assert_eq!((st.upvote_count, st.comments_count), (5, Some(4)));
        assert_eq!(
            (st.stars, st.forks, st.latest_version.as_deref()),
            (Some(25), Some(3), Some("v0.5.0"))
        );
        assert_eq!(st.synced_at, 220);
        assert_eq!(st.repo_synced_at, 230);

        // Star 微调 + 登出只清本人态
        db.adjust_launchpad_repo_stars("acme", "hyper", 1).unwrap();
        db.clear_launchpad_viewer_upvotes().unwrap();
        let st = db
            .get_launchpad_discussion_state("supermc5657/yezi-launchpad", 3)
            .unwrap()
            .unwrap();
        assert_eq!(st.stars, Some(26));
        assert_eq!(st.upvote_count, 5);
        assert_eq!(st.comments_count, Some(4));
        assert_eq!(st.viewer_has_upvoted, None);
    }
}

#[cfg(test)]
mod baseline_tests {
    use super::*;

    fn feed(number: u64, stars: u64) -> String {
        serde_json::json!({"version":1,"items":[{
            "id":"Example/Tool","owner":"Example","repo":"Tool",
            "discussion_repo":"Board/Feed","discussion_number":number,
            "discussion_node_id":" D_fixture ","discussion_upvotes":8,
            "discussion_comments_count":4,"stars":stars,"forks":12,"latest_version":" v2 "
        }]})
        .to_string()
    }

    #[test]
    fn interactions_follow_newest_feed_without_parsing_manifest_again() {
        let db = Database::open_in_memory().unwrap();
        let now = now_secs();
        for (key, offset, payload) in [
            ("oldest", 40, feed(1, 10)),
            ("newest-valid", 30, feed(2, 20)),
            ("invalid", 20, "not json".to_owned()),
            ("latest", 10, feed(3, 30)),
        ] {
            db.save_launchpad_feed_cache(key, &payload).unwrap();
            db.exec_write(
                "UPDATE launchpad_feed_cache SET cached_at=?2 WHERE source_url=?1",
                params![key, now - offset],
            )
            .unwrap();
        }
        // Keep the persisted index but make the body unreadable: first vote,
        // first comment, and Star must not depend on loading/parsing the body.
        db.exec_write(
            "UPDATE launchpad_feed_cache SET payload_json='deliberately unreadable' WHERE source_url='latest'", [],
        ).unwrap();
        db.record_launchpad_upvote("BOARD/feed", 3, "", 2, true, now)
            .unwrap();
        db.record_launchpad_comment_added("board/feed", 3, None, now)
            .unwrap();
        db.adjust_launchpad_repo_stars("EXAMPLE", "tool", 1)
            .unwrap();
        let observed = db
            .get_launchpad_discussion_state("board/feed", 3)
            .unwrap()
            .unwrap();
        assert_eq!(
            (observed.comments_count, observed.stars, observed.forks),
            (Some(5), Some(31), Some(12))
        );
        assert_eq!(observed.node_id, "D_fixture");
        assert_eq!(observed.latest_version.as_deref(), Some("v2"));
        assert!(db
            .manifest_baseline_for_discussion("board/feed", 1)
            .is_none()); // outside top three

        // A touch promotes an existing feed and makes its baseline win.
        db.touch_launchpad_feed_cache("newest-valid").unwrap();
        db.set_launchpad_repo_stars("example", "tool", 0).unwrap();
        assert_eq!(
            db.get_launchpad_discussion_state("board/feed", 2)
                .unwrap()
                .unwrap()
                .stars,
            Some(0)
        );
        assert!(db
            .get_launchpad_discussion_state("board/feed", 1)
            .unwrap()
            .is_none());

        // Replacing the feed/failed replacement cannot leave stale or half-written index rows.
        db.conn
            .execute_batch(
                "CREATE TRIGGER fail_feed_index BEFORE INSERT ON launchpad_feed_baselines
             WHEN NEW.discussion_number=7 BEGIN SELECT RAISE(ABORT, 'index failure'); END;",
            )
            .unwrap();
        assert!(db
            .save_launchpad_feed_cache("newest-valid", &feed(7, 70))
            .is_err());
        assert_eq!(
            db.get_launchpad_feed_cache("newest-valid")
                .unwrap()
                .unwrap()
                .0,
            feed(2, 20)
        );
        assert!(db
            .manifest_baseline_for_discussion("board/feed", 2)
            .is_some());

        db.save_launchpad_feed_cache("newest-valid", "bad replacement")
            .unwrap();
        assert!(db
            .manifest_baseline_for_discussion("board/feed", 2)
            .is_none());
        db.prune_launchpad_feed_cache(now).unwrap();
        assert!(!db
            .record_exists(
                "SELECT 1 FROM launchpad_feed_baselines WHERE feed_key='oldest'",
                []
            )
            .unwrap());
    }
}
