use super::*;
use std::collections::HashMap;

fn item(id: &str, owner: &str, repo: &str) -> CatalogItem {
    CatalogItem {
        release_repo: None,
        id: id.to_string(),
        name: "Test App".to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: String::new(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v1.0.0".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 0,
        forks: 0,
        is_verified: false,
        homepage: None,
        identifiers: HashMap::new(),
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: Vec::new(),
    }
}

fn detail_for(id: &str, stars: u64) -> crate::models::AppDetail {
    let mut core = item(id, "o", "r").to_summary().core;
    core.stars = stars;
    crate::models::AppDetail {
        release_target: None,
        release: None,
        core,
        changelog: String::new(),
        readme_markdown: String::new(),
        readme_variants: None,
        releases: Vec::new(),
        cached_at: None,
        is_stale: None,
        is_private: false,
    }
}

fn test_service(items: Vec<CatalogItem>) -> CatalogService {
    CatalogService::with_items(items)
}

#[test]
fn test_canonical_app_id() {
    assert_eq!(
        crate::forge::canonical_app_id("rustdesk/rustdesk").as_deref(),
        Some("rustdesk/rustdesk")
    );
    assert_eq!(
        crate::forge::canonical_app_id("RustDesk/RustDesk").as_deref(),
        Some("rustdesk/rustdesk")
    );
    assert_eq!(
        crate::forge::canonical_app_id("https://github.com/rustdesk/rustdesk").as_deref(),
        Some("rustdesk/rustdesk")
    );
    assert_eq!(
        crate::forge::canonical_app_id("gh:rustdesk/rustdesk").as_deref(),
        Some("rustdesk/rustdesk")
    );
    assert_eq!(
        crate::forge::canonical_app_id("codeberg:FreeTubeApp/FreeTube").as_deref(),
        Some("codeberg:freetubeapp/freetube")
    );
    assert!(crate::forge::canonical_app_id("Unknown-App").is_none());
    assert!(crate::forge::canonical_app_id("").is_none());
    assert!(crate::forge::canonical_app_id("   ").is_none());
}

#[test]
fn test_get_catalog_item_matches_id_only() {
    let svc = test_service(vec![item("rustdesk/rustdesk", "rustdesk", "rustdesk")]);

    assert!(svc.get_catalog_item("rustdesk/rustdesk").is_some());
    assert!(svc.get_catalog_item("RUSTDESK/RUSTDESK").is_some());
    assert!(svc.get_catalog_item("rustdesk").is_none());
    assert!(svc.get_catalog_item("nope").is_none());
}

#[test]
fn test_get_repo_coordinates() {
    let svc = test_service(vec![item("rustdesk/rustdesk", "rustdesk", "rustdesk")]);

    let coords = svc.get_repo_coordinates("rustdesk/rustdesk").unwrap();
    assert_eq!(coords.owner, "rustdesk");
    assert_eq!(coords.repo, "rustdesk");
    // external_synth：目录之外的 owner/repo 坐标（在线搜索结果）合成外部坐标
    let external = svc.get_repo_coordinates("unknown/external").unwrap();
    assert_eq!(external.owner, "unknown");
    assert_eq!(external.repo, "external");
    assert!(svc.get_repo_coordinates("does-not-exist").is_err());
}

/// 默认源与自定义源来源检查（同步日志审计门禁）。
#[test]
fn test_is_default_catalog_source() {
    let default_url = crate::config::get_project_config()
        .catalog
        .default_source_url
        .clone();
    assert!(!default_url.trim().is_empty());
    assert!(!is_default_catalog_source(""));
    assert!(!is_default_catalog_source("   "));
    assert!(is_default_catalog_source(&default_url));
    assert!(!is_default_catalog_source(
        "https://evil.example.com/catalog.json"
    ));
    assert!(!is_default_catalog_source(
        "file:///tmp/custom-catalog.json"
    ));
}

/// 合并函数遵循远端优先去重（同 id 取远端行，custom 仅补位）。
#[test]
fn test_merge_catalog_overlay_remote_first() {
    let remote = vec![item("o/dup", "o", "dup"), item("o/remote", "o", "remote")];
    let mut dup_custom = item("o/dup", "o", "dup");
    dup_custom.name = "Custom Shadow".to_string();
    let custom = vec![dup_custom, item("o/local", "o", "local")];

    let merged = merge_remote_first(remote, custom);
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0].name, "Test App");
    assert_eq!(merged[2].id, "o/local");
}

