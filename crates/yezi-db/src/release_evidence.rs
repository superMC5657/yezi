//! GitHub 正式发布的轻量证据。缓存续期时间只用于选择持久化来源。
use crate::Database;
use rusqlite::{params, Result};
use std::collections::BTreeMap;
use yezi_model::{date_utils, models::AppDetail};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseEvidence {
    pub release_id: Option<String>,
    /// None 表示已明确撤版。
    pub tag: Option<String>,
    pub published_at: Option<i64>,
    pub digests: BTreeMap<String, String>,
    /// 完整清单或精确查询确认该文件已删除。未查询或摘要未知不构成删除证据。
    pub missing_asset: Option<String>,
}

impl ReleaseEvidence {
    pub fn from_rest(raw: &str) -> Option<Self> {
        Self::from_rest_tracked(raw, None)
    }

    pub fn from_rest_tracked(raw: &str, tracked: Option<&str>) -> Option<Self> {
        let data: serde_json::Value = serde_json::from_str(raw).ok()?;
        Self::from_rest_data(&data, tracked)
    }

    /// Public display values require an explicit, non-draft release response.
    pub fn from_public_rest(raw: &str, checked: i64) -> Option<Self> {
        let data: serde_json::Value = serde_json::from_str(raw).ok()?;
        if data["draft"] != false || data["prerelease"] != false {
            return None;
        }
        let evidence = Self::from_rest_data(&data, None)?;
        if data.get("published_at").is_some()
            && !evidence.published_at.is_some_and(|t| t > 0 && t <= checked)
        {
            return None;
        }
        Some(evidence)
    }

    fn from_rest_data(data: &serde_json::Value, tracked: Option<&str>) -> Option<Self> {
        if data["draft"] == true || data["prerelease"] == true {
            return None;
        }
        let tag = data["tag_name"].as_str()?.trim();
        if tag.is_empty() {
            return None;
        }
        Some(Self {
            release_id: data["node_id"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| data["id"].as_u64().map(|n| n.to_string())),
            tag: Some(tag.to_owned()),
            published_at: data["published_at"]
                .as_str()
                .and_then(date_utils::parse_iso_timestamp_ms)
                .map(|ms| ms.div_euclid(1000)),
            digests: asset_digests(&data["assets"]),
            missing_asset: tracked
                .filter(|name| {
                    data["assets"].as_array().is_some_and(|assets| {
                        assets
                            .iter()
                            .all(|asset| asset["name"].as_str().is_some_and(|file| file != *name))
                    })
                })
                .map(str::to_owned),
        })
    }

    fn republished(&self, other: &Self) -> bool {
        self.tag == other.tag
            && (self
                .release_id
                .as_ref()
                .zip(other.release_id.as_ref())
                .is_some_and(|(a, b)| a != b)
                || self
                    .published_at
                    .zip(other.published_at)
                    .is_some_and(|(a, b)| a != b))
    }

    /// 同标签的部分查询只补充已知事实。重新发布的标签不能继承上一份安装包摘要。
    fn merge(&mut self, previous: &Self) {
        if self.tag.is_none() || self.tag != previous.tag || self.republished(previous) {
            return;
        }
        if self.release_id.is_none() {
            self.release_id.clone_from(&previous.release_id);
        }
        self.published_at = self.published_at.or(previous.published_at);
        if self.digests.is_empty() && self.missing_asset.is_none() {
            self.digests.clone_from(&previous.digests);
            self.missing_asset.clone_from(&previous.missing_asset);
        }
    }

    /// 关注与每日查询不读取资产，没有查询的字段不能否定已知摘要。
    pub fn conflicts(&self, other: &Self) -> bool {
        self.tag != other.tag
            || self
                .missing_asset
                .as_ref()
                .is_some_and(|name| other.digests.contains_key(name))
            || other
                .missing_asset
                .as_ref()
                .is_some_and(|name| self.digests.contains_key(name))
            || self.republished(other)
            || self
                .digests
                .iter()
                .any(|(name, sha)| other.digests.get(name).is_some_and(|v| v != sha))
    }

