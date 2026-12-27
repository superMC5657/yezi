//! `app_details` 持久化 DAO：应用深度详情缓存表。

use super::{clean, dedup_clean_refs, now_secs, Database};
use rusqlite::{params, Result};
use std::collections::HashMap;
use yezi_model::models::{AppCore, AppDetail, ReadmeVariant, ReleaseAsset};

/// 应用详情表最大保留行数（按 `cached_at DESC` LRU 淘汰，资产关联行豁免）。
pub const APP_DETAILS_CACHE_MAX_ROWS: usize = 500;

fn parse_platforms(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    serde_json::from_str(raw).unwrap_or_default()
}

fn parse_releases(raw: &str) -> Vec<ReleaseAsset> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    serde_json::from_str(raw).unwrap_or_default()
}

// Same classification as the former full-detail recent-history path (including
// download-only assets); avoid changing the platforms exposed by the detail DAO.
fn detail_summary_platforms(
    app_id: &str,
    repo: &str,
    forge: Option<&str>,
    mut releases: Vec<ReleaseAsset>,
) -> Option<String> {
    if releases.is_empty() {
        return None;
    }
    let platforms = yezi_assets::heal_release_assets_with_gate(
        &mut releases,
        repo,
        yezi_assets::TargetHost::current(),
        yezi_assets::size_gate_for_app(app_id, forge),
    );
    // Empty is a valid classification and is distinct from no releases.
    Some(serde_json::to_string(&platforms).expect("string array serializes"))
}

fn parse_readme_variants(raw: Option<String>) -> Option<Vec<ReadmeVariant>> {
    let text = raw?;
    if text.trim().is_empty() {
        return None;
    }
    serde_json::from_str::<Vec<ReadmeVariant>>(&text)
        .ok()
        .filter(|v| !v.is_empty())
}

fn opt_non_empty(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.trim().is_empty())
}

fn row_to_app_detail(row: &rusqlite::Row<'_>) -> Result<AppDetail> {
    let app_id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let owner: String = row.get(2)?;
    let repo: String = row.get(3)?;
    let description: String = row.get(4)?;
    let description_en: Option<String> = row.get(5)?;
    let icon: String = row.get(6)?;
    let icon_bg: String = row.get(7)?;
    let stars_i64: i64 = row.get(8)?;
    let forks_i64: i64 = row.get(9)?;
    let license: String = row.get(10)?;
    let latest_version: String = row.get(11)?;
    let category: String = row.get(12)?;
    let category_name: String = row.get(13)?;
    let forge: Option<String> = opt_non_empty(row.get(14)?);
    let forge_host: Option<String> = opt_non_empty(row.get(15)?);
    let homepage: Option<String> = row.get(16)?;
    let platforms_json: String = row.get(17)?;
    let changelog: String = row.get(18)?;
    let readme_markdown: String = row.get(19)?;
    let readme_variants_json: Option<String> = row.get(20)?;
    let releases_json: String = row.get(21)?;
    let cached_at: i64 = row.get(22)?;
    let is_private: i64 = row.get(23)?;

    let release: Option<yezi_model::models::ReleaseRecord> = row
        .get::<_, Option<String>>(24)?
        .and_then(|json| serde_json::from_str(&json).ok());
    let released_at = release.as_ref().and_then(|record| record.date.clone());
    Ok(AppDetail {
        release_target: None,
        release,
        core: AppCore {
            id: app_id,
            name,
            description_en,
            owner,
            repo,
            icon,
            icon_bg,
            description,
            stars: stars_i64.max(0) as u64,
            forks: forks_i64.max(0) as u64,
            license,
            latest_version,
            category,
            category_name,
            is_verified: false,
            forge,
            forge_host,
            homepage,
            platforms: parse_platforms(&platforms_json),
            is_cataloged: None,
            source: None,
            status: None,
            added_at: None,
            released_at,
            alternatives: Vec::new(),
        },
        changelog,
        readme_markdown,
        readme_variants: parse_readme_variants(readme_variants_json),
        releases: parse_releases(&releases_json),
        cached_at: Some(cached_at),
        is_stale: None,
        is_private: is_private != 0,
    })
}

const SELECT_DETAIL_COLS: &str = "app_id, name, owner, repo, description, description_en, \
    icon, icon_bg, stars, forks, license, latest_version, category, category_name, \
    forge, forge_host, homepage, platforms_json, changelog, readme_markdown, \
    readme_variants_json, releases_json, cached_at, is_private, release_json";

