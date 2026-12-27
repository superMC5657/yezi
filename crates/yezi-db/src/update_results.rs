use super::{clean, now_secs, Database};
use rusqlite::{params, Result};
use yezi_model::models::UpdateItem;

/// 更新中心检查结果持久化行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheckRow {
    pub release_target: Option<yezi_model::models::ReleaseTarget>,
    pub app_id: String,
    pub app_name: String,
    pub installed_version: String,
    pub latest_version: String,
    pub has_update: bool,
    /// 部署证据与远端发布的比较结果，不含跳过、冻结等展示规则。
    pub build_changed: Option<bool>,
    /// 与 latest_version 同源的正式发布时间。包管理器版本没有该字段。
    pub published_at: Option<i64>,
    pub changelog: String,
    pub icon: Option<String>,
    pub icon_bg: Option<String>,
    pub checked_at: i64,
}

impl UpdateCheckRow {
    pub fn item(&self) -> UpdateItem {
        UpdateItem {
            release_target: self.release_target.clone(),
            app_id: self.app_id.clone(),
            app_name: self.app_name.clone(),
            current_version: self.installed_version.clone(),
            latest_version: self.latest_version.clone(),
            changelog: self.changelog.clone(),
            icon: self.icon.clone(),
            icon_bg: self.icon_bg.clone(),
        }
    }
}