    pub fn matches_detail(&self, detail: &AppDetail) -> bool {
        if self.tag.is_none() {
            // 撤版证据只与明确确认的空发布相容，不能恢复旧资产或未知状态。
            return self == &Self::default()
                && detail.release.as_ref().is_some_and(|record| {
                    record.status == yezi_model::models::ReleaseStatus::Empty && record.id.is_none()
                })
                && detail.core.latest_version.is_empty()
                && detail.releases.is_empty();
        }
        self.tag.as_deref() == Some(detail.core.latest_version.trim())
            && self
                .release_id
                .as_ref()
                .is_none_or(|id| detail.release.as_ref().and_then(|r| r.id.as_ref()) == Some(id))
            && self
                .missing_asset
                .as_ref()
                .is_none_or(|name| !detail.releases.iter().any(|asset| &asset.name == name))
            && self.digests.iter().all(|(name, sha)| {
                detail.releases.iter().any(|asset| {
                    asset.name == *name
                        && asset
                            .sha256
                            .as_deref()
                            .is_some_and(|d| d.eq_ignore_ascii_case(sha))
                })
            })
    }

    pub fn accepts(&self, other: &Self) -> bool {
        !self.conflicts(other)
            && self
                .missing_asset
                .as_ref()
                .is_none_or(|name| other.missing_asset.as_ref() == Some(name))
            && self
                .digests
                .iter()
                .all(|(name, _)| other.digests.contains_key(name))
    }

    pub fn accepts_payload(&self, raw: &str) -> bool {
        Self::from_rest_tracked(raw, self.missing_asset.as_deref())
            .is_some_and(|other| self.accepts(&other))
    }

    pub fn date(&self) -> Option<String> {
        self.published_at.map(date_utils::format_epoch_secs_ymd)
    }
}

pub fn asset_digests(assets: &serde_json::Value) -> std::collections::BTreeMap<String, String> {
    let mut values = std::collections::BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for asset in assets.as_array().into_iter().flatten() {
        let Some(name) = asset["name"].as_str() else {
            continue;
        };
        if !seen.insert(name) {
            values.remove(name);
            continue;
        }
        if let Some(d) = asset["digest"]
            .as_str()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            values.insert(name.to_owned(), d.to_ascii_lowercase());
        }
    }
    values
}

impl Database {
    /// A public display value may be older than a confirmed withdrawal or republication.
    /// This read never inspects the installed application or its tracked asset.
    pub fn public_release_conflicts(
        &self,
        id: &str,
        checked_at: i64,
        candidate: &ReleaseEvidence,
    ) -> Result<bool> {
        self.record_exists(
            "SELECT 1 FROM release_evidence WHERE app_id=?1 AND
             (is_private<>0 OR (checked_at>=?2 AND (tag IS NOT ?3
               OR (release_id IS NOT NULL AND release_id<>?4)
               OR (published_at IS NOT NULL AND published_at IS NOT ?5))))",
            params![
                id,
                checked_at,
                candidate.tag,
                candidate.release_id,
                candidate.published_at
            ],
        )
    }

    pub fn private_release_ids(&self) -> Result<Vec<String>> {
        self.query_vec(
            "SELECT app_id FROM release_evidence WHERE is_private=1",
            [],
            |r| r.get(0),
        )
    }

    pub fn mark_release_private(&self, id: &str) -> Result<()> {
        self.exec_write(
            "UPDATE release_evidence SET is_private=1 WHERE app_id=?1",
            [id],
        )?;
        Ok(())
    }