/// 本地库 overlay 口径（canonical 谓词 `db::custom_apps::is_local_library_entry`）：
/// collected 系 + `submitted` 且未归档参与合并。
#[test]
fn test_collected_overlay_status_gate() {
    use crate::db::custom_apps::{is_local_library_entry, CustomAppEntry};

    fn entry(status: &str, archived: bool) -> CustomAppEntry {
        CustomAppEntry {
            can_delete_archive: false,
            version_token: "version".into(),
            id: "o/r".to_string(),
            item: item("o/r", "o", "r"),
            status: status.to_string(),
            pr_url: None,
            created_at: 0,
            updated_at: 0,
            archived,
        }
    }

    assert!(is_local_library_entry(&entry("collected", false)));
    assert!(is_local_library_entry(&entry("submitted", false)));
    assert!(!is_local_library_entry(&entry("draft", false)));
    assert!(!is_local_library_entry(&entry("submitted", true)));
    assert!(!is_local_library_entry(&entry("collected", true)));
    assert_eq!(
        crate::db::custom_apps::CUSTOM_APP_STATUS_COLLECTED,
        "collected"
    );
}

/// overlay 叠加搜索与远端同行为：本地收录可搜，远端优先去重。
#[test]
fn test_search_with_overlay_finds_local() {
    let svc = test_service(vec![item("o/remote", "o", "remote")]);
    let mut local = item("o/local", "o", "local");
    local.name = "Local Tool".to_string();
    svc.set_collected_items(vec![local]);
    let hits = svc.search_local_catalog("local");
    assert!(hits.iter().any(|s| s.core.id == "o/local"));
    // 空查询含本地（stars 降序全量）。
    let all = svc.search_local_catalog("");
    assert_eq!(all.len(), 2);
}

/// 本地收录 overlay 并入统一目录：检索/收录判定/坐标/搜索均命中。
#[test]
fn test_collected_overlay_joins_catalog_interface() {
    let svc = test_service(vec![item("o/remote", "o", "remote")]);
    let mut local = item("o/local", "o", "local");
    local.name = "Local Tool".to_string();
    svc.set_collected_items(vec![local]);

    assert!(svc.is_cataloged("o/local"));
    assert!(svc.get_collected_item("O/LOCAL").is_some());
    assert_eq!(
        svc.get_catalog_item("o/local").map(|i| i.name),
        Some("Local Tool".to_string())
    );
    // 远端优先：同 id 命中的是远端行。
    assert_eq!(
        svc.get_catalog_item("o/remote").map(|i| i.name),
        Some("Test App".to_string())
    );
    // 坐标回退命中本地收录（未知标识仍拒绝）。
    let coords = svc.get_repo_coordinates("o/local").expect("local coords");
    assert_eq!(coords.name, "Local Tool");
    // 搜索覆盖合并目录。
    let hits = svc.search_local_catalog("local tool");
    assert!(hits.iter().any(|s| s.core.id == "o/local"));
    // 远端本体口径不含本地收录。
    assert_eq!(svc.get_remote_catalog_items().len(), 1);
    assert_eq!(svc.get_catalog_items().len(), 2);
}

/// overlay 来源：`sync_collected_from_db` 后合并目录含本地收录，
/// 远端本体口径仍不含（scanner/detail/installer 走合并目录）。
#[test]
fn test_sync_collected_from_db_feeds_merged_catalog_only() {
    let db = crate::db::Database::open_in_memory().unwrap();
    let mut local = item("o/local", "o", "local");
    local.name = "Local Tool".to_string();
    local.description = "a local tool".to_string();
    local.homepage = Some("https://example.com/local".to_string());
    db.upsert_custom_app_payload(&local).unwrap();
    db.mark_custom_app_collected("o/local").unwrap();

    let remote = item("o/remote", "o", "remote");
    db.seed_catalog_apps_if_empty(std::slice::from_ref(&remote))
        .unwrap();
    let svc = test_service(vec![remote]);
    // 同步前 overlay 为空：合并目录只有远端行。
    assert!(svc.get_catalog_item("o/local").is_none());
    svc.sync_collected_from_db(&db).unwrap();

    assert_eq!(
        svc.get_catalog_item("o/local").map(|i| i.name),
        Some("Local Tool".to_string())
    );
    assert_eq!(svc.get_catalog_items().len(), 2);
    assert!(svc.get_catalog_items().iter().any(|i| i.id == "o/local"));
    // 远端本体口径不含本地收录。
    assert_eq!(svc.get_remote_catalog_items().len(), 1);
    assert!(!svc
        .get_remote_catalog_items()
        .iter()
        .any(|i| i.id == "o/local"));
}

