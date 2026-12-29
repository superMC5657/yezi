use super::*;
use crate::db::Database;
use std::collections::HashMap;

fn item(id: &str) -> CatalogItem {
    let (owner, repo) = id.split_once('/').unwrap();
    CatalogItem {
        release_repo: None,
        id: id.to_string(),
        name: repo.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: "desc".to_string(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v1.0.0".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 10,
        forks: 1,
        is_verified: true,
        homepage: Some("https://example.com".to_string()),
        platforms: vec!["windows".to_string()],
        identifiers: HashMap::new(),
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
    }
}

fn seed_repo_card(db: &Database, id: &str) {
    let (owner, repo) = id.split_once('/').unwrap();
    db.exec_write(
        "INSERT OR REPLACE INTO repo_card_cache (id, owner, repo, updated_at) VALUES (?1, ?2, ?3, 1)",
        rusqlite::params![id, owner, repo],
    )
    .unwrap();
}

fn has_repo_card(db: &Database, id: &str) -> bool {
    db.get_repo_card(id).unwrap().is_some()
}

fn fav_flag(db: &Database, id: &str) -> bool {
    db.get_favorite_entries()
        .unwrap()
        .into_iter()
        .find(|f| f.app_id == id)
        .map(|f| f.is_cataloged)
        .unwrap()
}

#[test]
fn apply_remote_manifest_overwrites_retires_backfills_purges_and_refreshes_memory() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    db.seed_catalog_apps_if_empty(&[item("o/old")]).unwrap();
    svc.initialize_from_db(&db);
    db.add_favorite("o/old", true).unwrap();
    db.add_favorite("o/new", false).unwrap();
    let mut draft = item("o/new");
    draft.is_verified = false;
    db.upsert_custom_app_payload(&draft).unwrap();
    db.mark_custom_app_collected("o/new").unwrap();
    seed_repo_card(&db, "o/fresh");

    let url = "https://example.com/catalog.json";
    let graduated = svc
        .apply_remote_manifest(
            &db,
            &[item("o/new"), item("o/fresh")],
            Some((url, "W/\"v2\"", 1_700_000_000)),
        )
        .unwrap();

    assert_eq!(graduated, vec!["o/new".to_string()]);
    assert!(db.get_catalog_app("o/old").unwrap().is_none());
    assert!(db.get_custom_app("o/new").unwrap().unwrap().archived);
    assert!(!fav_flag(&db, "o/old"));
    assert!(fav_flag(&db, "o/new"));
    assert!(!has_repo_card(&db, "o/fresh"));
    assert_eq!(db.get_etag(url).unwrap().as_deref(), Some("W/\"v2\""));
    assert!(!svc.is_cataloged("o/old"));
    assert!(svc.get_remote_catalog_item("o/fresh").is_some());
    assert!(svc.get_collected_item("o/new").is_none());
}

#[test]
fn apply_remote_manifest_failure_rolls_back_and_keeps_memory() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    db.seed_catalog_apps_if_empty(&[item("o/keep")]).unwrap();
    svc.initialize_from_db(&db);
    db.exec_write("DROP TABLE api_etag_cache", []).unwrap();

    let res = svc.apply_remote_manifest(
        &db,
        &[item("o/other")],
        Some(("https://example.com/c.json", "e", 1)),
    );
    assert!(res.is_err());
    assert!(db.get_catalog_app("o/keep").unwrap().is_some());
    assert!(svc.is_cataloged("o/keep"));
    assert!(!svc.is_cataloged("o/other"));
}

#[test]
fn initialize_from_db_loads_overlay_backfills_flags_and_purges_cards() {
    let db = Database::open_in_memory().unwrap();
    db.seed_catalog_apps_if_empty(&[item("o/remote")]).unwrap();
    db.upsert_custom_app_payload(&item("o/local")).unwrap();
    db.mark_custom_app_collected("o/local").unwrap();
    db.add_favorite("o/local", false).unwrap();
    seed_repo_card(&db, "o/remote");
    seed_repo_card(&db, "o/free");

    let svc = CatalogService::new_empty();
    svc.initialize_from_db(&db);

    assert!(svc.is_cataloged("o/remote"));
    assert!(svc.get_collected_item("o/local").is_some());
    assert!(fav_flag(&db, "o/local"));
    assert!(!has_repo_card(&db, "o/remote"));
    assert!(has_repo_card(&db, "o/free"));
}

#[test]
fn collect_local_app_syncs_memory_flags_icon_slot_and_purges_card() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let mut draft = item("o/app");
    draft.icon = "https://cdn.example.com/app.png".to_string();
    svc.save_custom_draft(&db, draft).unwrap();
    db.add_favorite("o/app", false).unwrap();
    seed_repo_card(&db, "o/app");
    assert!(!svc.is_cataloged("o/app"));

    let entry = svc.collect_local_app(&db, "O/App").unwrap();
    assert!(!entry.item.is_verified);
    assert!(svc.get_catalog_item("o/app").is_some());
    assert!(fav_flag(&db, "o/app"));
    assert!(!has_repo_card(&db, "o/app"));
    let cycle = db.get_icon_cycle("o/app").unwrap().unwrap();
    assert!(cycle.is_cataloged);
    assert_eq!(cycle.l1_url, "https://cdn.example.com/app.png");
    assert_eq!(cycle.level, 1);
}

#[test]
fn save_custom_draft_on_active_library_entry_purges_repo_card() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    svc.save_custom_draft(&db, item("o/app")).unwrap();
    svc.collect_local_app(&db, "o/app").unwrap();
    seed_repo_card(&db, "o/app");

    let mut edited = item("o/app");
    edited.description = "edited".to_string();
    edited.icon = "https://cdn.example.com/new.png".to_string();
    let entry = svc.save_custom_draft(&db, edited).unwrap();

    assert!(crate::db::custom_apps::is_local_library_status(
        &entry.status
    ));
    assert!(!has_repo_card(&db, "o/app"));
    assert_eq!(
        svc.get_collected_item("o/app").unwrap().description,
        "edited"
    );
    let cycle = db.get_icon_cycle("o/app").unwrap().unwrap();
    assert_eq!(cycle.l1_url, "https://cdn.example.com/new.png");
}

#[test]
fn save_custom_draft_rejects_invalid_and_forces_unverified() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let mut bad = item("o/app");
    bad.id = "O/App".to_string();
    assert!(svc.save_custom_draft(&db, bad).is_err());

    let entry = svc.save_custom_draft(&db, item("o/app")).unwrap();
    assert!(!entry.item.is_verified);
    assert!(!svc.is_cataloged("o/app"));
}