    pub fn delete_release_evidence(&self, ids: &[String]) -> Result<()> {
        self.in_write_scope(|| {
            for id in ids {
                let target = self.release_source(id)?;
                if target != *id {
                    self.exec_write("DELETE FROM api_etag_cache WHERE repo_id=?1 AND endpoint_url LIKE '%/releases/latest%'",[target])?;
                }
                self.exec_write("DELETE FROM release_evidence WHERE app_id=?1", [id])?;
                self.exec_write("DELETE FROM local_release_cache WHERE app_id=?1",[id])?;
                self.remove_update_result(id)?;
                self.exec_write("UPDATE watched_apps SET last_notified_version=NULL,last_notified_at=NULL,
                    dismissed_version=NULL,dismissed_at=NULL,notification_withdrawn=0 WHERE app_id=?1",[id])?;
            }
            Ok(())
        })
    }

    fn stored_release(&self, id: &str) -> Result<Option<(ReleaseEvidence, i64)>> {
        self.query_row_opt_cached(
            "SELECT tag,published_at,asset_digests,checked_at,missing_asset,release_id
             FROM release_evidence WHERE app_id=?1",
            [id],
            |row| {
                let json: String = row.get(2)?;
                let digests = serde_json::from_str(&json).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        2,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
                let evidence = ReleaseEvidence {
                    release_id: row.get(5)?,
                    tag: row.get(0)?,
                    published_at: row.get(1)?,
                    digests,
                    missing_asset: row.get(4)?,
                };
                Ok((evidence, row.get(3)?))
            },
        )
    }

    pub fn release_evidence(&self, id: &str) -> Result<Option<ReleaseEvidence>> {
        let mut current = self.stored_release(id)?;
        if current.is_none() {
            current = self.query_row_opt_cached(
                "SELECT tag,checked_at FROM local_release_cache WHERE app_id=?1",
                [id],
                |r| {
                    Ok((
                        ReleaseEvidence {
                            tag: r.get(0)?,
                            ..Default::default()
                        },
                        r.get(1)?,
                    ))
                },
            )?;
        }
        let after = current.as_ref().map_or(-1, |(_, at)| *at);
        let target = self.release_source(id)?;
        let Some((owner, repo)) = target.split_once('/') else {
            return Ok(current.map(|(row, _)| row));
        };
        let url = yezi_model::github_meta::github_latest_release_endpoint(owner, repo);
        let raw = self.query_row_opt_cached(
            "SELECT payload_json FROM api_etag_cache
             WHERE repo_id=?1 AND endpoint_url=?3 COLLATE NOCASE AND last_checked_at>?2
             ORDER BY last_checked_at DESC,endpoint_url DESC LIMIT 1",
            params![target, after, url],
            |r| r.get::<_, String>(0),
        )?;
        if let Some(mut rest) = raw
            .as_deref()
            .map(|raw| self.rest_release(id, raw))
            .transpose()?
            .flatten()
        {
            self.retain_tracked_assets(id, &mut rest)?;
            if let Some((previous, _)) = current {
                rest.merge(&previous);
            }
            return Ok(Some(rest));
        }
        Ok(current.map(|(row, _)| row))
    }

    pub fn tracked_asset(&self, id: &str) -> Result<Option<String>> {
        self.query_scalar_opt(
            "SELECT asset_name FROM installed_apps WHERE app_id=?1
             AND install_method IN ('deb','rpm') AND asset_name<>''",
            [id],
        )
    }

    pub fn rest_release(&self, id: &str, raw: &str) -> Result<Option<ReleaseEvidence>> {
        Ok(ReleaseEvidence::from_rest_tracked(
            raw,
            self.tracked_asset(id)?.as_deref(),
        ))
    }

    /// 详情可能有上百个跨平台附件，重构建证据仅需当前安装包。
    pub fn retain_tracked_assets(&self, id: &str, evidence: &mut ReleaseEvidence) -> Result<()> {
        if !evidence.digests.is_empty() {
            let name = self.tracked_asset(id)?;
            evidence.digests.retain(|key, _| Some(key) == name.as_ref());
        }
        Ok(())
    }

    /// 在写入方的事务内比较请求前后的事实。304 续期和统计刷新不构成冲突。
    pub fn release_changed_since(
        &self,
        id: &str,
        before: Option<&ReleaseEvidence>,
        incoming: &ReleaseEvidence,
    ) -> Result<bool> {
        let current = self.release_evidence(id)?;
        Ok(current.as_ref().is_some_and(|now| {
            before.is_none_or(|old| {
                old.conflicts(now)
                    || (old.published_at != now.published_at && now.republished(incoming))
                    || old.digests != now.digests
                    || old.missing_asset != now.missing_asset
            }) && now.conflicts(incoming)
        }))
    }

    /// 与发布证据一起使不匹配的详情过期。REST 原文与验证器仍成对保留。
    pub fn confirm_release(
        &self,
        id: &str,
        row: &ReleaseEvidence,
        checked_at: i64,
    ) -> Result<bool> {
        self.in_write_scope(|| {
            let previous = self.stored_release(id)?;
            let mut next = row.clone();
            let mut republished = false;
            if let Some((old, at)) = previous {
                if at > checked_at {
                    return Ok(false);
                }
                republished = old.republished(row);
                next.merge(&old);
            }
            self.save_release_evidence(id, &next, checked_at)?;
            self.invalidate_release_projections(id, &next, republished)?;
            Ok(true)
        })
    }

    fn invalidate_release_projections(
        &self,
        id: &str,
        row: &ReleaseEvidence,
        republished: bool,
    ) -> Result<()> {
        let managed = self.get_managed_record(id)?;
        let registry = managed
            .as_ref()
            .is_some_and(|app| yezi_model::is_node_pm_install_method(&app.install_method));
        if !registry {
            self.exec_write(
                "DELETE FROM update_results WHERE app_id=?1 AND
                 (latest_version IS NOT ?2 OR ?4 OR
                  (?3 IS NOT NULL AND published_at IS NOT NULL AND published_at<>?3))",
                params![id, row.tag, row.published_at, republished],
            )?;
        }
        let Some(tag) = &row.tag else {
            self.reconcile_repo_release_in_tx(id, None, &[], true)?;
            // 撤销通知时保留版本基线和每日节流时间。
            self.exec_write(
                "UPDATE watched_apps SET notification_withdrawn=1,
                 dismissed_version=NULL,dismissed_at=NULL WHERE app_id=?1",
                [id],
            )?;
            return Ok(());
        };
        if republished {
            self.exec_write("UPDATE app_details SET cached_at=0 WHERE app_id=?1", [id])?;
        } else {
            self.expire_app_detail_if_version_differs(id, tag)?;
        }
        if let Some(name) = &row.missing_asset {
            self.exec_write(
                "UPDATE app_details SET cached_at=0 WHERE app_id=?1 AND EXISTS(
                    SELECT 1 FROM json_each(CASE WHEN json_valid(releases_json) THEN releases_json END)
                    WHERE json_extract(value,'$.name')=?2)",
                params![id,name],
            )?;
            if managed.as_ref().is_some_and(|a| {
                a.asset_name == *name && matches!(a.install_method.as_str(), "rpm" | "deb")
            }) {
                self.exec_write(
                    "DELETE FROM update_results WHERE app_id=?1 AND build_changed IS NOT NULL",
                    [id],
                )?;
            }
        }
        for (name, sha) in &row.digests {
            self.expire_detail_for_asset(id, tag, name, sha)?;
        }
        Ok(())
    }