/// submitted 仍在本地库：sync 后并入合并目录，收藏/关注 `is_cataloged` 保持 true。
#[test]
fn test_sync_collected_from_db_includes_submitted() {
    let db = crate::db::Database::open_in_memory().unwrap();
    let mut local = item("o/pending", "o", "pending");
    local.name = "Pending Issue Tool".to_string();
    local.description = "awaiting upstream merge".to_string();
    local.homepage = Some("https://example.com/pending".to_string());
    db.upsert_custom_app_payload(&local).unwrap();
    db.mark_custom_app_collected("o/pending").unwrap();
    db.mark_custom_app_submitted("o/pending", "https://github.com/x/y/pull/1")
        .unwrap();
    // 收藏写入时序：目录就绪后写时判定。
    db.add_favorite("o/pending", false).unwrap();

    let svc = test_service(Vec::new());
    svc.sync_collected_from_db(&db).unwrap();
    assert!(svc.is_cataloged("o/pending"));
    assert_eq!(
        svc.get_catalog_item("o/pending").map(|i| i.name),
        Some("Pending Issue Tool".to_string())
    );
    // 回填口径与 `backfill_cataloged_flags` 同源：收藏标记转 true。
    db.set_favorite_cataloged("o/pending", svc.is_cataloged("o/pending"))
        .unwrap();
    let favorites = db.get_favorite_entries().unwrap();
    assert_eq!(favorites.len(), 1);
    assert!(favorites[0].is_cataloged);

    // 归档行退出 overlay：同步后退出本地搜索与安装视图。
    db.retire_custom_apps_on_sync(&["o/pending".to_string()])
        .unwrap();
    svc.sync_collected_from_db(&db).unwrap();
    assert!(!svc.is_cataloged("o/pending"));
}

/// 收录态盖章：蓝标优先、本地补位、未收录 false。
#[test]
fn test_stamp_summary_source_rules() {
    let mut remote = item("o/verified", "o", "verified");
    remote.is_verified = true;
    let svc = test_service(vec![
        remote,
        item("o/remote", "o", "remote"),
        item("o/both", "o", "both"),
    ]);
    // 本地收录同 id 不夺蓝标（已验证远端仍 source=remote）。
    svc.set_collected_items(vec![
        item("o/verified", "o", "verified"),
        item("o/both", "o", "both"),
        item("o/local", "o", "local"),
    ]);

    let mut verified = svc.item_to_stamped_summary(&item("o/verified", "o", "verified"));
    assert_eq!(verified.core.source.as_deref(), Some(CATALOG_SOURCE_REMOTE));
    assert_eq!(verified.core.is_cataloged, Some(true));
    assert_eq!(verified.core.status, None);

    // 远端未验证 + 本地收录同仓 → 本地补位（橘黄）。
    verified = svc.item_to_stamped_summary(&item("o/both", "o", "both"));
    assert_eq!(verified.core.source.as_deref(), Some(CATALOG_SOURCE_LOCAL));
    assert_eq!(verified.core.status.as_deref(), Some("collected"));
    assert_eq!(verified.core.is_cataloged, Some(true));

    // 纯远端未验证。
    let remote_only = svc.item_to_stamped_summary(&item("o/remote", "o", "remote"));
    assert_eq!(
        remote_only.core.source.as_deref(),
        Some(CATALOG_SOURCE_REMOTE)
    );
    assert_eq!(remote_only.core.status, None);

    // 纯本地收录。
    let local_only = svc.item_to_stamped_summary(&item("o/local", "o", "local"));
    assert_eq!(
        local_only.core.source.as_deref(),
        Some(CATALOG_SOURCE_LOCAL)
    );
    assert_eq!(local_only.core.status.as_deref(), Some("collected"));

    // 未收录（在线/趋势野生仓）。
    let empty = test_service(Vec::new());
    let unknown = empty.item_to_stamped_summary(&item("o/unknown", "o", "unknown"));
    assert_eq!(unknown.core.is_cataloged, Some(false));
    assert_eq!(unknown.core.source, None);
    assert_eq!(unknown.core.status, None);
}