#[test]
fn revert_and_delete_leave_catalog_and_clear_icon_slot() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let mut draft = item("o/app");
    draft.icon = "https://cdn.example.com/app.png".to_string();
    svc.save_custom_draft(&db, draft).unwrap();
    svc.collect_local_app(&db, "o/app").unwrap();
    db.add_favorite("o/app", true).unwrap();

    svc.revert_collected_to_draft(&db, "o/app").unwrap();
    assert!(!svc.is_cataloged("o/app"));
    assert!(!fav_flag(&db, "o/app"));
    let cycle = db.get_icon_cycle("o/app").unwrap().unwrap();
    assert!(!cycle.is_cataloged);
    assert!(cycle.l1_url.is_empty());

    svc.collect_local_app(&db, "o/app").unwrap();
    assert!(svc.is_cataloged("o/app"));
    let token = db.get_custom_app("o/app").unwrap().unwrap().version_token;
    assert!(svc.delete_custom_app(&db, "o/app", &token).unwrap());
    assert!(!svc.is_cataloged("o/app"));
    assert!(db.get_custom_app("o/app").unwrap().is_none());
    assert!(!fav_flag(&db, "o/app"));
    assert!(!db.get_icon_cycle("o/app").unwrap().unwrap().is_cataloged);
    assert!(!svc.delete_custom_app(&db, "o/app", &token).unwrap());
}

#[test]
fn mark_submitted_and_withdraw_keep_entry_in_library() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    svc.save_custom_draft(&db, item("o/app")).unwrap();
    assert!(svc
        .mark_submitted(&db, "o/app", "https://github.com/x/y/issues/1")
        .is_err());

    svc.collect_local_app(&db, "o/app").unwrap();
    let entry = svc
        .mark_submitted(&db, "o/app", "https://github.com/x/y/issues/1")
        .unwrap();
    assert_eq!(
        entry.status,
        crate::db::custom_apps::CUSTOM_APP_STATUS_SUBMITTED
    );
    assert!(svc.is_cataloged("o/app"));

    let entry = svc.withdraw_submitted(&db, "o/app").unwrap();
    assert!(entry.pr_url.is_none());
    assert!(svc.is_cataloged("o/app"));
}

#[test]
fn backfill_platforms_updates_empty_db_and_memory_and_keeps_populated() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let mut remote = item("o/remote");
    remote.platforms.clear();
    let mut local = item("o/local");
    local.platforms.clear();
    let mut populated = item("o/populated");
    populated.platforms = vec!["macos".to_string()];

    db.seed_catalog_apps_if_empty(&[remote, populated]).unwrap();
    db.upsert_custom_app_payload(&local).unwrap();
    db.mark_custom_app_collected("o/local").unwrap();
    svc.initialize_from_db(&db);

    svc.backfill_platforms(&db, "o/remote", &[]).unwrap();
    assert!(svc
        .get_remote_catalog_item("o/remote")
        .unwrap()
        .platforms
        .is_empty());

    svc.backfill_platforms(&db, "O/Remote", &["linux".to_string()])
        .unwrap();
    assert_eq!(
        svc.get_remote_catalog_item("o/remote").unwrap().platforms,
        vec!["linux".to_string()]
    );
    assert_eq!(
        db.get_catalog_app("o/remote").unwrap().unwrap().platforms,
        vec!["linux".to_string()]
    );

    svc.backfill_platforms(&db, "o/local", &["windows".to_string()])
        .unwrap();
    assert_eq!(
        svc.get_collected_item("o/local").unwrap().platforms,
        vec!["windows".to_string()]
    );
    assert_eq!(
        db.get_custom_app("o/local")
            .unwrap()
            .unwrap()
            .item
            .platforms,
        vec!["windows".to_string()]
    );

    svc.backfill_platforms(&db, "o/populated", &["linux".to_string()])
        .unwrap();
    assert_eq!(
        svc.get_remote_catalog_item("o/populated")
            .unwrap()
            .platforms,
        vec!["macos".to_string()]
    );
    assert_eq!(
        db.get_catalog_app("o/populated")
            .unwrap()
            .unwrap()
            .platforms,
        vec!["macos".to_string()]
    );
}

#[test]
fn editor_create_is_exclusive_even_for_archived_rows_and_edits_keep_scan_metadata() {
    use crate::db::custom_apps::DraftWrite::{Create, Edit, MoveIn};
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let mut original = item("o/app");
    original.install_dirs = vec!["Local".into()];
    original.search_subdirs = vec!["bin".into()];
    original.publishers = vec!["Owner".into()];
    assert!(svc
        .write_custom_draft(&db, original.clone(), Edit("missing".into()))
        .is_err());
    assert!(db.get_custom_app("o/app").unwrap().is_none());
    let first = svc.write_custom_draft(&db, original, MoveIn).unwrap();
    assert!(!first.item.is_verified);
    let mut changed = item("o/app");
    changed.name = "Changed".into();
    assert_eq!(
        svc.write_custom_draft(&db, changed.clone(), Create)
            .unwrap_err()
            .kind(),
        crate::AppErrorKind::DraftIdConflict
    );
    assert_eq!(
        db.get_custom_app("o/app").unwrap().unwrap().item.name,
        "app"
    );
    let edited = svc
        .write_custom_draft(&db, changed, Edit(first.version_token))
        .unwrap();
    assert_eq!(edited.item.name, "Changed");
    assert_eq!(edited.item.install_dirs, ["Local"]);
    assert_eq!(edited.item.search_subdirs, ["bin"]);
    assert_eq!(edited.item.publishers, ["Owner"]);
    assert_eq!(edited.item.stars, first.item.stars);
    let mut copy = edited.item;
    copy.id = "o/new".into();
    copy.repo = "new".into();
    let copy = svc.write_custom_draft(&db, copy, Create).unwrap().item;
    assert!(
        copy.install_dirs.is_empty()
            && copy.search_subdirs.is_empty()
            && copy.publishers.is_empty()
    );
    assert_eq!((copy.stars, copy.forks), (0, 0));
    svc.apply_remote_manifest(&db, &[item("o/app")], None)
        .unwrap();
    assert!(svc.write_custom_draft(&db, item("o/app"), Create).is_err());
    let archived = db.get_custom_app("o/app").unwrap().unwrap();
    assert!(archived.archived);
    assert_eq!(archived.item.name, "Changed");
    // Legacy/restore still replaces payload, preserving row state.
    let restored = svc.save_custom_draft(&db, item("o/app")).unwrap();
    assert!(restored.archived);
    assert!(restored.item.publishers.is_empty());
}

#[test]
fn stale_editor_cannot_overwrite_collected_submitted_or_archived_rows() {
    use crate::db::custom_apps::DraftWrite::{Create, Edit};
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let id = "o/app";
    let initial = svc.write_custom_draft(&db, item(id), Create).unwrap();
    let mut stale = initial.item;
    stale.description.clear();
    let check = || {
        assert!(svc
            .write_custom_draft(&db, stale.clone(), Edit(initial.version_token.clone()))
            .is_err());
        assert!(!db
            .get_custom_app(id)
            .unwrap()
            .unwrap()
            .item
            .description
            .is_empty());
    };
    svc.collect_local_app(&db, id).unwrap();
    check();
    svc.mark_submitted(&db, id, "https://github.com/o/app/issues/1")
        .unwrap();
    check();
    svc.apply_remote_manifest(&db, &[item(id)], None).unwrap();
    check();
}

