use super::sync::{backfill_cataloged_flags, CatalogVia};
use crate::db::{catalog::StoredCatalogSnapshot, Database};
use crate::github::{CatalogItem, CatalogService};
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct CatalogSnapshot {
    pub url: String,
    pub items: Vec<CatalogItem>,
    pub etag: Option<String>,
    pub via: CatalogVia,
}

// 不是可配置的 HTTP(S) 或文件源，且不复用官方快照的 URL/ETag。
const OFFICIAL_SUPPLEMENT: &str = "internal:catalog-official-supplement";

pub(super) fn official_url() -> &'static str {
    static URL: OnceLock<String> = OnceLock::new();
    URL.get_or_init(|| {
        crate::config::ProjectConfig::default()
            .catalog
            .default_source_url
    })
    .trim()
}

fn public_link(raw: &str) -> Option<reqwest::Url> {
    if raw.contains(['\\', '\r', '\n', '\t']) {
        return None;
    }
    let url = reqwest::Url::parse(raw).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn restrict_extra(item: &mut CatalogItem) {
    item.is_verified = false;
    item.identifiers.clear();
    item.install_dirs.clear();
    item.search_subdirs.clear();
    item.publishers.clear();
    item.homepage = item
        .homepage
        .as_deref()
        .and_then(public_link)
        .map(Into::into);
    // 图标会自动加载，不能让第三方清单指定本地路径或任意网络目标。
    item.icon = public_link(&item.icon)
        .filter(|url| {
            url.scheme() == "https"
                && url.port().is_none()
                && matches!(
                    url.domain(),
                    Some(
                        "raw.githubusercontent.com"
                            | "avatars.githubusercontent.com"
                            | "user-images.githubusercontent.com"
                    )
                )
        })
        .map(Into::into)
        .unwrap_or_default();
    if !item.icon_bg.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
    }) {
        item.icon_bg.clear();
    }
}

/// 单源校验失败时整份丢弃，由同步层保留该源旧快照。额外源可以发布空清单撤下全部条目。
pub fn prepare_manifest(items: &mut [CatalogItem], official: bool) -> Result<(), String> {
    if official && items.is_empty() {
        return Err("官方收录清单不能为空".into());
    }
    for (i, item) in items.iter_mut().enumerate() {
        let id = crate::forge::canonical_app_id(&item.id)
            .ok_or_else(|| format!("收录清单第 {} 项应用标识无效", i + 1))?;
        if crate::forge::canonical_app_id(&id).as_ref() != Some(&id)
            || !id.eq_ignore_ascii_case(&format!("{}/{}", item.owner, item.repo))
            || !item
                .owner
                .bytes()
                .chain(item.repo.bytes())
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        {
            return Err(format!("收录清单第 {} 项仓库坐标与应用标识不符", i + 1));
        }
        if item.released_at.as_deref().is_some_and(|day| {
            day.len() != 10 || crate::date_utils::parse_iso_timestamp_ms(day).is_none()
        }) {
            return Err(format!(
                "收录清单第 {} 项发布日期必须是有效的 YYYY-MM-DD",
                i + 1
            ));
        }
        item.id = id;
        let release = item.effective_release_repo()?;
        if !official {
            if !release.eq_ignore_ascii_case(&item.id) {
                return Err(format!("收录清单第 {} 项无权指定独立 release_repo", i + 1));
            }
            item.release_repo = None;
            if !has_allowed_license(item) {
                return Err(format!("收录清单第 {} 项未通过开源协议校验", i + 1));
            }
            restrict_extra(item);
        }
    }
    Ok(())
}

pub fn has_allowed_license(item: &CatalogItem) -> bool {
    // 第三方源缺少官方人工复核，不能凭特殊许可标识直接进入目录。
    yezi_model::license::no_claude_id(&item.license).is_none()
        && yezi_model::license::is_allowed_license(
            &item.license,
            &crate::config::get_project_config().license_gate.allowed,
        )
}