/// 合并目录摘要：远端在前、本地补位，逐行盖章。
#[test]
fn test_merged_summaries_stamps_every_row() {
    let svc = test_service(vec![item("o/remote", "o", "remote")]);
    svc.set_collected_items(vec![item("o/local", "o", "local")]);
    let rows = svc.merged_summaries();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].core.id, "o/remote");
    assert_eq!(rows[1].core.id, "o/local");
    for row in &rows {
        assert_eq!(row.core.is_cataloged, Some(true));
        assert!(row.core.source.is_some());
    }
}

/// 索引语义与线性扫描一致：同侧重复 id 只认首行，本地与远端同 id 时远端优先，
/// 合并目录不重复输出。
#[test]
fn test_index_keeps_first_row_and_remote_priority() {
    let mut first = item("o/dup", "o", "dup");
    first.name = "First".to_string();
    let mut second = item("o/dup", "o", "dup");
    second.name = "Second".to_string();
    let svc = test_service(vec![first, second, item("o/shared", "o", "shared")]);
    let mut shadow = item("o/shared", "o", "shared");
    shadow.name = "Shadow".to_string();
    let mut local_a = item("o/local", "o", "local");
    local_a.name = "Local A".to_string();
    let mut local_b = item("o/local", "o", "local");
    local_b.name = "Local B".to_string();
    svc.set_collected_items(vec![shadow, local_a, local_b]);

    assert_eq!(
        svc.get_remote_catalog_item("o/dup").map(|i| i.name),
        Some("First".to_string())
    );
    assert_eq!(
        svc.get_catalog_item("o/shared").map(|i| i.name),
        Some("Test App".to_string())
    );
    assert_eq!(
        svc.get_collected_item("o/local").map(|i| i.name),
        Some("Local A".to_string())
    );
    let merged: Vec<String> = svc
        .get_catalog_items()
        .into_iter()
        .map(|i| i.name)
        .collect();
    assert_eq!(merged, vec!["First", "Second", "Test App", "Local A"]);
    let summaries: Vec<String> = svc
        .merged_summaries()
        .into_iter()
        .map(|s| s.core.name)
        .collect();
    assert_eq!(summaries, merged);
}

/// 详情回写经索引就地合并远端与本地同 id 行；未知标识与陈旧详情不动目录。
#[test]
fn test_detail_and_platform_writeback_hit_both_buckets() {
    let svc = test_service(vec![item("o/both", "o", "both")]);
    svc.set_collected_items(vec![item("o/both", "o", "both")]);

    let mut detail = detail_for("O/Both", 42);
    svc.update_catalog_item_from_detail(&detail);
    assert_eq!(svc.get_remote_catalog_item("o/both").unwrap().stars, 42);
    assert_eq!(svc.get_collected_item("o/both").unwrap().stars, 42);

    detail.core.stars = 99;
    detail.is_stale = Some(true);
    svc.update_catalog_item_from_detail(&detail);
    assert_eq!(svc.get_remote_catalog_item("o/both").unwrap().stars, 42);

    svc.update_catalog_item_platforms("o/both", &["linux".to_string()]);
    svc.update_catalog_item_platforms("o/both", &["windows".to_string()]);
    assert_eq!(
        svc.get_remote_catalog_item("o/both").unwrap().platforms,
        vec!["linux".to_string()]
    );
    assert_eq!(
        svc.get_collected_item("o/both").unwrap().platforms,
        vec!["linux".to_string()]
    );
    svc.update_catalog_item_platforms("not-an-id", &["linux".to_string()]);
}