#[test]
fn racing_creators_only_persist_the_winner() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("drafts.db");
    let start = std::sync::Arc::new(std::sync::Barrier::new(2));
    let writers = ["first", "second"].map(|name| {
        let db = Database::open(&path).unwrap();
        let start = start.clone();
        std::thread::spawn(move || {
            let mut draft = item("o/app");
            draft.name = name.to_string();
            let service = CatalogService::new_empty();
            start.wait();
            service
                .write_custom_draft(&db, draft, crate::db::custom_apps::DraftWrite::Create)
                .map(|entry| entry.item.name)
                .map_err(|e| e.to_string())
        })
    });
    let results = writers.map(|writer| writer.join().unwrap());
    let winners: Vec<_> = results
        .iter()
        .filter_map(|result| result.as_ref().ok())
        .collect();
    assert_eq!(winners.len(), 1);
    assert!(results
        .iter()
        .any(|r| r.as_ref().is_err_and(|msg| msg.contains("已存在"))));
    let saved = Database::open(path)
        .unwrap()
        .get_custom_app("o/app")
        .unwrap()
        .unwrap();
    assert_eq!(&saved.item.name, winners[0]);
}

const A: &str = "https://a.example/catalog.json";
const B: &str = "https://b.example/catalog.json";

fn snapshot(url: &str, tag: &str, ids: &[&str]) -> CatalogSnapshot {
    CatalogSnapshot {
        url: url.into(),
        etag: Some(tag.into()),
        via: CatalogVia::Direct,
        items: ids
            .iter()
            .map(|id| {
                let mut row = item(id);
                row.name = tag.into();
                row
            })
            .collect(),
    }
}

fn reconcile(
    svc: &CatalogService,
    db: &Database,
    official: Option<&str>,
    extras: &[&str],
    updates: &[CatalogSnapshot],
) -> Vec<String> {
    let extras: Vec<_> = extras.iter().map(|url| url.to_string()).collect();
    let (graduated, projection) = db
        .with_immediate_transaction(|| {
            let ids = svc.reconcile_sources(db, official, &extras, updates)?;
            Ok((ids, svc.read_projection(db)?))
        })
        .unwrap();
    svc.publish_projection(projection);
    graduated
}

#[test]
fn ordered_snapshots_survive_restart_and_reveal_shadowed_rows_without_refetch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sources.db");
    let db = Database::open(&path).unwrap();
    let official = sources::official_url();
    let svc = CatalogService::new_empty();
    db.add_favorite("o/b", false).unwrap();
    db.watch_app("o/b", false).unwrap();
    seed_repo_card(&db, "o/b");
    let mut a = snapshot(A, "a", &["O/Shared", "o/x", "o/X", "o/a"]);
    a.items[2].name = "duplicate".into();
    reconcile(
        &svc,
        &db,
        Some(official),
        &[A, B],
        &[
            snapshot(B, "b", &["o/shared", "o/x", "o/b"]),
            a,
            snapshot(official, "official", &["o/shared"]),
        ],
    );
    assert_eq!(svc.get_catalog_count(), 4);
    assert_eq!(svc.get_trusted_catalog_items().len(), 1);
    assert_eq!(
        svc.get_trusted_catalog_item("o/shared").unwrap().name,
        "official"
    );
    assert_eq!(svc.get_catalog_item("o/x").unwrap().name, "a");
    assert!(fav_flag(&db, "o/b"));
    assert!(db.get_watched_apps().unwrap()[0].is_cataloged);
    assert!(!has_repo_card(&db, "o/b"));
    db.exec_write(
        "UPDATE catalog_apps SET stars=444, detail_synced_at=123 WHERE id='o/b'",
        [],
    )
    .unwrap();
    drop(db);

    let db = Database::open(path).unwrap();
    let svc = CatalogService::new_empty();
    reconcile(&svc, &db, Some(official), &[A, B], &[]);
    assert_eq!(svc.get_catalog_item("o/b").unwrap().stars, 444);
    reconcile(&svc, &db, None, &[B, A], &[]);
    assert_eq!(svc.get_catalog_item("o/shared").unwrap().name, "b");
    assert_eq!(svc.get_catalog_item("o/x").unwrap().name, "b");
    assert!(svc.get_trusted_catalog_items().is_empty());
    assert_eq!(svc.cached_manifest_etag(&db, official).unwrap(), None);
    let mut replacement = snapshot(A, "a2", &["o/z"]);
    replacement.etag = None;
    reconcile(&svc, &db, None, &[A, B], &[replacement]);
    assert_eq!(svc.cached_manifest_etag(&db, A).unwrap(), None);
    assert_eq!(
        svc.cached_manifest_etag(&db, B).unwrap().as_deref(),
        Some("b")
    );
    assert_eq!(svc.get_catalog_item("o/b").unwrap().stars, 444);
    assert!(svc.get_catalog_item("o/a").is_none());
    assert_eq!(svc.get_catalog_item("o/z").unwrap().name, "a2");
    reconcile(&svc, &db, None, &[A], &[]);
    assert!(svc.get_catalog_item("o/b").is_none());
    assert!(!fav_flag(&db, "o/b"));
    assert!(!db.get_watched_apps().unwrap()[0].is_cataloged);
    assert!(db.catalog_snapshot(B).unwrap().is_none());
    reconcile(&svc, &db, None, &[A], &[snapshot(A, "empty", &[])]);
    assert_eq!(svc.get_catalog_count(), 0);
    assert_eq!(
        svc.cached_manifest_etag(&db, A).unwrap().as_deref(),
        Some("empty")
    );
    reconcile(&svc, &db, None, &[], &[]);
    assert_eq!(db.count_catalog_apps().unwrap(), 0);
    assert!(db.catalog_snapshot_urls().unwrap().is_empty());
}

#[test]
fn untrusted_source_never_retires_or_shadows_local_library_or_supplies_scanner_metadata() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let mut local = item("o/local");
    local.name = "mine".into();
    svc.save_custom_draft(&db, local).unwrap();
    svc.collect_local_app(&db, "o/local").unwrap();
    svc.save_custom_draft(&db, item("o/draft")).unwrap();
    let mut extra = snapshot(A, "extra", &["o/local", "o/draft", "o/tool"]);
    let tool = &mut extra.items[2];
    tool.identifiers
        .insert("windows".into(), vec!["bad.exe".into()]);
    tool.install_dirs.push("bad".into());
    tool.search_subdirs.push("bad".into());
    tool.publishers.push("bad".into());
    tool.icon = "file:///tmp/bad".into();
    tool.icon_bg = "url(https://example.com/bad)".into();
    tool.homepage = Some("https://user:pw@example.com/".into());
    // 覆写 [catalog].default_source_url 也不能获取官方权限。
    assert!(reconcile(&svc, &db, Some(A), &[], &[extra]).is_empty());
    assert!(!db.get_custom_app("o/local").unwrap().unwrap().archived);
    assert!(!db.get_custom_app("o/draft").unwrap().unwrap().archived);
    assert_eq!(svc.get_catalog_item("o/local").unwrap().name, "mine");
    assert_eq!(
        svc.get_trusted_catalog_item("o/local").unwrap().name,
        "mine"
    );
    assert!(db.get_catalog_app("o/local").unwrap().is_none());
    assert!(svc.get_trusted_catalog_item("o/tool").is_none());
    let tool = svc.get_catalog_item("o/tool").unwrap();
    assert!(!tool.is_verified);
    assert!(
        tool.identifiers.is_empty()
            && tool.install_dirs.is_empty()
            && tool.search_subdirs.is_empty()
            && tool.publishers.is_empty()
    );
    assert!(tool.icon.is_empty() && tool.icon_bg.is_empty() && tool.homepage.is_none());
    assert!(!db.catalog_snapshot(A).unwrap().unwrap().items[2].is_verified);
    svc.revert_collected_to_draft(&db, "o/local").unwrap();
    assert_eq!(svc.get_catalog_item("o/local").unwrap().name, "extra");
    assert!(svc.get_trusted_catalog_item("o/local").is_none());
    svc.collect_local_app(&db, "o/local").unwrap();
    assert_eq!(svc.get_catalog_item("o/local").unwrap().name, "mine");
    let official = sources::official_url();
    let ids = reconcile(
        &svc,
        &db,
        Some(official),
        &[A],
        &[snapshot(official, "official", &["o/draft"])],
    );
    assert_eq!(ids, ["o/draft"]);
    assert!(db.get_custom_app("o/draft").unwrap().unwrap().archived);
    assert_eq!(
        svc.get_trusted_catalog_item("o/draft").unwrap().name,
        "official"
    );
    reconcile(&svc, &db, None, &[], &[]);
    assert_eq!(svc.get_catalog_items().len(), 1);
    assert_eq!(svc.get_catalog_item("o/local").unwrap().name, "mine");
}