/// 镜像不是官方权威源，仅保留满足第三方源门禁的条目。
pub fn prepare_mirrored_manifest(items: &mut Vec<CatalogItem>) -> Result<(), String> {
    items.retain(|item| {
        has_allowed_license(item)
            && item
                .effective_release_repo()
                .is_ok_and(|repo| repo.eq_ignore_ascii_case(&item.id))
    });
    if items.is_empty() {
        return Err("镜像收录清单没有可用条目".into());
    }
    prepare_manifest(items, false)
}

fn cached_snapshot(db: &Database, url: &str) -> rusqlite::Result<Option<StoredCatalogSnapshot>> {
    let Some(mut snapshot) = db.catalog_snapshot(url)? else {
        return Ok(None);
    };
    if (snapshot.trusted && url != official_url())
        || prepare_manifest(&mut snapshot.items, snapshot.trusted).is_err()
    {
        return Ok(None);
    }
    Ok(Some(snapshot))
}

fn seed_snapshot() -> rusqlite::Result<StoredCatalogSnapshot> {
    let mut items: Vec<CatalogItem> =
        serde_json::from_str(crate::db::catalog::embedded_catalog_json())
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    prepare_manifest(&mut items, true)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    Ok(StoredCatalogSnapshot {
        items,
        etag: None,
        trusted: true,
    })
}

impl CatalogService {
    /// Only active rows from the original trusted manifest. The merged catalog may
    /// contain local edits and detail backfills that have no public provenance.
    pub fn public_catalog_originals(&self, db: &Database) -> rusqlite::Result<Vec<CatalogItem>> {
        db.in_read_scope(|| {
            let url = official_url();
            let Some(mut snapshot) = cached_snapshot(db, url)?.filter(|s| s.trusted) else {
                return Ok(Vec::new());
            };
            // Reconciliation assigns the first occurrence of a canonical ID.
            let mut owners = db.catalog_app_sources()?;
            snapshot
                .items
                .retain(|item| owners.remove(&item.id).flatten().as_deref() == Some(url));
            Ok(snapshot.items)
        })
    }

    pub fn cached_manifest_etag(
        &self,
        db: &Database,
        url: &str,
    ) -> rusqlite::Result<Option<String>> {
        // 拿到直连全量响应才能撤下镜像补位条目，即使官方 ETag 本身没有改变。
        if url == official_url() {
            if db.has_catalog_source_snapshot(OFFICIAL_SUPPLEMENT)? {
                return Ok(None);
            }
        } else if db.catalog_snapshot_is_trusted(url)? {
            return Ok(None);
        }
        db.get_catalog_source_etag(url)
    }

    /// HTTP conditional requests may use only a snapshot whose exact contents
    /// passed validation. A body/validator write invalidates this bit in SQLite;
    /// inspecting it never loads the body into the conditional request path.
    pub fn conditional_manifest_etag(
        &self,
        db: &Database,
        url: &str,
    ) -> rusqlite::Result<Option<String>> {
        if !db.can_reuse_catalog_source_etag(url)? {
            return Ok(None);
        }
        self.cached_manifest_etag(db, url)
    }

