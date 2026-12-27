//! 未收录/被隐藏收藏与关注条目水合：
//! 对 `favorite_ids ∪ watched_ids` 中不在 `full_merged_catalog_apps` 内的条目，
//! 零网络调用 `get_cached_app_details_batch`（带 `CatalogService` 回退与确认图标叠加）与 `get_repo_cards_batch`
//! 补全富卡元数据，保证被 `is_hidden` 隐藏的收录项不退化为空壳。

#[cfg(test)]
use crate::stores::selectors::build_catalog_id_set;
use crate::stores::selectors::{annotate_is_cataloged, LocalAliasStatus};
use crate::theme::DEFAULT_ICON_BG;
use std::collections::{BTreeSet, HashMap, HashSet};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{AppCore, AppSummary, FavoriteEntry, HydratedRepoCard, WatchedApp};
use yezi_core::runtime::CoreRuntime;

const FAVORITE_EXTERNAL_CATEGORY: &str = "external";
const FAVORITE_EXTERNAL_CATEGORY_NAME: &str = "跨平台开源";

pub fn parse_favorite_owner_repo(raw_id: &str) -> (String, String) {
    let clean = raw_id.trim();
    let no_scheme = if let Some(pos) = clean.find("://") {
        &clean[pos + 3..]
    } else {
        clean
    };
    let no_prefix = no_scheme
        .strip_prefix("gh:")
        .or_else(|| no_scheme.strip_prefix("github:"))
        .or_else(|| no_scheme.strip_prefix("GH:"))
        .or_else(|| no_scheme.strip_prefix("GITHUB:"))
        .unwrap_or(no_scheme);
    let parts: Vec<&str> = no_prefix
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() >= 2 {
        let repo = parts[parts.len() - 1]
            .strip_suffix(".git")
            .or_else(|| parts[parts.len() - 1].strip_suffix(".GIT"))
            .unwrap_or(parts[parts.len() - 1])
            .to_string();
        let owner = parts[parts.len() - 2].to_string();
        if !owner.is_empty() && !repo.is_empty() {
            return (owner, repo);
        }
    }
    if let Some(first) = parts.first() {
        return ((*first).to_string(), (*first).to_string());
    }
    (clean.to_string(), clean.to_string())
}

pub fn mark_favorite_uncataloged_row(mut summary: AppSummary) -> AppSummary {
    if summary.core.category.trim().is_empty() {
        summary.core.category = FAVORITE_EXTERNAL_CATEGORY.to_string();
    }
    if summary.core.category_name.trim().is_empty() {
        summary.core.category_name = FAVORITE_EXTERNAL_CATEGORY_NAME.to_string();
    }
    summary.core.is_cataloged = Some(false);
    summary
}

pub fn mark_favorite_row_by_record(mut summary: AppSummary, is_cataloged: bool) -> AppSummary {
    if is_cataloged {
        summary.core.is_cataloged = Some(true);
        summary
    } else {
        mark_favorite_uncataloged_row(summary)
    }
}

pub fn make_favorite_placeholder_summary(fav_id: &str, is_cataloged: bool) -> AppSummary {
    let id = fav_id.trim();
    let (owner, repo) = parse_favorite_owner_repo(id);
    let name = if repo.is_empty() {
        id.to_string()
    } else {
        repo.clone()
    };
    mark_favorite_row_by_record(
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name,
                description_en: Some(String::new()),
                owner,
                repo,
                icon: String::new(),
                icon_bg: DEFAULT_ICON_BG.to_string(),
                description: String::new(),
                stars: 0,
                forks: 0,
                license: String::new(),
                latest_version: String::new(),
                category: FAVORITE_EXTERNAL_CATEGORY.to_string(),
                category_name: FAVORITE_EXTERNAL_CATEGORY_NAME.to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: Vec::new(),
                is_cataloged: Some(is_cataloged),
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        },
        is_cataloged,
    )
}

pub fn build_record_cataloged_map(
    fav_entries: &[FavoriteEntry],
    watch_entries: &[WatchedApp],
) -> HashMap<String, bool> {
    let mut map: HashMap<String, bool> = HashMap::new();
    for e in fav_entries {
        let key = canonical_lookup_id(&e.app_id);
        if key.is_empty() {
            continue;
        }
        map.entry(key)
            .and_modify(|prev| *prev = *prev && e.is_cataloged)
            .or_insert(e.is_cataloged);
    }
    for e in watch_entries {
        let key = canonical_lookup_id(&e.app_id);
        if key.is_empty() {
            continue;
        }
        map.entry(key)
            .and_modify(|prev| *prev = *prev && e.is_cataloged)
            .or_insert(e.is_cataloged);
    }
    map
}

pub fn find_missing_uncataloged_ids(
    favorite_ids: &BTreeSet<String>,
    watched_ids: &BTreeSet<String>,
    catalog_set: &HashSet<String>,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for raw in favorite_ids.iter().chain(watched_ids.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = canonical_lookup_id(trimmed);
        if key.is_empty() || catalog_set.contains(&key) || !seen.insert(key) {
            continue;
        }
        missing.push(trimmed.to_string());
    }
    missing
}