/// 过滤投影只为命中行构造摘要，盖章口径与全量投影一致。
#[test]
fn test_merged_summaries_filtered_matches_full_projection() {
    let mut verified = item("o/verified", "o", "verified");
    verified.is_verified = true;
    verified.category = "media".to_string();
    let svc = test_service(vec![verified, item("o/both", "o", "both")]);
    svc.set_collected_items(vec![
        item("o/both", "o", "both"),
        item("o/local", "o", "local"),
    ]);

    let mut visited = 0usize;
    let dev_rows = svc.merged_summaries_filtered(|i| {
        visited += 1;
        i.category == "dev"
    });
    assert_eq!(visited, 3);
    let full: Vec<AppSummary> = svc
        .merged_summaries()
        .into_iter()
        .filter(|s| s.core.category == "dev")
        .collect();
    assert_eq!(
        serde_json::to_value(&dev_rows).unwrap(),
        serde_json::to_value(&full).unwrap()
    );
    assert_eq!(
        dev_rows[0].core.source.as_deref(),
        Some(CATALOG_SOURCE_LOCAL)
    );
    assert_eq!(
        dev_rows[1].core.source.as_deref(),
        Some(CATALOG_SOURCE_LOCAL)
    );
}

/// 本地搜索三个分支：分类命中整体走分类、关键词按分值再按星数、空查询全量按星数。
#[test]
fn test_search_branches_keep_order_and_stamps() {
    let mut low = item("o/editor-lite", "o", "editor-lite");
    low.name = "Editor Lite".to_string();
    low.stars = 5;
    let mut high = item("o/editor", "o", "editor");
    high.name = "Editor".to_string();
    high.stars = 10;
    let mut media = item("o/player", "o", "player");
    media.name = "Player".to_string();
    media.category = "media".to_string();
    media.category_name = "影音".to_string();
    media.stars = 1;
    let svc = test_service(vec![low, high, media]);

    let ids =
        |rows: Vec<AppSummary>| -> Vec<String> { rows.into_iter().map(|s| s.core.id).collect() };
    assert_eq!(
        ids(svc.search_local_catalog("editor")),
        vec!["o/editor", "o/editor-lite"]
    );
    assert_eq!(ids(svc.search_local_catalog("影音")), vec!["o/player"]);
    assert_eq!(
        ids(svc.search_local_catalog("DEV")),
        vec!["o/editor", "o/editor-lite"]
    );
    assert_eq!(
        ids(svc.search_local_catalog("  ")),
        vec!["o/editor", "o/editor-lite", "o/player"]
    );
    assert!(svc.search_local_catalog("zzz").is_empty());
}

/// 仓库名反查：星数最高者胜出，并列取合并顺序最后一条；被远端遮蔽的本地行不参与。
#[test]
fn test_top_by_repo_name_uses_merged_view() {
    let mut a = item("a/tool", "a", "Tool");
    a.stars = 10;
    let mut b = item("b/tool", "b", "tool");
    b.stars = 10;
    let svc = test_service(vec![a, b]);
    let mut shadow = item("b/tool", "b", "tool");
    shadow.stars = 1000;
    let mut c = item("c/tool", "c", "tool");
    c.stars = 5;
    svc.set_collected_items(vec![shadow, c]);

    let store = svc.read_store();
    assert_eq!(
        store.top_by_repo_name("tool").map(|i| i.id.as_str()),
        Some("b/tool")
    );
    assert_eq!(store.top_by_repo_name("tool").map(|i| i.stars), Some(10));
    assert!(store.top_by_repo_name("none").is_none());
}

/// 文本派生缓存：目录未变时复用同一实例；详情回写不失效；整体替换任一侧即重建。
#[test]
fn test_derived_cache_lifecycle() {
    let svc = test_service(vec![item("o/remote", "o", "remote")]);
    let first = svc.read_store().derived();
    assert!(Arc::ptr_eq(&first, &svc.read_store().derived()));

    let detail = detail_for("o/remote", 7);
    svc.update_catalog_item_from_detail(&detail);
    svc.update_catalog_item_platforms("o/remote", &["linux".to_string()]);
    assert!(Arc::ptr_eq(&first, &svc.read_store().derived()));

    let mut local = item("o/local", "o", "local");
    local.aliases = vec!["LocalAlias".to_string()];
    svc.set_collected_items(vec![local]);
    let second = svc.read_store().derived();
    assert!(!Arc::ptr_eq(&first, &second));
    assert_eq!(
        second.aliases.get("o/local"),
        Some(&vec!["LocalAlias".to_string()])
    );

    svc.update_items(vec![item("o/other", "o", "other")]);
    assert!(!Arc::ptr_eq(&second, &svc.read_store().derived()));
}