impl Database {
    /// 单行 upsert（调用方批量场景优先用 `save_update_checks_batch` 合并为 1 提交）。
    pub fn save_update_check(&self, row: &UpdateCheckRow) -> Result<()> {
        let clean_id = clean(&row.app_id);
        if clean_id.is_empty() {
            return Ok(());
        }
        let checked_at = if row.checked_at == 0 {
            now_secs()
        } else {
            row.checked_at
        };
        // 保存检查时的证据。详情或保鲜随后确认的同名新包不能替换用户看到的目标。
        let target = row
            .release_target
            .as_ref()
            .map(|target| serde_json::to_string(&target))
            .transpose()
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        self.exec_write(
            r#"
            INSERT INTO update_results (
                app_id, app_name, installed_version, latest_version,
                has_update, changelog, icon, icon_bg, checked_at, build_changed, published_at, release_target_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(app_id) DO UPDATE SET
                app_name = excluded.app_name,
                installed_version = excluded.installed_version,
                latest_version = excluded.latest_version,
                has_update = excluded.has_update,
                changelog = excluded.changelog,
                icon = excluded.icon,
                icon_bg = excluded.icon_bg,
                checked_at = excluded.checked_at,
                build_changed = excluded.build_changed,
                published_at = excluded.published_at,
                release_target_json = excluded.release_target_json;
            "#,
            params![
                clean_id,
                row.app_name.trim(),
                row.installed_version.trim(),
                row.latest_version.trim(),
                if row.has_update { 1 } else { 0 },
                row.changelog.clone(),
                row.icon.clone().unwrap_or_default(),
                row.icon_bg.clone().unwrap_or_default(),
                checked_at,
                row.build_changed,
                row.published_at,
                target,
            ],
        )?;
        Ok(())
    }

    /// 批量 upsert（`check_for_updates(force=true)` 写包事务化）：
    /// `BEGIN IMMEDIATE` → N 行 `save_update_check` → `COMMIT`，失败整体 `ROLLBACK`。
    /// 调用方保持 `let _ =` 吞错 + 下次刷新重试语义。
    pub fn save_update_checks_batch(&self, rows: &[UpdateCheckRow]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        self.in_write_scope(|| {
            for r in rows {
                self.save_update_check(r)?;
            }
            Ok(())
        })
    }

    /// 迟到的失败只能撤销原来那份检查，不能删除重新检查后的同 tag 目标。
    pub fn discard_checked_target(&self, target: &yezi_model::models::ReleaseTarget) -> Result<()> {
        self.in_write_scope(|| {
            if self.checked_target(&target.app_id, &target.tag)?.as_ref() == Some(target) {
                self.remove_update_result(&target.app_id)?;
            }
            Ok(())
        })
    }

    pub fn checked_target(
        &self,
        id: &str,
        tag: &str,
    ) -> Result<Option<yezi_model::models::ReleaseTarget>> {
        let raw: Option<String> = self.query_scalar_opt(
            "SELECT release_target_json FROM update_results WHERE app_id=?1 AND latest_version=?2 AND release_target_json IS NOT NULL",
            params![id, tag])?;
        raw.map(|raw| serde_json::from_str(&raw))
            .transpose()
            .map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
    }

    pub fn get_cached_updates(&self) -> Result<Vec<UpdateItem>> {
        self.query_vec(
            r#"
            SELECT app_id, app_name, installed_version, latest_version,
                   changelog, icon, icon_bg, release_target_json
            FROM update_results WHERE has_update = 1 ORDER BY app_id ASC
            "#,
            [],
            |row| {
                let icon_str: String = row.get(5)?;
                let icon_bg_str: String = row.get(6)?;
                let tag: String = row.get(3)?;
                Ok(UpdateItem {
                    release_target: row
                        .get::<_, Option<String>>(7)?
                        .map(|raw| serde_json::from_str(&raw))
                        .transpose()
                        .map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                7,
                                rusqlite::types::Type::Text,
                                Box::new(e),
                            )
                        })?,
                    app_id: row.get(0)?,
                    app_name: row.get(1)?,
                    current_version: row.get(2)?,
                    latest_version: tag,
                    changelog: row.get(4)?,
                    icon: if icon_str.is_empty() {
                        None
                    } else {
                        Some(icon_str)
                    },
                    icon_bg: if icon_bg_str.is_empty() {
                        None
                    } else {
                        Some(icon_bg_str)
                    },
                })
            },
        )
    }

    /// 返回该应用上次检查的远端版本对（不区分 `has_update`，调用方仍做版本比较）。
    pub fn get_cached_update_version(&self, app_id: &str) -> Result<Option<(String, String)>> {
        let cleaned = clean(app_id);
        if cleaned.is_empty() {
            return Ok(None);
        }
        self.query_row_opt_cached(
            "SELECT latest_version, changelog FROM update_results WHERE app_id = ?1 LIMIT 1",
            params![cleaned],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// 关注只使用仓库版本，包管理器的 dist-tag 不代表 GitHub Release。
    pub fn cached_watch_release(&self, id: &str) -> Result<Option<(String, Option<i64>)>> {
        let row = self.query_row_opt_cached(
            "SELECT u.latest_version,u.published_at,i.install_method FROM update_results u
             JOIN installed_apps i USING(app_id) WHERE u.app_id=?1
             AND NOT EXISTS(SELECT 1 FROM app_details d WHERE d.app_id=u.app_id AND d.cached_at>u.checked_at)",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)),
        )?;
        Ok(row.and_then(|(tag, at, method)| {
            (!yezi_model::is_node_pm_install_method(&method)).then_some((tag, at))
        }))
    }

    /// 规则重算和离线检查共用部署判定。304 或缺少摘要不能推翻已有的重构建证据。
    pub fn cached_build_change(
        &self,
        app_id: &str,
        installed: &str,
        tag: &str,
    ) -> Result<Option<bool>> {
        let verdict: Option<bool> = self.query_scalar_opt(
            "SELECT build_changed FROM update_results
             WHERE app_id=?1 AND installed_version=?2 AND latest_version=?3
               AND build_changed IS NOT NULL",
            params![app_id, installed, tag],
        )?;
        let Some(known) = self.release_evidence(app_id)? else {
            return Ok(verdict);
        };
        if known.tag.as_deref() != Some(tag) {
            return Ok(None);
        }
        if let Some(app) = self
            .get_managed_record(app_id)?
            .filter(|app| app.version == installed)
        {
            if known.missing_asset.as_ref() == Some(&app.asset_name) {
                return Ok(None);
            }
            // RPM 只在已验证系统安装实例和上游标签的检查路径中比对摘要。
            if let Some(digest) = known.digests.get(&app.asset_name) {
                if self.deployed_deb_release(&app)?.as_deref() == Some(tag) {
                    return Ok(Some(!digest.eq_ignore_ascii_case(&app.asset_sha256)));
                }
            }
        }
        Ok(verdict)
    }

    /// 本地版本被重新探测后改写判定行的 `installed_version` 与 `has_update`，沿用上次查到的远端版本，
    /// 让更新提示随版本更正立即生效而不必联网重查。无行返回 false。
    pub fn rebase_update_result(
        &self,
        app_id: &str,
        installed_version: &str,
        has_update: bool,
    ) -> Result<bool> {
        let rows = self.exec_write(
            "UPDATE update_results SET build_changed=CASE WHEN installed_version=?2 THEN build_changed END, installed_version = ?2, has_update = ?3 WHERE app_id = ?1",
            params![clean(app_id), installed_version, has_update as i64],
        )?;
        Ok(rows > 0)
    }

    /// 安装/卸载/版本变更失效：删除该应用的更新判定行（无行即空操作）。
    /// 调用方（安装/卸载/取消管理/导入）在版本写成功后 best-effort 调用，`let _ =` 吞错。
    pub fn remove_update_result(&self, app_id: &str) -> Result<bool> {
        let rows = self.exec_write(
            "DELETE FROM update_results WHERE app_id = ?1",
            params![clean(app_id)],
        )?;
        Ok(rows > 0)
    }

    /// 卸载收敛：删除不在当前已安装集合中的过期行（`check_for_updates(force=true)` 尾部调用）。
    /// 空集合直接跳过（避免 `NOT IN ()` 误删全表）；调用方保持 `let _ =` 吞错。
    pub fn prune_update_results_not_in(&self, keep_ids: &[String]) -> Result<usize> {
        if keep_ids.is_empty() {
            return Ok(0);
        }
        self.in_write_scope(|| {
            let keep: std::collections::HashSet<_> = keep_ids.iter().map(String::as_str).collect();
            let stale: Vec<String> = self
                .query_vec(
                    "SELECT app_id FROM update_results WHERE app_id IS NOT NULL",
                    [],
                    |r| r.get::<_, String>(0),
                )?
                .into_iter()
                .filter(|id| !keep.contains(id.as_str()))
                .collect();
            let mut removed = 0;
            for chunk in stale.chunks(super::BATCH_CHUNK) {
                let ph = vec!["?"; chunk.len()].join(",");
                removed += self.exec_write_uncached(
                    &format!("DELETE FROM update_results WHERE app_id IN ({ph})"),
                    rusqlite::params_from_iter(chunk),
                )?;
            }
            Ok(removed)
        })
    }
}

#[cfg(test)]
mod update_results_tests {
    use super::*;

    fn row(id: &str, installed: &str, latest: &str, has_update: bool) -> UpdateCheckRow {
        UpdateCheckRow {
            release_target: None,
            build_changed: None,
            published_at: None,
            app_id: id.to_string(),
            app_name: format!("{id}-name"),
            installed_version: installed.to_string(),
            latest_version: latest.to_string(),
            has_update,
            changelog: "notes".to_string(),
            icon: Some("icon".to_string()),
            icon_bg: Some("bg".to_string()),
            checked_at: 1700000000,
        }
    }

    #[test]
    fn existing_snapshots_migrate_without_inventing_build_or_date_evidence() {
        let db = Database::open_in_memory().unwrap();
        let check = row("o/r", "1.0", "v1", true);
        db.save_update_check(&check).unwrap();
        db.conn()
            .execute_batch(
                "ALTER TABLE update_results DROP COLUMN build_changed;
                                 ALTER TABLE update_results DROP COLUMN published_at;",
            )
            .unwrap();
        db.init_schema().unwrap();
        db.init_schema().unwrap();
        assert_eq!(db.get_cached_updates().unwrap().len(), 1);
        assert_eq!(db.cached_build_change("o/r", "1.0", "v1").unwrap(), None);
        assert!(!db
            .record_exists(
                "SELECT 1 FROM update_results WHERE published_at IS NOT NULL",
                []
            )
            .unwrap());
    }

    #[test]
    fn cached_build_verdict_requires_matching_versions_and_survives_validator_touch() {
        let db = Database::open_in_memory().unwrap();
        let mut check = row("o/r", "1.0", "v1", false);
        check.build_changed = Some(true);
        db.save_update_check(&check).unwrap();
        let endpoint = yezi_model::github_meta::github_latest_release_endpoint("o", "r");
        let verdict = || db.cached_build_change("o/r", "1.0", "v1").unwrap();
        assert_eq!(verdict(), Some(true));
        assert_eq!(db.cached_build_change("o/r", "2.0", "v1").unwrap(), None);
        assert_eq!(db.cached_build_change("o/r", "1.0", "v2").unwrap(), None);
        db.save_etag(&endpoint, "old", "{}", check.checked_at - 1)
            .unwrap();
        assert_eq!(verdict(), Some(true));
        db.touch_etag(&endpoint, check.checked_at + 1).unwrap();
        assert_eq!(verdict(), Some(true));
        db.save_etag(
            &endpoint,
            "new",
            r#"{"tag_name":"v2"}"#,
            check.checked_at + 2,
        )
        .unwrap();
        assert_eq!(verdict(), None);
    }

    #[test]
    fn split_cached_update_freezes_checked_digest_and_never_invents_a_legacy_target() {
        let db = Database::open_in_memory().unwrap();
        let mut check = row("o/r", "v1", "v2", true);
        db.save_update_check(&check).unwrap();
        let mut evidence = crate::release_evidence::ReleaseEvidence {
            release_id: Some("node".into()),
            tag: Some("v2".into()),
            digests: [("tool.deb".into(), "a".repeat(64))].into(),
            ..Default::default()
        };
        db.confirm_release("o/r", &evidence, 1).unwrap();
        assert!(db.get_cached_updates().unwrap()[0].release_target.is_none());
        check.release_target = Some(yezi_model::models::ReleaseTarget {
            app_id: "o/r".into(),
            repo: "o/r".into(),
            id: "node".into(),
            tag: "v2".into(),
            digests: evidence.digests.clone(),
            candidates: Some([("tool.deb".into(), "id".into())].into()),
            assets: None,
            default_asset: None,
        });
        db.save_update_check(&check).unwrap();
        evidence.digests.insert("tool.deb".into(), "b".repeat(64));
        db.confirm_release("o/r", &evidence, 2).unwrap();
        let rows = db.get_cached_updates().unwrap();
        let checked = rows[0].release_target.as_ref().unwrap();
        assert_eq!(checked.digests["tool.deb"], "a".repeat(64));
        assert_eq!(
            db.checked_target("o/r", "v2").unwrap().as_ref(),
            Some(checked)
        );
        let mut replacement = checked.clone();
        replacement.candidates = Some([("tool.deb".into(), "new".into())].into());
        check.release_target = Some(replacement.clone());
        db.save_update_check(&check).unwrap();
        db.discard_checked_target(checked).unwrap();
        assert_eq!(
            db.checked_target("o/r", "v2").unwrap().as_ref(),
            Some(&replacement)
        );
        db.discard_checked_target(&replacement).unwrap();
        assert!(db.get_cached_updates().unwrap().is_empty());
    }

    #[test]
    fn upsert_and_read_filters_has_update() {
        let db = Database::open_in_memory().unwrap();
        db.save_update_check(&row("o/a", "v1.0.0", "v1.1.0", true))
            .unwrap();
        db.save_update_check(&row("o/b", "v2.0.0", "v2.0.0", false))
            .unwrap();
        // 单行版本快径不区分 has_update。
        assert_eq!(
            db.get_cached_update_version("o/a").unwrap(),
            Some(("v1.1.0".to_string(), "notes".to_string()))
        );
        assert_eq!(
            db.get_cached_update_version("o/b").unwrap(),
            Some(("v2.0.0".to_string(), "notes".to_string()))
        );
        // 列表仅 has_update=1。
        let list = db.get_cached_updates().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].app_id, "o/a");
        assert_eq!(list[0].current_version, "v1.0.0");
        assert_eq!(list[0].latest_version, "v1.1.0");
        // 覆盖更新为无更新后列表置空。
        db.save_update_check(&row("o/a", "v1.1.0", "v1.1.0", false))
            .unwrap();
        assert!(db.get_cached_updates().unwrap().is_empty());
    }

    #[test]
    fn rebase_rewrites_installed_version_and_has_update_in_place() {
        let db = Database::open_in_memory().unwrap();
        // 早先按错误的本地版本判定为无更新
        db.save_update_check(&row("yetone/magpie", "v0.1.4095", "v0.1.4095", false))
            .unwrap();
        assert!(db.get_cached_updates().unwrap().is_empty());

        assert!(db
            .rebase_update_result("yetone/magpie", "0.1.3853", true)
            .unwrap());
        let list = db.get_cached_updates().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].current_version, "0.1.3853");
        assert_eq!(list[0].latest_version, "v0.1.4095");

        assert!(!db.rebase_update_result("o/none", "1.0", true).unwrap());
    }

    #[test]
    fn batch_is_atomic_and_prune_keeps_installed() {
        let db = Database::open_in_memory().unwrap();
        db.save_update_checks_batch(&[
            row("o/a", "v1.0.0", "v1.1.0", true),
            row("o/b", "v1.0.0", "v1.1.0", true),
            row("o/gone", "v1.0.0", "v1.1.0", true),
        ])
        .unwrap();
        assert_eq!(db.get_cached_updates().unwrap().len(), 3);
        let pruned = db
            .prune_update_results_not_in(&["o/a".to_string(), "o/b".to_string()])
            .unwrap();
        assert_eq!(pruned, 1);
        assert!(db.get_cached_update_version("o/gone").unwrap().is_none());
        // 空集合跳过不误删。
        assert_eq!(db.prune_update_results_not_in(&[]).unwrap(), 0);
        assert_eq!(db.get_cached_updates().unwrap().len(), 2);
    }

    #[test]
    fn remove_is_idempotent_and_empty_id_noop() {
        let db = Database::open_in_memory().unwrap();
        db.save_update_check(&row("o/a", "v1.0.0", "v1.1.0", true))
            .unwrap();
        assert!(db.remove_update_result("o/a").unwrap());
        assert!(!db.remove_update_result("o/a").unwrap());
        assert!(!db.remove_update_result("   ").unwrap());
        assert!(db.save_update_check(&row("   ", "v1", "v2", true)).is_ok());
    }
}