#[test]
fn invalid_update_or_late_failure_rolls_back_sources_flags_and_graduation() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let official = sources::official_url();
    svc.save_custom_draft(&db, item("o/draft")).unwrap();
    db.add_favorite("o/old", false).unwrap();
    reconcile(
        &svc,
        &db,
        Some(official),
        &[A],
        &[
            snapshot(official, "v1", &["o/old"]),
            snapshot(A, "a1", &["o/a"]),
        ],
    );
    assert!(svc.reconcile_sources(&db, None, &[], &[]).is_err());
    let attempt = |second: CatalogSnapshot| {
        db.with_immediate_transaction(|| {
            svc.reconcile_sources(
                &db,
                Some(official),
                &[B.into()],
                &[snapshot(official, "v2", &["o/draft"]), second],
            )
        })
    };
    let mut forged = snapshot(B, "b", &["o/b"]);
    forged.items[0].owner = "other".into();
    assert!(attempt(forged).is_err());
    seed_repo_card(&db, "o/b");
    db.exec_write("CREATE TRIGGER reject_purge BEFORE DELETE ON repo_card_cache BEGIN SELECT RAISE(ABORT, 'blocked'); END", []).unwrap();
    assert!(attempt(snapshot(B, "b", &["o/b"])).is_err());
    assert_eq!(
        svc.cached_manifest_etag(&db, official).unwrap().as_deref(),
        Some("v1")
    );
    assert_eq!(
        svc.cached_manifest_etag(&db, A).unwrap().as_deref(),
        Some("a1")
    );
    assert!(db.catalog_snapshot(B).unwrap().is_none());
    assert!(!db.get_custom_app("o/draft").unwrap().unwrap().archived);
    assert!(fav_flag(&db, "o/old"));
    assert!(svc.is_cataloged("o/old"));
    assert!(db.get_catalog_app("o/old").unwrap().is_some());
}

#[test]
fn legacy_local_seed_cannot_keep_shadowing_the_official_catalog() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let official = sources::official_url();
    reconcile(&svc, &db, None, &[A], &[snapshot(A, "extra", &["o/extra"])]);
    db.set_setting("theme", "dark").unwrap();
    db.upsert_custom_app_payload(&item("o/custom")).unwrap();
    let old = crate::db::catalog::StoredCatalogSnapshot {
        items: vec![item("o/local")],
        etag: None,
        trusted: false,
    };
    db.with_immediate_transaction(|| {
        db.save_catalog_snapshot_in_tx(official, &old)?;
        db.upsert_catalog_item_in_tx(&old.items[0], official)
    })
    .unwrap();

    reconcile(&svc, &db, Some(official), &[A], &[]);
    assert!(!svc.is_cataloged("o/local"));
    assert!(!svc.get_trusted_catalog_items().is_empty());
    assert!(svc.is_cataloged("o/extra"));
    assert_eq!(
        svc.cached_manifest_etag(&db, A).unwrap().as_deref(),
        Some("extra")
    );
    assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("dark"));
    assert!(db.get_custom_app("o/custom").unwrap().is_some());
    reconcile(&svc, &db, None, &[A], &[]);
    assert_eq!(svc.get_catalog_count(), 1);
    assert!(svc.is_cataloged("o/extra"));
}

#[test]
fn same_url_trust_transition_discards_only_the_stale_catalog_overlay() {
    use crate::db::{catalog::StoredCatalogSnapshot, AppIconCycle};
    use crate::models::AppDetail;

    let official = sources::official_url();
    let official_items: Vec<CatalogItem> =
        serde_json::from_str(crate::db::catalog::embedded_catalog_json()).unwrap();
    let old_icon = "https://raw.githubusercontent.com/o/r/old.png";
    let fallback = "https://example.com/l2.png";
    let mut old = StoredCatalogSnapshot {
        items: official_items.clone(),
        etag: None,
        trusted: false,
    };
    for row in &mut old.items {
        row.license = "MIT".into();
    }
    for row in &mut old.items[..2] {
        row.name = "legacy local".into();
        row.icon = old_icon.into();
    }
    prepare_manifest(&mut old.items, false).unwrap();

    for direct in [false, true] {
        let db = Database::open_in_memory().unwrap();
        let svc = CatalogService::new_empty();
        db.with_immediate_transaction(|| {
            db.save_catalog_snapshot_in_tx(official, &old)?;
            for row in &old.items {
                db.upsert_catalog_item_in_tx(row, official)?;
            }
            for (index, row) in old.items[..2].iter().enumerate() {
                db.save_app_detail(
                    &row.id,
                    &AppDetail {
                        release_target: None,
                        release: None,
                        core: row.to_summary().core,
                        changelog: "release notes".into(),
                        readme_markdown: "repository README".into(),
                        readme_variants: None,
                        releases: vec![],
                        cached_at: Some(456),
                        is_stale: None,
                        is_private: false,
                    },
                )?;
                let mut cycle = AppIconCycle::new(&row.id, &row.owner, &row.repo);
                cycle.is_cataloged = true;
                cycle.pinned = index == 1;
                cycle.l1_url = old_icon.into();
                cycle.selected_url = old_icon.into();
                cycle.l2_url = fallback.into();
                cycle.cache_file = "old.png".into();
                db.upsert_icon_cycle(&cycle)?;
            }
            Ok(())
        })
        .unwrap();
        let revision = db.catalog_projection_revision().unwrap();
        let updates = if direct {
            vec![CatalogSnapshot {
                url: official.into(),
                items: official_items.clone(),
                etag: Some("official-v2".into()),
                via: CatalogVia::Direct,
            }]
        } else {
            vec![]
        };

        // ID 集合与归属 URL 都不变，只有清单权限从旧本地种子切换为官方。
        reconcile(&svc, &db, Some(official), &[], &updates);
        for (index, row) in official_items[..2].iter().enumerate() {
            let detail = db.get_app_detail(&row.id, None).unwrap().unwrap();
            assert_eq!(detail.cached_at, Some(0), "direct={direct}");
            assert_ne!(detail.core.name, "legacy local");
            assert!(detail.core.description.is_empty());
            assert_eq!(detail.readme_markdown, "repository README");
            assert_eq!(detail.changelog, "release notes");
            let cycle = db.get_icon_cycle(&row.id).unwrap().unwrap();
            assert!(cycle.is_cataloged && cycle.l1_url.is_empty());
            if index == 0 {
                assert!(!cycle.pinned);
                assert_eq!(cycle.level, 2);
                assert_eq!(cycle.selected_url, fallback);
                assert!(cycle.cache_file.is_empty());
            } else {
                assert!(cycle.pinned);
                assert_eq!(cycle.selected_url, old_icon);
                assert_eq!(cycle.cache_file, "old.png");
            }
            assert_eq!(
                svc.get_trusted_catalog_item(&row.id).unwrap().name,
                row.name
            );
        }
        assert_eq!(db.catalog_projection_revision().unwrap(), revision + 1);
        reconcile(&svc, &db, Some(official), &[], &[]);
        assert_eq!(db.catalog_projection_revision().unwrap(), revision + 1);
    }
}