/// 将 `get_cached_app_details_batch` 与 `get_repo_cards_batch` 的水合结果合并，
/// 优先采用更富元数据（平台、星标、简介、名称、图标），缺省回退占位卡，确保被隐藏收录项不退化为空壳。
fn merge_hydrated_indexed(
    missing_ids: &[String],
    detail_rows: &[Option<AppSummary>],
    repo_cards: &[Option<HydratedRepoCard>],
    record_cataloged: &HashMap<String, bool>,
    catalog_ids: &HashSet<String>,
    local_lookup: Option<&LocalAliasStatus>,
) -> Vec<AppSummary> {
    let mut out = Vec::with_capacity(missing_ids.len());
    for (idx, raw_id) in missing_ids.iter().enumerate() {
        let key = canonical_lookup_id(raw_id);
        if key.is_empty() || catalog_ids.contains(&key) {
            continue;
        }
        let detail_opt = detail_rows.get(idx).and_then(|o| o.as_ref());
        let repo_opt = repo_cards
            .get(idx)
            .and_then(|o| o.as_ref())
            .map(|c| &c.summary);
        let is_cataloged = record_cataloged
            .get(&key)
            .copied()
            .or_else(|| detail_opt.and_then(|d| d.core.is_cataloged))
            .or_else(|| repo_opt.and_then(|r| r.core.is_cataloged))
            .unwrap_or(false);

        let base = match (detail_opt, repo_opt) {
            (Some(d), Some(r)) => {
                let mut merged = d.clone();
                if merged.core.platforms.is_empty() && !r.core.platforms.is_empty() {
                    merged.core.platforms = r.core.platforms.clone();
                }
                if merged.core.icon.trim().is_empty() && !r.core.icon.trim().is_empty() {
                    merged.core.icon = r.core.icon.clone();
                }
                if merged.core.description.trim().is_empty()
                    && !r.core.description.trim().is_empty()
                {
                    merged.core.description = r.core.description.clone();
                }
                if merged.core.stars == 0 && r.core.stars > 0 {
                    merged.core.stars = r.core.stars;
                }
                if !merged.core.is_verified && r.core.is_verified {
                    merged.core.is_verified = true;
                }
                merged
            }
            (Some(d), None) => d.clone(),
            (None, Some(r)) => r.clone(),
            (None, None) => make_favorite_placeholder_summary(raw_id, is_cataloged),
        };

        // 本地库首读完成前，旧收藏记录不能覆盖核心刚返回的本地收录标记。
        let tagged = if local_lookup.is_none() && base.core.source.as_deref() == Some("local") {
            base
        } else {
            mark_favorite_row_by_record(base, is_cataloged)
        };
        out.push(annotate_is_cataloged(&tagged, catalog_ids, local_lookup));
    }
    out
}

pub(crate) struct FavoriteHydration {
    ids: Vec<String>,
    details: Vec<Option<AppSummary>>,
    cards: Vec<Option<HydratedRepoCard>>,
    records: HashMap<String, bool>,
}

impl FavoriteHydration {
    pub(crate) fn apply(self, catalog: &crate::stores::CatalogStore) -> Vec<AppSummary> {
        // All IO has completed. Re-test winners against the current catalog;
        // a concurrent successful library commit can consume a missing ID.
        merge_hydrated_indexed(
            &self.ids,
            &self.details,
            &self.cards,
            &self.records,
            catalog.merged_catalog_id_set(),
            catalog.loaded_local_aliases(),
        )
    }
}