#[derive(PartialEq, Eq)]
pub struct DetailPlatformInputs {
    cached_at: i64,
    version: String,
    platforms_json: String,
    releases_json: String,
    forge: Option<String>,
    repo: String,
}

impl Database {
    /// 读取 `app_details` 表中应用详情（`ttl_seconds` 为 `Some` 时执行 TTL 门控）。
    pub fn get_app_detail(
        &self,
        app_id: &str,
        ttl_seconds: Option<i64>,
    ) -> Result<Option<AppDetail>> {
        let cleaned = clean(app_id).to_lowercase();
        if cleaned.is_empty() {
            return Ok(None);
        }

        let sql = format!(
            "SELECT {} FROM app_details WHERE app_id = ?1 LIMIT 1",
            SELECT_DETAIL_COLS
        );
        if let Some(detail) =
            self.query_row_opt_cached(&sql, params![cleaned], row_to_app_detail)?
        {
            let cached_at = detail.cached_at.unwrap_or(0);
            if let Some(ttl) = ttl_seconds {
                if ttl > 0 {
                    let now = now_secs();
                    if now.saturating_sub(cached_at) >= ttl {
                        return Ok(None);
                    }
                } else if ttl == 0 {
                    return Ok(None);
                }
            }
            return Ok(Some(detail));
        }
        Ok(None)
    }

    /// 按 `app_id` 精确批量读取详情摘要（`IN (...)` 分片，无 TTL 门控）：不读取
    /// `readme_markdown` / `readme_variants_json` / `changelog`（返回值中为空）；
    /// `with_releases = false` 时同样跳过 `releases_json`。返回按库内 `app_id` 索引的映射。
    pub fn get_app_detail_summaries_batch(
        &self,
        app_ids: &[String],
        with_releases: bool,
    ) -> Result<HashMap<String, AppDetail>> {
        self.app_detail_projections(
            app_ids,
            "platforms_json",
            if with_releases { "releases_json" } else { "''" },
        )
    }

    /// History projection: retain legacy release-based platform healing without
    /// selecting the release, README, or changelog bodies.
    pub fn get_recent_app_detail_summaries_batch(
        &self,
        app_ids: &[String],
    ) -> Result<HashMap<String, AppDetail>> {
        self.app_detail_projections(
            app_ids,
            "COALESCE(summary_platforms_json, platforms_json)",
            "''",
        )
    }

    fn app_detail_projections(
        &self,
        app_ids: &[String],
        platforms_col: &str,
        releases_col: &str,
    ) -> Result<HashMap<String, AppDetail>> {
        let keys: Vec<_> = dedup_clean_refs(app_ids)
            .into_iter()
            .map(str::to_lowercase)
            .collect();
        let rows = self.query_in_chunks(
            &keys,
            |ph| {
                format!(
                    "SELECT app_id, name, owner, repo, description, description_en, \
                     icon, icon_bg, stars, forks, license, latest_version, category, category_name, \
                     forge, forge_host, homepage, {platforms_col}, '', '', NULL, {releases_col}, cached_at, is_private, release_json \
                     FROM app_details WHERE app_id IN ({ph})"
                )
            },
            row_to_app_detail,
        )?;
        Ok(rows.into_iter().map(|d| (d.core.id.clone(), d)).collect())
    }

    pub(crate) fn backfill_detail_summary_platforms(&self) -> Result<()> {
        self.require_transaction()?;
        // Stream the existing cache one body at a time, ordered by a stable key
        // so updating the projected field cannot affect the remaining rows.
        let mut stmt = self.conn.prepare(
            "SELECT app_id, repo, forge, releases_json FROM app_details
             WHERE releases_json <> '[]' ORDER BY app_id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let repo: String = row.get(1)?;
            let forge: Option<String> = opt_non_empty(row.get(2)?);
            let releases = parse_releases(&row.get::<_, String>(3)?);
            if let Some(platforms) =
                detail_summary_platforms(&id, &repo, forge.as_deref(), releases)
            {
                self.exec_write(
                    "UPDATE app_details SET summary_platforms_json=?2 WHERE app_id=?1",
                    params![id, platforms],
                )?;
            }
        }
        Ok(())
    }

    /// 刷新 `app_details.cached_at` 时间戳（304 命中零开销延长保鲜期）。
    pub fn touch_app_detail(&self, app_id: &str, new_cached_at: i64) -> Result<()> {
        self.exec_write(
            "UPDATE app_details SET cached_at = ?1 WHERE app_id = ?2",
            params![new_cached_at, clean(app_id).to_lowercase()],
        )?;
        Ok(())
    }