#[test]
fn only_valid_source_snapshots_enable_conditional_fetch_or_official_seed() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let official = sources::official_url();
    db.seed_catalog_apps_if_empty(&[item("o/legacy")]).unwrap();
    db.save_etag(official, "unrelated", "[]", 123).unwrap();
    assert_eq!(svc.conditional_manifest_etag(&db, official).unwrap(), None);
    reconcile(&svc, &db, Some(official), &[], &[]);
    assert!(!svc.is_cataloged("o/legacy"));
    assert!(svc.get_catalog_count() > 0);
    assert_eq!(svc.conditional_manifest_etag(&db, official).unwrap(), None);
    reconcile(&svc, &db, None, &[A], &[snapshot(A, "a", &["o/a"])]);
    assert_eq!(svc.get_catalog_count(), 1);
    assert_eq!(
        svc.conditional_manifest_etag(&db, A).unwrap().as_deref(),
        Some("a")
    );
    db.exec_write("UPDATE catalog_source_snapshots SET items_json = '{'", [])
        .unwrap();
    assert_eq!(svc.conditional_manifest_etag(&db, A).unwrap(), None);
    assert_eq!(
        svc.cached_manifest_etag(&db, A).unwrap().as_deref(),
        Some("a")
    );
    reconcile(&svc, &db, None, &[A], &[]);
    assert_eq!(svc.get_catalog_count(), 0);
    assert!(db.catalog_snapshot_urls().unwrap().is_empty());
}

#[test]
fn manifest_requires_canonical_release_dates_for_lexical_sorting() {
    for official in [false, true] {
        for day in [
            "",
            "2026-12-9",
            "2026-02-29",
            "2026-04-31",
            " 2026-01-02",
            "2026-01-02T00:00:00Z",
        ] {
            let mut bad = item("o/bad");
            bad.released_at = Some(day.into());
            assert!(
                prepare_manifest(&mut [item("o/good"), bad], official).is_err(),
                "{day}"
            );
        }
        let mut leap = item("o/leap");
        leap.released_at = Some("2028-02-29".into());
        prepare_manifest(&mut [leap, item("o/undated")], official).unwrap();
    }
}

#[test]
fn extra_manifest_rejects_invalid_coordinates_and_non_osi_licenses_as_a_unit() {
    for invalid in ["a/.", "../r", "a/..", "./r", "o/r%2Fextra"] {
        assert!(prepare_manifest(&mut [item(invalid)], false).is_err());
    }
    let mut ambiguous = item("o/name.git");
    ambiguous.id = "o/name.git.git".into();
    assert!(prepare_manifest(&mut [ambiguous], false).is_err());
    for license in [
        "NOASSERTION",
        "proprietary",
        "",
        "UNKNOWN",
        "MITNC",
        "LicenseRef-No-Claude",
        "APACHE-2.0-NO-CLAUDE",
    ] {
        let mut bad = item("o/bad");
        bad.license = license.into();
        assert!(prepare_manifest(&mut [item("o/good"), bad], false).is_err());
    }
    let mut good = item("o/good");
    good.license = " apache_2.0 ".into();
    good.id = "gh:O/Good".into();
    good.icon = "https://raw.githubusercontent.com/o/good/HEAD/icon.png".into();
    prepare_manifest(std::slice::from_mut(&mut good), false).unwrap();
    assert_eq!(good.id, "o/good");
    assert!(!good.icon.is_empty());
}

#[test]
fn projection_read_failure_rolls_back_new_snapshot_without_publishing() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    reconcile(&svc, &db, None, &[A], &[snapshot(A, "v1", &["o/old"])]);
    db.upsert_custom_app_payload(&item("o/broken")).unwrap();
    db.mark_custom_app_collected("o/broken").unwrap();
    db.exec_write("UPDATE custom_apps SET payload_json = '{'", [])
        .unwrap();
    let result = db.with_immediate_transaction(|| {
        svc.reconcile_sources(&db, None, &[A.into()], &[snapshot(A, "v2", &["o/new"])])?;
        assert!(svc.is_cataloged("o/old"));
        svc.read_projection(&db)
    });
    assert!(result.is_err());
    assert!(svc.is_cataloged("o/old"));
    assert!(!svc.is_cataloged("o/new"));
    assert!(db.get_catalog_app("o/old").unwrap().is_some());
    assert_eq!(
        svc.cached_manifest_etag(&db, A).unwrap().as_deref(),
        Some("v1")
    );
}