/// 常驻目录构建的画像与按合并目录切片构建的画像逐项一致（含 Fork 反查与本地补位）。
#[test]
fn test_build_affinity_profile_matches_slice_build() {
    use crate::db::{RawAffinitySignals, UserRepoSignal};
    use crate::recommend::{AffinitySources, UserAffinityProfile};

    let mut editor = item("acme/editor", "acme", "editor");
    editor.description = "fast code editor".to_string();
    editor.stars = 500;
    editor.aliases = vec!["CodePad".to_string()];
    let mut player = item("media/player", "media", "player");
    player.category = "media".to_string();
    player.description = "video player".to_string();
    player.stars = 300;
    let mut clone_editor = item("other/editor", "other", "editor");
    clone_editor.description = "another editor".to_string();
    clone_editor.stars = 50;
    let svc = test_service(vec![editor, player, clone_editor]);
    let mut notes = item("me/notes", "me", "notes");
    notes.category = "office".to_string();
    notes.description = "markdown notes".to_string();
    let mut shadow = item("media/player", "media", "player");
    shadow.description = "local shadow text".to_string();
    svc.set_collected_items(vec![notes, shadow]);

    let now = 1_700_000_000;
    let raw = RawAffinitySignals {
        favorites: vec![("acme/editor".to_string(), now - 86_400)],
        watched: vec![("me/notes".to_string(), now)],
        views: vec![
            ("media/player".to_string(), now - 3_600),
            ("ghost/app".to_string(), now),
        ],
        searches: vec![("markdown editor".to_string(), now)],
        repo_signals: vec![UserRepoSignal {
            full_name: "alice/editor".to_string(),
            relation: "forked".to_string(),
            language: "Rust".to_string(),
            description: "my fork".to_string(),
            stars: 1,
            forks: 0,
            updated_at: now - 10,
        }],
        user_stars: vec![("media/player".to_string(), now)],
        interest_seeds: vec!["dev".to_string()],
        ..RawAffinitySignals::default()
    };

    let merged = svc.get_catalog_items();
    for sources in [
        AffinitySources::ALL,
        AffinitySources {
            local: true,
            github: false,
        },
    ] {
        let from_store = svc.build_affinity_profile(&raw, now, sources);
        let from_slice =
            UserAffinityProfile::from_signals_with_sources(&raw, &merged, now, sources);
        assert!(from_store.has_signals);
        assert_eq!(from_store.has_signals, from_slice.has_signals);
        assert_eq!(from_store.category_weights, from_slice.category_weights);
        assert_eq!(from_store.owner_weights, from_slice.owner_weights);
        assert_eq!(from_store.token_weights, from_slice.token_weights);
        assert_eq!(from_store.known_ids, from_slice.known_ids);
        assert_eq!(from_store.signal_count, from_slice.signal_count);
        assert_eq!(from_store.seeds, from_slice.seeds);
        assert_eq!(*from_store.aliases, *from_slice.aliases);
        for tok in ["editor", "player", "codepad", "markdown", "unseen"] {
            assert_eq!(from_store.idf.weight(tok), from_slice.idf.weight(tok));
        }
    }
}

#[test]
fn test_mixed_case_bucket_ids_and_owner_count() {
    let mut remote_mixed = item("Acme/Tool", "Acme", "Tool");
    remote_mixed.description = "remote tool".to_string();
    let remote_other = item("other/app", "other", "app");
    let svc = test_service(vec![remote_mixed, remote_other]);
    svc.set_collected_items(vec![
        item("acme/tool", "acme", "tool"),
        item("Local/App", "Local", "App"),
    ]);

    assert_eq!(svc.count_remote_by_owner("acme"), 1);
    assert_eq!(svc.count_remote_by_owner("local"), 0);
    assert!(svc.is_cataloged("acme/tool"));
    assert!(svc.is_cataloged("local/app"));
    assert_eq!(
        svc.get_catalog_item("acme/tool").map(|i| i.description),
        Some("remote tool".to_string())
    );

    let merged = svc.merged_summaries();
    let ids: Vec<&str> = merged.iter().map(|s| s.core.id.as_str()).collect();
    assert_eq!(ids, vec!["Acme/Tool", "other/app", "Local/App"]);

    let raw = crate::db::RawAffinitySignals {
        favorites: vec![("local/app".to_string(), 1_700_000_000)],
        ..Default::default()
    };
    let profile =
        svc.build_affinity_profile(&raw, 1_700_000_000, crate::recommend::AffinitySources::ALL);
    assert_eq!(profile.seeds.len(), 1);
    assert_eq!(profile.seeds[0].id, "local/app");
}