    /// 仅当 `app_details.latest_version` 与给定版本不一致时，将 `cached_at` 置 0 使 TTL 立即过期
    /// （保留行记录以便离线降级与简介/图标兜底）。
    pub fn expire_app_detail_if_version_differs(
        &self,
        app_id: &str,
        latest_version: &str,
    ) -> Result<bool> {
        let clean_id = clean(app_id).to_lowercase();
        let ver = latest_version.trim();
        if clean_id.is_empty() || ver.is_empty() {
            return Ok(false);
        }
        let rows = self.exec_write(
            "UPDATE app_details SET cached_at = 0 WHERE app_id = ?1 AND TRIM(latest_version) != ?2",
            params![clean_id, ver],
        )?;
        Ok(rows > 0)
    }

    /// 仅当 `app_details.latest_version` 与给定版本一致时，刷新 `cached_at` 延长保鲜期。
    pub fn touch_app_detail_if_version_matches(
        &self,
        app_id: &str,
        latest_version: &str,
        new_cached_at: i64,
    ) -> Result<bool> {
        let clean_id = clean(app_id).to_lowercase();
        let ver = latest_version.trim();
        if clean_id.is_empty() || ver.is_empty() {
            return Ok(false);
        }
        let rows = self.exec_write(
            "UPDATE app_details SET cached_at = ?1 WHERE app_id = ?2 AND TRIM(latest_version) = ?3",
            params![new_cached_at, clean_id, ver],
        )?;
        Ok(rows > 0)
    }

    /// 写入或更新 `app_details` 行。
    pub fn save_app_detail(&self, app_id: &str, detail: &AppDetail) -> Result<()> {
        let clean_id = clean(app_id).to_lowercase();
        if clean_id.is_empty() {
            return Ok(());
        }
        let now = now_secs();
        let platforms_json =
            serde_json::to_string(&detail.core.platforms).unwrap_or_else(|_| "[]".into());
        let releases_json = serde_json::to_string(&detail.releases).unwrap_or_else(|_| "[]".into());
        let summary_platforms_json = detail_summary_platforms(
            &clean_id,
            &detail.core.repo,
            detail
                .core
                .forge
                .as_deref()
                .filter(|f| !f.trim().is_empty()),
            detail.releases.clone(),
        );
        let readme_variants_json: Option<String> = detail
            .readme_variants
            .as_ref()
            .filter(|v| !v.is_empty())
            .and_then(|v| serde_json::to_string(v).ok());

        self.exec_write(
            r#"
            INSERT INTO app_details (
                app_id, name, owner, repo, description, description_en,
                icon, icon_bg, stars, forks, license, latest_version,
                category, category_name, forge, forge_host, homepage,
                platforms_json, changelog, readme_markdown,
                readme_variants_json, releases_json, cached_at, is_private, summary_platforms_json, release_json
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?20,
                ?21, ?22, ?23, ?24, ?25, ?26
            )
            ON CONFLICT(app_id) DO UPDATE SET
                name = excluded.name,
                owner = excluded.owner,
                repo = excluded.repo,
                description = excluded.description,
                description_en = excluded.description_en,
                icon = excluded.icon,
                icon_bg = excluded.icon_bg,
                stars = excluded.stars,
                forks = excluded.forks,
                license = excluded.license,
                latest_version = excluded.latest_version,
                category = excluded.category,
                category_name = excluded.category_name,
                forge = excluded.forge,
                forge_host = excluded.forge_host,
                homepage = excluded.homepage,
                platforms_json = excluded.platforms_json,
                changelog = excluded.changelog,
                readme_markdown = excluded.readme_markdown,
                readme_variants_json = excluded.readme_variants_json,
                releases_json = excluded.releases_json,
                cached_at = excluded.cached_at,
                is_private = excluded.is_private,
                summary_platforms_json = excluded.summary_platforms_json, release_json=excluded.release_json;
            "#,
            params![
                clean_id,
                detail.core.name,
                detail.core.owner,
                detail.core.repo,
                detail.core.description,
                detail.core.description_en,
                detail.core.icon,
                detail.core.icon_bg,
                detail.core.stars as i64,
                detail.core.forks as i64,
                detail.core.license,
                detail.core.latest_version,
                detail.core.category,
                detail.core.category_name,
                detail.core.forge.as_deref().unwrap_or("github"),
                detail.core.forge_host.as_deref().unwrap_or("github.com"),
                detail.core.homepage,
                platforms_json,
                detail.changelog,
                detail.readme_markdown,
                readme_variants_json,
                releases_json,
                now,
                detail.is_private as i64,
                summary_platforms_json,
                detail.release.as_ref().and_then(|release| serde_json::to_string(release).ok()),
            ],
        )?;
        Ok(())
    }