#[test]
fn mirrored_official_snapshot_cannot_replace_graduate_or_supply_trusted_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let official = sources::official_url();
    let db = Database::open(&path).unwrap();
    let svc = CatalogService::new_empty();
    let direct = snapshot(official, "v1", &["o/shadow", "o/direct-only"]);
    let user = snapshot(A, "user", &["o/shadow", "o/extra-shadow"]);
    reconcile(&svc, &db, Some(official), &[A], &[direct.clone(), user]);
    svc.save_custom_draft(&db, item("o/draft")).unwrap();
    let mut local = item("o/local");
    local.name = "local entry".into();
    svc.save_custom_draft(&db, local).unwrap();
    svc.collect_local_app(&db, "o/local").unwrap();

    let mut mirror = snapshot(
        official,
        "not-an-official-etag",
        &[
            "o/shadow",
            "o/extra-shadow",
            "o/fallback",
            "o/draft",
            "o/local",
            "o/unknown-license",
        ],
    );
    mirror.via = CatalogVia::Mirror;
    mirror.items[2]
        .identifiers
        .insert("windows".into(), vec!["fake.exe".into()]);
    mirror.items[2].install_dirs.push("unsafe".into());
    mirror.items[2].search_subdirs.push("unsafe".into());
    mirror.items[2].publishers.push("fake".into());
    mirror.items[5].license = "NOASSERTION".into();
    db.exec_write(
        "UPDATE catalog_apps SET stars=444, detail_synced_at=123 WHERE id='o/shadow'",
        [],
    )
    .unwrap();
    assert!(reconcile(&svc, &db, Some(official), &[A], &[mirror.clone()]).is_empty());
    assert_eq!(svc.get_catalog_item("o/shadow").unwrap().name, "v1");
    assert_eq!(svc.get_catalog_item("o/shadow").unwrap().stars, 444);
    assert_eq!(svc.get_catalog_item("o/extra-shadow").unwrap().name, "user");
    assert!(svc.get_trusted_catalog_item("o/direct-only").is_some());
    assert!(svc.get_trusted_catalog_item("o/fallback").is_none());
    assert!(svc.get_catalog_item("o/unknown-license").is_none());
    assert_eq!(svc.get_catalog_item("o/local").unwrap().name, "local entry");
    let fallback = svc.get_catalog_item("o/fallback").unwrap();
    assert!(!fallback.is_verified);
    assert!(
        fallback.identifiers.is_empty()
            && fallback.install_dirs.is_empty()
            && fallback.search_subdirs.is_empty()
            && fallback.publishers.is_empty()
    );
    for id in ["o/draft", "o/local"] {
        assert!(!db.get_custom_app(id).unwrap().unwrap().archived);
    }
    let official_cache = db.catalog_snapshot(official).unwrap().unwrap();
    assert_eq!(official_cache.etag.as_deref(), Some("v1"));
    assert!(official_cache.trusted);
    let key = db
        .catalog_snapshot_urls()
        .unwrap()
        .into_iter()
        .find(|url| url != official && url != A)
        .unwrap();
    let fallback_cache = db.catalog_snapshot(&key).unwrap().unwrap();
    assert!(fallback_cache.etag.is_none());
    assert!(!fallback_cache.trusted);
    assert!(svc.cached_manifest_etag(&db, official).unwrap().is_none());
    drop(db);

    let db = Database::open(&path).unwrap();
    let svc = CatalogService::new_empty();
    reconcile(&svc, &db, Some(official), &[A], &[]);
    assert!(svc.get_catalog_item("o/fallback").is_some());
    assert!(svc.get_trusted_catalog_item("o/fallback").is_none());
    assert_eq!(svc.get_catalog_item("o/shadow").unwrap().stars, 444);
    assert_eq!(svc.cached_manifest_etag(&db, official).unwrap(), None);

    reconcile(&svc, &db, Some(official), &[A], &[direct]);
    assert!(svc.get_catalog_item("o/fallback").is_none());
    assert!(db.catalog_snapshot(&key).unwrap().is_none());
    assert_eq!(
        svc.cached_manifest_etag(&db, official).unwrap().as_deref(),
        Some("v1")
    );

    reconcile(&svc, &db, Some(official), &[A], &[mirror]);
    assert!(svc.get_catalog_item("o/fallback").is_some());
    reconcile(&svc, &db, None, &[A, &key], &[]);
    assert!(svc.get_catalog_item("o/fallback").is_none());
    assert!(svc.get_catalog_item("o/direct-only").is_none());
    assert_eq!(svc.get_catalog_item("o/shadow").unwrap().name, "user");
    assert!(db.catalog_snapshot(&key).unwrap().is_none());
    assert!(db.catalog_snapshot(official).unwrap().is_none());
    assert_eq!(svc.get_catalog_item("o/local").unwrap().name, "local entry");
}

#[test]
fn local_transport_under_official_url_does_not_grant_official_privileges() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let official = sources::official_url();
    svc.save_custom_draft(&db, item("o/local")).unwrap();
    let mut local = snapshot(official, "local", &["o/local"]);
    local.via = CatalogVia::Local;
    assert!(reconcile(&svc, &db, Some(official), &[], &[local]).is_empty());
    assert!(!db.get_custom_app("o/local").unwrap().unwrap().archived);
    assert!(db.catalog_snapshot(official).unwrap().unwrap().trusted);
    assert_eq!(svc.get_catalog_item("o/local").unwrap().name, "local");
    assert!(!svc.get_catalog_item("o/local").unwrap().is_verified);
    assert!(svc.get_trusted_catalog_item("o/local").is_none());
}

#[test]
fn mirror_without_any_eligible_items_is_not_a_usable_snapshot() {
    let mut ineligible = item("o/ineligible");
    ineligible.license = "NOASSERTION".into();
    assert!(prepare_mirrored_manifest(&mut vec![ineligible]).is_err());
    assert!(prepare_mirrored_manifest(&mut Vec::new()).is_err());
}

#[test]
fn changed_and_removed_source_discard_derived_metadata_but_keep_repo_data_and_icon_pins() {
    use crate::models::AppDetail;

    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let official = sources::official_url();
    let mut direct = snapshot(official, "old owner", &["o/replace", "o/remove"]);
    for item in &mut direct.items {
        item.icon = "https://raw.githubusercontent.com/o/r/old.png".into();
    }
    let mut replacement = snapshot(A, "new owner", &["o/replace"]);
    replacement.items[0].description.clear();
    replacement.items[0].description_en = None;
    replacement.items[0].platforms.clear();
    let stale_summary = direct.items[1].to_summary();
    reconcile(
        &svc,
        &db,
        Some(official),
        &[A],
        &[direct.clone(), replacement],
    );

    for (index, item) in direct.items.iter().enumerate() {
        db.save_app_detail(
            &item.id,
            &AppDetail {
                release_target: None,
                release: None,
                core: item.to_summary().core,
                changelog: "release notes".into(),
                readme_markdown: "repository README".into(),
                readme_variants: None,
                releases: if index == 0 {
                    vec![serde_json::from_value(serde_json::json!({
                        "name": "app.zip", "download_url": "https://example.com/app.zip",
                        "size_bytes": 5000000, "sha256": null, "os": "windows",
                        "arch": "universal", "kind": "portable_zip"
                    }))
                    .unwrap()]
                } else {
                    Vec::new()
                },
                cached_at: Some(456),
                is_stale: None,
                is_private: false,
            },
        )
        .unwrap();
        let mut cycle = crate::db::AppIconCycle::new(&item.id, &item.owner, &item.repo);
        cycle.is_cataloged = true;
        cycle.pinned = index == 1;
        cycle.l1_url = item.icon.clone();
        cycle.selected_url = cycle.l1_url.clone();
        cycle.l2_url = "https://example.com/l2.png".into();
        cycle.cache_file = "old.png".into();
        db.upsert_icon_cycle(&cycle).unwrap();
        db.add_favorite(&item.id, true).unwrap();
    }
    reconcile(&svc, &db, Some(official), &[A], &[]);
    assert_eq!(
        db.get_app_detail("o/replace", None)
            .unwrap()
            .unwrap()
            .core
            .name,
        "old owner"
    );

    reconcile(&svc, &db, None, &[A], &[]);
    for id in ["o/replace", "o/remove"] {
        let detail = db.get_app_detail(id, None).unwrap().unwrap();
        assert_eq!(detail.cached_at, Some(0));
        assert_eq!(detail.readme_markdown, "repository README");
        assert_eq!(detail.changelog, "release notes");
        assert_eq!(detail.core.category, "external");
        assert!(detail.core.description.is_empty());
        assert!(detail.core.description_en.is_none());
        assert!(detail.core.platforms.is_empty());
        assert_ne!(detail.core.name, "old owner");
        if id == "o/replace" {
            assert_eq!(detail.core.latest_version, "v1.0.0");
            assert_eq!(detail.releases.len(), 1);
        } else {
            assert_eq!(detail.core.latest_version, "latest");
            assert!(detail.releases.is_empty());
        }
    }
    let replacement_cycle = db.get_icon_cycle("o/replace").unwrap().unwrap();
    assert!(replacement_cycle.l1_url.is_empty());
    assert_eq!(replacement_cycle.level, 2);
    assert_eq!(replacement_cycle.selected_url, replacement_cycle.l2_url);
    assert!(replacement_cycle.cache_file.is_empty());
    let removed_cycle = db.get_icon_cycle("o/remove").unwrap().unwrap();
    assert!(removed_cycle.pinned && !removed_cycle.is_cataloged);
    assert!(removed_cycle.l1_url.is_empty());
    assert_eq!(removed_cycle.selected_url, direct.items[1].icon);
    assert_eq!(removed_cycle.cache_file, "old.png");

    let projected =
        crate::repositories::DetailRepository::project_detail(&db, &svc, "o/replace", None, true)
            .unwrap();
    assert_eq!(projected.core.name, "new owner");
    assert!(!projected.core.is_verified);
    let mut summary = stale_summary;
    svc.stamp_summary(&mut summary);
    assert!(!summary.core.is_verified);
    assert_eq!(summary.core.is_cataloged, Some(false));
    assert!(fav_flag(&db, "o/replace"));
    assert!(!fav_flag(&db, "o/remove"));
    assert_eq!(db.get_favorites().unwrap().len(), 2);
}