#[test]
fn test_search_score_alternatives_priority_and_single_char_description_gate() {
    let mut alt_hit = item("rustdesk/rustdesk", "rustdesk", "rustdesk");
    alt_hit.name = "RustDesk".to_string();
    alt_hit.stars = 10;

    let mut desc_hit = item("other/helper", "other", "helper");
    desc_hit.name = "Helper".to_string();
    desc_hit.description = "不同于 TeamViewer 的轻量工具".to_string();
    desc_hit.stars = 99_999;

    let mut single_char_desc = item("other/xtool", "other", "xtool");
    single_char_desc.name = "Alpha".to_string();
    single_char_desc.description = "contains z inside".to_string();

    let svc = test_service(vec![desc_hit, alt_hit, single_char_desc]);

    let hits = svc.search_local_catalog("toDesk");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].core.id, "rustdesk/rustdesk");

    let ranked = svc.search_local_catalog("teamviewer");
    assert_eq!(ranked.len(), 2);
    assert_eq!(
        ranked[0].core.id, "rustdesk/rustdesk",
        "alternative match (38) must outrank description-only match (20) despite fewer stars"
    );
    assert_eq!(ranked[1].core.id, "other/helper");

    assert!(
        svc.search_local_catalog("z").is_empty(),
        "single-char query must not trigger description fuzzy match"
    );
    let two_char = svc.search_local_catalog("zi");
    assert!(two_char.is_empty());
    let inside_hit = svc.search_local_catalog("inside");
    assert_eq!(inside_hit.len(), 1);
    assert_eq!(inside_hit[0].core.id, "other/xtool");
}

