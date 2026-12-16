use super::sync::{backfill_cataloged_flags, read_local_manifest};
use crate::db::{catalog::StoredCatalogSnapshot, Database};
use crate::github::{CatalogItem, CatalogService};
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct CatalogSnapshot {
    pub url: String,
    pub items: Vec<CatalogItem>,
    pub etag: Option<String>,
}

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
        item.id = id;
        if !official {
            if !crate::launchpad::preflight::is_osi_allowed_license(
                &item.license,
                &crate::config::get_project_config().license_gate.allowed,
            ) {
                return Err(format!("收录清单第 {} 项未通过开源协议校验", i + 1));
            }
            restrict_extra(item);
        }
    }
    Ok(())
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
    let embedded = crate::config::embedded_catalog_json().as_bytes();
    if let Some(bytes) = crate::config::get_project_config()
        .catalog
        .resolve_local_path()
        .and_then(|path| read_local_manifest(&path).ok())
        .filter(|bytes| bytes != embedded)
    {
        if let Ok(mut items) = serde_json::from_slice::<Vec<CatalogItem>>(&bytes) {
            if !items.is_empty() && prepare_manifest(&mut items, false).is_ok() {
                return Ok(StoredCatalogSnapshot {
                    items,
                    etag: None,
                    trusted: false,
                });
            }
        }
    }
    let mut items: Vec<CatalogItem> = serde_json::from_slice(embedded)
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
    pub fn cached_manifest_etag(
        &self,
        db: &Database,
        url: &str,
    ) -> rusqlite::Result<Option<String>> {
        Ok(cached_snapshot(db, url)?.and_then(|s| s.etag))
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
        let mut graduated = Vec::new();
        for url in official
            .into_iter()
            .chain(extras.iter().map(String::as_str))
        {
            if !sources.insert(url) {
                continue;
            }
            let trusted = official == Some(url) && url == official_url();
            let (snapshot, changed) = if let Some(update) = updates.iter().find(|u| u.url == url) {
                let mut items = update.items.clone();
                prepare_manifest(&mut items, trusted)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
                if trusted {
                    let ids: Vec<_> = items.iter().map(|i| i.id.clone()).collect();
                    graduated = db.retire_custom_apps_in_tx(&ids)?;
                }
                (
                    StoredCatalogSnapshot {
                        items,
                        etag: update.etag.clone(),
                        trusted,
                    },
                    true,
                )
            } else if let Some(cached) = cached_snapshot(db, url)?.filter(|s| !s.trusted || trusted)
            {
                (cached, false)
            } else if trusted {
                (seed_snapshot()?, true)
            } else {
                db.remove_catalog_snapshot_in_tx(url)?;
                continue;
            };
            if changed {
                db.save_catalog_snapshot_in_tx(url, &snapshot)?;
            }
            for item in &snapshot.items {
                if seen.insert(item.id.clone()) {
                    let old_url = previous.remove(&item.id).flatten();
                    // 不动未更新且归属不变的记录，保留详情页补写的动态字段。
                    if changed || old_url.as_deref() != Some(url) {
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
        backfill_cataloged_flags(db)?;
        db.purge_cataloged_repo_cards()?;
        Ok(graduated)
    }
}