    /// Raw inputs used to derive platforms on a detail-cache hit. Compare the
    /// complete inputs (not just a seconds-resolution timestamp or release tag).
    pub fn detail_platform_inputs(&self, app_id: &str) -> Result<Option<DetailPlatformInputs>> {
        self.query_row_opt_cached(
            "SELECT cached_at, latest_version, platforms_json, releases_json, forge, repo FROM app_details WHERE app_id = ?1",
            params![clean(app_id).to_lowercase()],
            |row| Ok(DetailPlatformInputs {
                cached_at: row.get(0)?,
                version: row.get(1)?,
                platforms_json: row.get(2)?,
                releases_json: row.get(3)?,
                forge: row.get(4)?,
                repo: row.get(5)?,
            }),
        )
    }

    /// 详情 ETag 预读：单次查询取多个端点的 `(etag, payload_json)`，按端点 URL 建表（缺行即缺键）。
    pub fn get_detail_etag_rows(
        &self,
        endpoint_urls: &[&str],
    ) -> Result<HashMap<String, (String, String)>> {
        let rows = self.query_in_chunks(endpoint_urls, |p| format!(
            "SELECT endpoint_url, etag, payload_json FROM api_etag_cache WHERE endpoint_url IN ({p})"
        ), |r| Ok((r.get::<_,String>(0)?,(r.get(1)?,r.get(2)?))))?;
        Ok(rows.into_iter().collect())
    }

    /// 图标轮换写侧补齐：同步更新 `app_details.icon`，`cached_at` 保持不动。
    pub fn sync_detail_icon(&self, app_id: &str, new_icon: &str) -> Result<bool> {
        let clean_id = clean(app_id).to_lowercase();
        if clean_id.is_empty() {
            return Ok(false);
        }
        let rows = self.exec_write(
            "UPDATE app_details SET icon = ?1 WHERE app_id = ?2",
            params![new_icon, clean_id],
        )?;
        Ok(rows > 0)
    }

    /// 多语言 README 变体按需回填：仅原地更新 `readme_variants_json`，不动 `cached_at`。
    pub fn update_detail_readme_variants(
        &self,
        app_id: &str,
        variants: &[ReadmeVariant],
    ) -> Result<bool> {
        let clean_id = clean(app_id).to_lowercase();
        if clean_id.is_empty() || variants.is_empty() {
            return Ok(false);
        }
        let json = serde_json::to_string(variants)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let rows = self.exec_write(
            "UPDATE app_details SET readme_variants_json = ?1 WHERE app_id = ?2",
            params![json, clean_id],
        )?;
        Ok(rows > 0)
    }

    /// 按 `cached_at DESC` 保留最新 `max_rows` 条应用详情；
    /// 已安装、收藏、关注或最近浏览的 `app_id` 永不淘汰。
    pub fn prune_app_details(&self, max_rows: usize) -> Result<usize> {
        if max_rows == 0 {
            return Ok(0);
        }
        let deleted = self.conn.execute(
            r#"
            DELETE FROM app_details
            WHERE app_id NOT IN (
                SELECT app_id FROM app_details
                ORDER BY cached_at DESC, app_id ASC
                LIMIT ?1
            )
            AND app_id NOT IN (SELECT lower(app_id) FROM installed_apps)
            AND app_id NOT IN (SELECT lower(app_id) FROM user_favorites)
            AND app_id NOT IN (SELECT lower(app_id) FROM watched_apps)
            AND app_id NOT IN (SELECT lower(app_id) FROM view_history)
            "#,
            params![max_rows as i64],
        )?;
        Ok(deleted)
    }

    /// 列出 `app_details` 中所有标记为私有的 `app_id`。
    pub fn list_private_app_detail_ids(&self) -> Result<Vec<String>> {
        self.query_vec(
            "SELECT app_id FROM app_details WHERE is_private = 1",
            [],
            |row| row.get(0),
        )
    }