#[test]
fn cached_manifest_validator_does_not_parse_items_json() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    db.exec_write(
        "INSERT INTO catalog_source_snapshots(url,items_json,etag,trusted)
         VALUES(?1,'not a JSON document','W/tag',0)",
        [A],
    )
    .unwrap();
    assert!(db.catalog_snapshot(A).unwrap().is_none());
    assert!(svc.conditional_manifest_etag(&db, A).unwrap().is_none());
    assert_eq!(
        svc.cached_manifest_etag(&db, A).unwrap().as_deref(),
        Some("W/tag")
    );
    db.exec_write(
        "UPDATE catalog_source_snapshots SET trusted=1 WHERE url=?1",
        [A],
    )
    .unwrap();
    assert_eq!(svc.cached_manifest_etag(&db, A).unwrap(), None);
}

#[test]
fn six_local_mutations_advance_db_and_index_revision_once_each() {
    use crate::db::custom_apps::DraftWrite;
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let seed = item("o/revision");
    let rev = db.catalog_projection_revision().unwrap();
    let check = |step| {
        assert!(db.conn().is_autocommit());
        assert_eq!(db.catalog_projection_revision().unwrap(), rev + step);
        assert_eq!(svc.projection_version().revision, rev + step);
    };
    svc.write_custom_draft(&db, seed.clone(), DraftWrite::Create)
        .unwrap();
    check(1);
    assert!(matches!(
        svc.write_custom_draft(&db, seed, DraftWrite::MoveIn),
        Err(crate::AppError::DraftIdConflict(_))
    ));
    check(1);
    svc.collect_local_app(&db, "o/revision").unwrap();
    check(2);
    assert!(svc.is_cataloged("o/revision"));
    svc.mark_submitted(&db, "o/revision", "https://github.com/x/y/issues/1")
        .unwrap();
    check(3);
    svc.withdraw_submitted(&db, "o/revision").unwrap();
    check(4);
    svc.revert_collected_to_draft(&db, "o/revision").unwrap();
    check(5);
    assert!(!svc.is_cataloged("o/revision"));
    let token = db
        .get_custom_app("o/revision")
        .unwrap()
        .unwrap()
        .version_token;
    assert!(svc.delete_custom_app(&db, "o/revision", &token).unwrap());
    check(6);
    assert!(!svc.delete_custom_app(&db, "o/revision", &token).unwrap());
    check(6);
}

#[test]
fn local_library_rolls_back_status_icon_flags_and_index_when_purge_fails() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let mut draft = item("o/rollback");
    draft.icon = "https://example.com/rollback.png".into();
    svc.save_custom_draft(&db, draft).unwrap();
    db.add_favorite("o/rollback", false).unwrap();
    seed_repo_card(&db, "o/rollback");
    let before = svc.projection_version();
    db.conn()
        .execute_batch(
            "CREATE TRIGGER fail_card_purge BEFORE DELETE ON repo_card_cache
         BEGIN SELECT RAISE(ABORT, 'injected prune failure'); END;",
        )
        .unwrap();
    assert!(svc.collect_local_app(&db, "o/rollback").is_err());
    assert!(svc.projection_version() == before);
    assert_eq!(db.catalog_projection_revision().unwrap(), before.revision);
    assert_eq!(
        db.get_custom_app("o/rollback").unwrap().unwrap().status,
        "draft"
    );
    assert!(db.get_icon_cycle("o/rollback").unwrap().is_none());
    assert!(!fav_flag(&db, "o/rollback"));
    assert!(has_repo_card(&db, "o/rollback"));
    assert!(!svc.is_cataloged("o/rollback"));

    db.conn()
        .execute_batch("DROP TRIGGER fail_card_purge;")
        .unwrap();
    svc.collect_local_app(&db, "o/rollback").unwrap();
    assert!(svc.is_cataloged("o/rollback") && fav_flag(&db, "o/rollback"));
    assert!(!has_repo_card(&db, "o/rollback"));
    assert_eq!(
        db.catalog_projection_revision().unwrap(),
        before.revision + 1
    );
}

#[test]
fn full_reload_reports_corruption_preserves_projection_and_can_retry() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    svc.save_custom_draft(&db, item("o/reload")).unwrap();
    svc.collect_local_app(&db, "o/reload").unwrap();
    let before = svc.projection_version();
    let payload: String = db
        .conn()
        .query_row(
            "SELECT payload_json FROM custom_apps WHERE id='o/reload'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    db.exec_write(
        "UPDATE custom_apps SET payload_json='{' WHERE id='o/reload'",
        [],
    )
    .unwrap();
    assert!(svc.sync_collected_from_db(&db).is_err());
    assert!(svc.projection_version() == before);
    assert!(svc.is_cataloged("o/reload"));
    db.exec_write(
        "UPDATE custom_apps SET payload_json=?1 WHERE id='o/reload'",
        [payload],
    )
    .unwrap();
    svc.sync_collected_from_db(&db).unwrap();
    assert_eq!(svc.projection_version().revision, before.revision);
    assert!(svc.is_cataloged("o/reload"));
}

#[test]
fn concurrent_local_writers_and_delayed_publication_keep_the_latest_revision() {
    use std::sync::Barrier;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("shared.db");
    let db = Database::open(&path).unwrap();
    let one = Database::open(&path).unwrap();
    let two = Database::open(&path).unwrap();
    let svc = CatalogService::new_empty();
    svc.save_custom_draft(&db, item("o/left")).unwrap();
    svc.save_custom_draft(&db, item("o/right")).unwrap();
    let revision = db.catalog_projection_revision().unwrap();
    let delayed = svc.read_projection(&db).unwrap();
    let ready = Barrier::new(2);
    std::thread::scope(|scope| {
        let svc = &svc;
        let ready = &ready;
        let a = scope.spawn(move || {
            ready.wait();
            svc.collect_local_app(&one, "o/left").unwrap();
        });
        let b = scope.spawn(move || {
            ready.wait();
            svc.collect_local_app(&two, "o/right").unwrap();
        });
        a.join().unwrap();
        b.join().unwrap();
    });
    svc.publish_projection(delayed);
    assert_eq!(db.catalog_projection_revision().unwrap(), revision + 2);
    assert_eq!(svc.projection_version().revision, revision + 2);
    assert!(svc.is_cataloged("o/left"));
    assert!(svc.is_cataloged("o/right"));
}