#[test]
fn test_find_similar_apps_cataloged_external_hidden_and_clamping() {
    let mut seed_item = item("rustdesk/rustdesk", "rustdesk", "rustdesk");
    seed_item.name = "RustDesk".to_string();
    seed_item.category = "system".to_string();
    seed_item.description = "远程桌面控制工具".to_string();
    seed_item.description_en = Some("Remote desktop control software".to_string());
    seed_item.aliases = vec!["远程桌面".to_string(), "remote desktop".to_string()];
    seed_item.stars = 80_000;

    let mut same_owner = item("rustdesk/rustdesk-server", "rustdesk", "rustdesk-server");
    same_owner.name = "RustDesk Server".to_string();
    same_owner.category = "system".to_string();
    same_owner.description = "远程桌面自建中继服务".to_string();
    same_owner.aliases = vec!["远程桌面".to_string(), "中继".to_string()];
    same_owner.stars = 5_000;

    let mut hidden_peer = item("hidden/remote-app", "hidden", "remote-app");
    hidden_peer.name = "Hidden Remote".to_string();
    hidden_peer.category = "system".to_string();
    hidden_peer.description = "Remote desktop control alternative".to_string();
    hidden_peer.aliases = vec!["remote desktop".to_string()];
    hidden_peer.stars = 90_000;

    let mut same_track = item("acme/moonlight", "acme", "moonlight");
    same_track.name = "Moonlight".to_string();
    same_track.category = "system".to_string();
    same_track.description = "远程桌面低延迟串流".to_string();
    same_track.description_en = Some("Remote desktop streaming".to_string());
    same_track.aliases = vec!["远程桌面".to_string(), "串流".to_string()];
    same_track.stars = 20_000;

    let mut extra_items = Vec::new();
    for idx in 0..10 {
        let mut peer = item(&format!("peer/sys-{idx}"), "peer", &format!("sys-{idx}"));
        peer.name = format!("System Peer {idx}");
        peer.category = "system".to_string();
        peer.description = "远程桌面工具".to_string();
        peer.aliases = vec!["远程桌面".to_string()];
        peer.stars = 100 + idx as u64;
        extra_items.push(peer);
    }

    let mut unrelated = item("media/music", "media", "music");
    unrelated.name = "Music Player".to_string();
    unrelated.category = "media".to_string();
    unrelated.description = "Audio equalizer".to_string();

    let mut catalog = vec![seed_item, same_owner, hidden_peer, same_track, unrelated];
    catalog.extend(extra_items);
    let svc = test_service(catalog);

    let hidden: std::collections::HashSet<String> =
        ["hidden/remote-app".to_string()].into_iter().collect();

    // 1. 已收录应用：排除自身、排除隐藏应用、透出目标平替标签
    let plan = svc.find_similar_apps(
        &SimilarAppSeed {
            clean_id: "rustdesk/rustdesk",
            name: None,
            owner: None,
            category: None,
            description: None,
            description_en: None,
        },
        &hidden,
        Some(4),
    );
    assert!(plan.target_alternatives.iter().any(|a| a == "TeamViewer"));
    assert!(!plan
        .items
        .iter()
        .any(|i| i.app.core.id == "rustdesk/rustdesk"));
    assert!(!plan
        .items
        .iter()
        .any(|i| i.app.core.id == "hidden/remote-app"));
    assert!(!plan.items.iter().any(|i| i.app.core.id == "media/music"));
    assert_eq!(plan.items.len(), 4);
    let owner_hit = plan
        .items
        .iter()
        .find(|i| i.app.core.id == "rustdesk/rustdesk-server")
        .expect("same owner peer should match");
    assert!(owner_hit
        .reasons
        .iter()
        .any(|r| matches!(r, crate::recommend::Reason::Owner { .. })));

    // 2. limit 夹紧在 1..=8
    let min_clamped = svc.find_similar_apps(
        &SimilarAppSeed {
            clean_id: "rustdesk/rustdesk",
            name: None,
            owner: None,
            category: None,
            description: None,
            description_en: None,
        },
        &hidden,
        Some(0),
    );
    assert_eq!(min_clamped.items.len(), 1);
    let max_clamped = svc.find_similar_apps(
        &SimilarAppSeed {
            clean_id: "rustdesk/rustdesk",
            name: None,
            owner: None,
            category: None,
            description: None,
            description_en: None,
        },
        &hidden,
        Some(100),
    );
    assert_eq!(max_clamped.items.len(), 8);

    // 3. 未收录外部应用：仅凭 name/category/description 命中同赛道已收录应用
    let external_plan = svc.find_similar_apps(
        &SimilarAppSeed {
            clean_id: "external/anydesk-clone",
            name: Some("AnyDesk Clone"),
            owner: Some("external"),
            category: Some("system"),
            description: Some("远程桌面控制"),
            description_en: Some("Remote desktop control"),
        },
        &hidden,
        Some(4),
    );
    assert!(!external_plan.items.is_empty());
    assert!(external_plan
        .items
        .iter()
        .any(|i| i.app.core.id == "rustdesk/rustdesk"));
    assert!(external_plan.items[0].reasons.iter().any(|r| matches!(
        r,
        crate::recommend::Reason::Keywords { .. } | crate::recommend::Reason::Category { .. }
    )));

    // 4. 零结果边界
    let empty_plan = svc.find_similar_apps(
        &SimilarAppSeed {
            clean_id: "external/nothing",
            name: Some("Unicorn"),
            owner: Some("nobody"),
            category: Some("unknown-cat"),
            description: Some("Quantum flux"),
            description_en: None,
        },
        &hidden,
        None,
    );
    assert!(empty_plan.items.is_empty());
    assert!(empty_plan.target_alternatives.is_empty());
}

fn merge_remote_first(remote: Vec<CatalogItem>, local: Vec<CatalogItem>) -> Vec<CatalogItem> {
    let mut seen: std::collections::HashSet<String> = remote.iter().map(|i| i.id.clone()).collect();
    let mut out = remote;
    for item in local {
        if seen.insert(item.id.clone()) {
            out.push(item);
        }
    }
    out
}