    /// 与设置写入共用调用方事务；在提交前 read_projection、提交后 publish_projection。
    /// 未更新的活跃源（304 或拉取失败）沿用各自快照，不从旧聚合表推断官方条目。
    pub fn reconcile_sources(
        &self,
        db: &Database,
        official: Option<&str>,
        extras: &[String],
        updates: &[CatalogSnapshot],
    ) -> rusqlite::Result<Vec<String>> {
        db.require_transaction()?;
        let mut sources = HashSet::new();
        let mut seen = HashSet::new();
        let mut previous = db.catalog_app_sources()?;
        let previous_official_trusted = db.catalog_snapshot_is_trusted(official_url())?;
        let mut graduated = Vec::new();
        let mut ownership_changed = Vec::new();
        let mut ownership_added = false;
        let official_enabled = official == Some(official_url());
        let official_update = official
            .filter(|_| official_enabled)
            .and_then(|url| updates.iter().find(|u| u.url == url));
        let direct_update = official_update.filter(|u| u.via == CatalogVia::Direct);
        let supplement =
            (official_enabled && direct_update.is_none()).then_some(OFFICIAL_SUPPLEMENT);

        for url in official
            .into_iter()
            .chain(extras.iter().map(String::as_str))
            .filter(|url| *url != OFFICIAL_SUPPLEMENT)
            .chain(supplement)
        {
            if !sources.insert(url) {
                continue;
            }
            let supplement = url == OFFICIAL_SUPPLEMENT;
            let official_slot = official_enabled && url == official_url();
            let update = if supplement {
                official_update
            } else if official_slot {
                direct_update
            } else {
                updates.iter().find(|u| u.url == url)
            };
            let (snapshot, changed) = if let Some(update) = update {
                let trusted = official_slot && update.via == CatalogVia::Direct;
                let mut items = update.items.clone();
                let validity = if supplement {
                    prepare_mirrored_manifest(&mut items)
                } else if update.via == CatalogVia::Mirror {
                    Err("仅官方收录清单可使用镜像".into())
                } else {
                    prepare_manifest(&mut items, trusted)
                };
                validity.map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
                if trusted {
                    let ids: Vec<_> = items.iter().map(|i| i.id.clone()).collect();
                    graduated = db.retire_custom_apps_in_tx(&ids)?;
                }
                (
                    StoredCatalogSnapshot {
                        items,
                        etag: if supplement {
                            None
                        } else {
                            update.etag.clone()
                        },
                        trusted,
                    },
                    true,
                )
            } else if let Some(cached) =
                // 官方槽位只复用可信快照，不能让旧的本地种子继续遮蔽内置清单。
                cached_snapshot(db, url)?.filter(|s| s.trusted == official_slot)
            {
                (cached, false)
            } else if official_slot {
                (seed_snapshot()?, true)
            } else {
                db.remove_catalog_snapshot_in_tx(url)?;
                continue;
            };
            if changed {
                db.save_catalog_snapshot_in_tx(url, &snapshot)?;
            }
            // A verified existing snapshot (including a v13 cache read during
            // bootstrap) can participate without an extra round trip or rewrite.
            if snapshot.etag.is_some() {
                db.confirm_catalog_source_snapshot_in_tx(url)?;
            }
            for item in &snapshot.items {
                if seen.insert(item.id.clone()) {
                    let old_source = previous.remove(&item.id);
                    let old_url = old_source.as_ref().and_then(Option::as_deref);
                    // 旧本地种子和官方快照可共用一个 URL，但权限变化仍需清除派生详情。
                    let previously_trusted = url == official_url() && previous_official_trusted;
                    let same_source =
                        old_url == Some(url) && previously_trusted == snapshot.trusted;
                    if old_source.is_none() {
                        ownership_added = true;
                    } else if !same_source {
                        ownership_changed.push(item.id.clone());
                    }
                    // 不动未更新且归属不变的记录，保留详情页补写的动态字段。
                    if changed || !same_source {
                        db.upsert_catalog_item_in_tx(item, url)?;
                    }
                }
            }
        }
        for url in db.catalog_snapshot_urls()? {
            if !sources.contains(url.as_str()) {
                db.remove_catalog_snapshot_in_tx(&url)?;
            }
        }
        for id in previous.keys() {
            db.remove_catalog_item_in_tx(id)?;
        }
        if !previous.is_empty() || !ownership_changed.is_empty() {
            let cataloged_ids = db.list_cataloged_ids()?;
            for id in previous.keys().chain(&ownership_changed) {
                db.invalidate_catalog_overlay_in_tx(id, cataloged_ids.contains(id))?;
            }
        }
        if db.reconcile_release_sources_in_tx()?
            || ownership_added
            || !ownership_changed.is_empty()
            || !previous.is_empty()
            || !graduated.is_empty()
        {
            db.bump_catalog_projection_revision_in_tx()?;
        }
        backfill_cataloged_flags(db)?;
        db.purge_cataloged_repo_cards()?;
        Ok(graduated)
    }
}