/// Request only unlisted IDs; no catalog payload goes to the async worker.
pub(crate) async fn fetch_uncataloged_union(
    core: &CoreRuntime,
    ids: Vec<String>,
) -> FavoriteHydration {
    let fav_entries = core.social().get_favorite_entries().unwrap_or_default();
    let watch_entries = core.social().get_watched_apps().unwrap_or_default();
    let records = build_record_cataloged_map(&fav_entries, &watch_entries);

    let detail = core.detail();
    let (details, cards) = tokio::join!(
        detail.get_cached_app_details_batch(ids.clone()),
        detail.get_repo_cards_batch(ids.clone()),
    );
    FavoriteHydration {
        ids,
        details: details.unwrap_or_default(),
        cards: cards.unwrap_or_default(),
        records,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::db::catalog::StoredCatalogSnapshot;
    use yezi_core::github::models::CatalogItem;
    use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

    fn sample_catalog_item(id: &str, name: &str) -> CatalogItem {
        CatalogItem {
            release_repo: None,
            id: id.to_string(),
            name: name.to_string(),
            owner: "acme".to_string(),
            repo: "hidden-tool".to_string(),
            icon: "https://example.com/icon.png".to_string(),
            icon_bg: "#111111".to_string(),
            description: "Hidden cataloged tool".to_string(),
            description_en: Some("Hidden cataloged tool EN".to_string()),
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            aliases: vec![],
            alternatives: vec![],
            default_version: "1.2.3".to_string(),
            added_at: None,
            released_at: None,
            license: "MIT".to_string(),
            stars: 420,
            forks: 12,
            is_verified: true,
            homepage: None,
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: vec!["windows".to_string(), "linux".to_string()],
            identifiers: HashMap::new(),
        }
    }

    #[test]
    fn favorite_hydration_uses_library_membership_at_delivery_even_when_hidden() {
        let id = "acme/hidden-tool";
        let pending = || {
            let mut detail = make_favorite_placeholder_summary(id, true);
            detail.core.source = Some("local".into());
            detail.core.status = Some("collected".into());
            FavoriteHydration {
                ids: vec![id.into()],
                details: vec![Some(detail)],
                cards: Vec::new(),
                records: HashMap::from([(id.into(), false)]),
            }
        };
        let mut catalog = crate::stores::CatalogStore::new();
        catalog.set_full_catalog_apps(Vec::new());
        catalog.set_uncataloged_extras(pending().apply(&catalog));
        let waiting = &catalog.favorite_by_key(id).unwrap().core;
        assert_eq!(waiting.source.as_deref(), Some("local"));
        assert_eq!(waiting.status.as_deref(), Some("collected"));
        assert_eq!(waiting.is_cataloged, Some(true));

        let late = pending();
        catalog.sync_local_library_from_entries(&[]);
        let removed = late.apply(&catalog);
        for row in [&removed[0], catalog.favorite_by_key(id).unwrap()] {
            assert_eq!(row.core.source, None);
            assert_eq!(row.core.status, None);
            assert_eq!(row.core.is_cataloged, Some(false));
        }

        let late = pending();
        catalog.set_show_custom(false);
        catalog.sync_local_library_from_entries(&[yezi_core::db::CustomAppEntry {
            id: id.into(),
            item: sample_catalog_item(id, "Hidden Tool"),
            status: "submitted".into(),
            pr_url: None,
            created_at: 1,
            updated_at: 1,
            archived: false,
            can_delete_archive: false,
            version_token: "v1".into(),
        }]);
        let hidden = late.apply(&catalog);
        for row in [&hidden[0], catalog.favorite_by_key(id).unwrap()] {
            assert_eq!(row.core.source.as_deref(), Some("local"));
            assert_eq!(row.core.status.as_deref(), Some("submitted"));
            assert_eq!(row.core.is_cataloged, Some(true));
        }

        catalog.set_show_custom(true);
        assert!(pending().apply(&catalog).is_empty());
    }

    #[tokio::test]
    async fn hidden_cataloged_favorite_hydrates_rich_metadata_without_degrading_to_shell() {
        let dir = tempfile::tempdir().unwrap();
        {
            let pre_db = yezi_core::db::Database::open(dir.path().join("yezi.db")).unwrap();
            let source = "https://example.org/favorites-fixture.json";
            let item = sample_catalog_item("acme/hidden-tool", "Hidden Tool");
            pre_db
                .with_immediate_transaction(|| {
                    pre_db.set_setting(
                        "catalog_source_urls",
                        &serde_json::json!([source]).to_string(),
                    )?;
                    pre_db.save_catalog_snapshot_in_tx(
                        source,
                        &StoredCatalogSnapshot {
                            items: vec![item],
                            etag: None,
                            trusted: false,
                        },
                    )
                })
                .unwrap();
        }
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();

        rt.updates()
            .set_app_hidden("acme/hidden-tool", true)
            .unwrap();
        rt.social().toggle_favorite("acme/hidden-tool").unwrap();

        // Full catalog apps returned by `search_apps("")` excludes hidden items:
        let visible_catalog = rt.catalog().search_apps("", None, None).await.unwrap();
        assert!(
            visible_catalog
                .iter()
                .all(|a| a.core.id != "acme/hidden-tool"),
            "hidden item must be excluded from visible catalog"
        );

        let mut favs = BTreeSet::new();
        favs.insert("acme/hidden-tool".to_string());
        let missing = find_missing_uncataloged_ids(
            &favs,
            &BTreeSet::new(),
            &build_catalog_id_set(&visible_catalog),
        );
        assert_eq!(missing, vec!["acme/hidden-tool".to_string()]);

        let mut store = crate::stores::CatalogStore::new();
        store.set_full_catalog_apps(visible_catalog);
        let hydrated = fetch_uncataloged_union(&rt, missing).await.apply(&store);
        assert_eq!(hydrated.len(), 1);
        let row = &hydrated[0];
        assert_eq!(row.core.id, "acme/hidden-tool");
        assert_eq!(row.core.name, "Hidden Tool");
        assert_eq!(row.core.description, "Hidden cataloged tool");
        assert_eq!(row.core.platforms, vec!["windows", "linux"]);
        assert_eq!(row.core.stars, 420);
        assert_ne!(row.core.category, "external");
    }
}