    fn save_release_evidence(
        &self,
        id: &str,
        row: &ReleaseEvidence,
        checked_at: i64,
    ) -> Result<()> {
        let digests = serde_json::to_string(&row.digests)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        self.exec_write(
            "INSERT INTO release_evidence(app_id,tag,published_at,asset_digests,checked_at,missing_asset,is_private,release_id)
             VALUES(?1,?2,?3,?4,?5,?6,0,?7)
             ON CONFLICT(app_id) DO UPDATE SET tag=excluded.tag,published_at=excluded.published_at,
               asset_digests=excluded.asset_digests,missing_asset=excluded.missing_asset,
               checked_at=excluded.checked_at,release_id=excluded.release_id",
            params![id,row.tag,row.published_at,digests,checked_at,row.missing_asset,row.release_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn full_rest_list_distinguishes_unavailable_digest_removal_and_republication() {
        let db = Database::open_in_memory().unwrap();
        let id = "acme/pkg";
        let asset = "pkg.deb";
        let parse = |assets: serde_json::Value, day: u8| {
            let raw = json!({"tag_name":"v1","published_at":format!("2026-12-{day:02}T00:00:00Z"),"assets":assets});
            ReleaseEvidence::from_rest_tracked(&raw.to_string(), Some(asset)).unwrap()
        };
        let known = parse(
            json!([{"name":asset,"digest":format!("sha256:{}","b".repeat(64))}]),
            1,
        );
        let unknown = parse(json!([{"name":asset,"digest":null}]), 1);
        let removed = parse(json!([{"name":"replacement.deb"}]), 1);
        let current = || db.release_evidence(id).unwrap().unwrap();
        db.confirm_release(id, &known, 1).unwrap();
        db.confirm_release(id, &unknown, 2).unwrap();
        assert_eq!(current(), known);
        db.confirm_release(id, &removed, 3).unwrap();
        assert_eq!(current(), removed);
        assert!(db.release_changed_since(id, Some(&known), &known).unwrap());
        db.confirm_release(id, &known, 4).unwrap();
        assert_eq!(current(), known);
        db.confirm_release(id, &parse(json!([{"name":asset,"digest":null}]), 2), 5)
            .unwrap();
        assert!(current().digests.is_empty());
        assert!(db.release_changed_since(id, Some(&known), &known).unwrap());
    }
}