    /// 登出 / 凭据失效：删除 `app_details` 中所有标记为私有的行，以及指定私有 id 集合对应的行。
    pub fn delete_private_app_details_and_ids(&self, ids: &[String]) -> Result<usize> {
        let mut deleted = self.exec_write("DELETE FROM app_details WHERE is_private = 1", [])?;
        let keys: Vec<String> = dedup_clean_refs(ids)
            .into_iter()
            .map(|id| id.to_lowercase())
            .collect();
        for chunk in keys.chunks(super::BATCH_CHUNK) {
            let ph = vec!["?"; chunk.len()].join(",");
            let sql = format!("DELETE FROM app_details WHERE app_id IN ({ph})");
            deleted += self.exec_write_uncached(&sql, rusqlite::params_from_iter(chunk.iter()))?;
        }
        Ok(deleted)
    }

    /// 测试专用：清空 `app_details` 表。
    #[cfg(test)]
    pub fn clear_app_details(&self) -> Result<()> {
        self.exec_write("DELETE FROM app_details", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_app_detail_summaries_batch_is_keyed_by_stored_id_and_skips_heavy_fields() {
        let db = Database::open_in_memory().unwrap();
        let detail = AppDetail {
            release_target: None,
            release: None,
            core: AppCore {
                id: "acme/tool".to_string(),
                name: "Tool".to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: "tool".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                stars: 0,
                forks: 0,
                license: String::new(),
                latest_version: "v1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
            changelog: "big changelog".to_string(),
            readme_markdown: "big readme".to_string(),
            readme_variants: None,
            releases: Vec::new(),
            cached_at: Some(123),
            is_stale: None,
            is_private: false,
        };
        db.save_app_detail("AcMe/Tool", &detail).unwrap();

        let hits = db
            .get_app_detail_summaries_batch(
                &[
                    " AcME/tOOl ".to_string(),
                    "acme/tool".to_string(),
                    "nobody/here".to_string(),
                ],
                false,
            )
            .unwrap();
        assert_eq!(hits.len(), 1);
        let got = &hits["acme/tool"];
        assert_eq!(got.core.latest_version, "v1.0.0");
        assert_eq!(got.core.platforms, vec!["windows"]);
        assert!(got.readme_markdown.is_empty());
        assert!(got.changelog.is_empty());
    }

    #[test]
    fn expire_and_touch_app_detail_respect_version_matching_and_trimming() {
        let db = Database::open_in_memory().unwrap();
        let detail = AppDetail {
            release_target: None,
            release: None,
            core: AppCore {
                id: "acme/tool".to_string(),
                name: "Tool".to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: "tool".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                stars: 0,
                forks: 0,
                license: String::new(),
                latest_version: " v0.2.1 ".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec![],
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
            changelog: String::new(),
            readme_markdown: String::new(),
            readme_variants: None,
            releases: Vec::new(),
            cached_at: Some(1_000),
            is_stale: None,
            is_private: false,
        };
        db.save_app_detail("acme/tool", &detail).unwrap();

        // 同版本不应过期，且支持首尾空白裁剪。
        assert!(!db
            .expire_app_detail_if_version_differs("acme/tool", "v0.2.1")
            .unwrap());
        assert!(db
            .get_app_detail("acme/tool", Some(3600))
            .unwrap()
            .is_some());

        // 不匹配版本不得被 touch 续命。
        assert!(!db
            .touch_app_detail_if_version_matches("acme/tool", "v0.2.3", 9_999)
            .unwrap());
        // 匹配版本可正常 touch 续命。
        assert!(db
            .touch_app_detail_if_version_matches("acme/tool", " v0.2.1 ", 9_999)
            .unwrap());
        assert_eq!(
            db.get_app_detail("acme/tool", None)
                .unwrap()
                .unwrap()
                .cached_at,
            Some(9_999)
        );

        // 版本不一致时将 cached_at 置 0 使 TTL 失效，但行仍保留供离线降级读取。
        assert!(db
            .expire_app_detail_if_version_differs("acme/tool", " v0.2.3 ")
            .unwrap());
        assert!(db
            .get_app_detail("acme/tool", Some(3600))
            .unwrap()
            .is_none());
        let retained = db.get_app_detail("acme/tool", None).unwrap().unwrap();
        assert_eq!(retained.cached_at, Some(0));
        assert_eq!(retained.core.latest_version.trim(), "v0.2.1");

        // 空参数为安全空操作。
        assert!(!db
            .expire_app_detail_if_version_differs("acme/tool", "   ")
            .unwrap());
        assert!(!db
            .touch_app_detail_if_version_matches("   ", "v0.2.1", 123)
            .unwrap());
    }
}