#[test]
fn release_source_revision_tracks_same_tag_switches_and_restart() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let id = "yetone/cumora";
    db.add_favorite(id, false).unwrap();
    for target in [
        None,
        Some("yetone/cumora-releases"),
        Some("other/build"),
        None,
    ] {
        let mut update = snapshot(sources::official_url(), "v1", &[id]);
        update.items[0].release_repo = target.map(str::to_string);
        let prior = db.catalog_projection_revision().unwrap();
        reconcile(&svc, &db, Some(sources::official_url()), &[], &[update]);
        assert!(db.catalog_projection_revision().unwrap() > prior);
        assert!(db.release_evidence(id).unwrap().is_none());
        let restarted = CatalogService::new_empty();
        restarted.sync_from_db(&db).unwrap();
        let release = restarted.get_release_coordinates(id).unwrap();
        assert_eq!(
            format!("{}/{}", release.owner, release.repo),
            target.unwrap_or(id)
        );
        assert_eq!(restarted.get_repo_coordinates(id).unwrap().repo, "cumora");
        assert!(fav_flag(&db, id));
        db.confirm_release(
            id,
            &crate::db::release_evidence::ReleaseEvidence {
                tag: Some("v1".into()),
                ..Default::default()
            },
            123,
        )
        .unwrap();
        reconcile(&svc, &db, Some(sources::official_url()), &[], &[]);
        assert!(db.release_evidence(id).unwrap().is_some());
    }
}

#[test]
fn split_release_requires_trusted_manifest_even_after_official_withdrawal() {
    let db = Database::open_in_memory().unwrap();
    let svc = CatalogService::new_empty();
    let id = "o/tool";
    let official = sources::official_url();
    let mut direct = snapshot(official, "v1", &[id]);
    direct.items[0].release_repo = Some("o/builds".into());
    reconcile(&svc, &db, Some(official), &[], &[direct]);
    assert_eq!(db.release_source(id).unwrap(), "o/builds");
    let mut extra = snapshot(A, "third", &[id]);
    extra.items[0].release_repo = Some("other/builds".into());
    assert!(db
        .with_immediate_transaction(|| svc.reconcile_sources(
            &db,
            None,
            &[A.into()],
            &[extra.clone()]
        ))
        .is_err());
    let mut mirror = vec![extra.items[0].clone(), item("o/safe")];
    sources::prepare_mirrored_manifest(&mut mirror).unwrap();
    assert_eq!(mirror.len(), 1);
    assert_eq!(mirror[0].id, "o/safe");
    extra.items[0].release_repo = Some("O/Tool".into());
    reconcile(&svc, &db, None, &[A], &[extra]);
    assert_eq!(db.release_source(id).unwrap(), id);
    assert_eq!(svc.get_release_coordinates(id).unwrap().repo, "tool");
}

#[test]
fn split_graduation_keeps_installation_watch_and_rule_but_invalidates_old_targets() {
    let db = Database::open_in_memory().unwrap();
    let catalog = CatalogService::new_empty();
    let id = "acme/tool";
    let mut local = item(id);
    local.release_repo = Some("acme/old".into());
    catalog.save_custom_draft(&db, local).unwrap();
    catalog.collect_local_app(&db, id).unwrap();
    db.watch_app(id, true).unwrap();
    db.add_favorite(id, true).unwrap();
    db.set_skip_version(id, Some("v3")).unwrap();
    let installed = crate::models::InstalledApp {
        app_id: id.into(),
        app_name: "Tool".into(),
        version: "1.0".into(),
        version_source: Default::default(),
        installed_at: 1,
        install_method: "portable_zip".into(),
        install_scope: None,
        install_path: "fixture".into(),
        asset_name: "tool.zip".into(),
        asset_sha256: String::new(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    };
    db.save_installed_app(&installed).unwrap();
    db.confirm_release(
        id,
        &crate::db::release_evidence::ReleaseEvidence {
            tag: Some("v2".into()),
            release_id: Some("old".into()),
            ..Default::default()
        },
        1,
    )
    .unwrap();
    db.save_update_check(&crate::db::UpdateCheckRow {
item: yezi_model::models::UpdateItem {
        app_id: id.into(),
        app_name: "Tool".into(),
        current_version: "1.0".into(),
        latest_version: "v2".into(),
        changelog: String::new(),
        icon: None,
        icon_bg: None,
        release_target: Some(
            serde_json::from_value(serde_json::json!({
                "app_id":id,"repo":"acme/old","id":"old","tag":"v2","candidates":{"tool.zip":"A1"}
            }))
            .unwrap(),
        ),
}.into(),
        has_update: true,
        build_changed: None,
        published_at: None,
        checked_at: 1,
    })
    .unwrap();
    assert_eq!(db.get_cached_updates().unwrap().len(), 1);
    let official = sources::official_url();
    let mut next = snapshot(official, "official", &[id]);
    next.items[0].default_version = "v2".into();
    next.items[0].release_repo = Some("other/builds".into());
    assert_eq!(reconcile(&catalog, &db, Some(official), &[], &[next]), [id]);
    assert_eq!(db.release_source(id).unwrap(), "other/builds");
    assert!(db.get_cached_updates().unwrap().is_empty());
    assert!(db.release_evidence(id).unwrap().is_none());
    assert_eq!(db.get_installed_app(id).unwrap().unwrap(), installed);
    assert!(fav_flag(&db, id));
    assert_eq!(db.get_watched_apps().unwrap()[0].app_id, id);
    assert_eq!(
        db.get_rule(id).unwrap().unwrap().skipped_version.as_deref(),
        Some("v3")
    );
}

#[test]
fn public_catalog_originals_ignore_extras_local_writes_and_inactive_sources() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(dir.path().join("public.db")).unwrap();
    let svc = CatalogService::new_empty();
    let official = sources::official_url();
    reconcile(
        &svc,
        &db,
        Some(official),
        &[A],
        &[
            snapshot(official, "Original", &["O/X", "o/x"]),
            snapshot(A, "Third Party", &["o/other"]),
        ],
    );
    let mut overlay = item("o/x");
    overlay.name = "PRIVATE-LOCAL".into();
    overlay.license = "MPL-2.0".into();
    db.with_immediate_transaction(|| db.upsert_catalog_item_in_tx(&overlay, official))
        .unwrap();
    let rows = svc.public_catalog_originals(&db).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "o/x");
    assert_eq!(rows[0].name, "Original");
    assert_eq!(rows[0].license, "MIT");
    db.with_immediate_transaction(|| db.upsert_catalog_item_in_tx(&overlay, A))
        .unwrap();
    assert!(svc.public_catalog_originals(&db).unwrap().is_empty());
    reconcile(&svc, &db, None, &[A], &[]);
    assert!(svc.public_catalog_originals(&db).unwrap().is_empty());
}
