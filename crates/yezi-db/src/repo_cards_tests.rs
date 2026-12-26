use super::*;

fn summary(id: &str) -> AppSummary {
    let (owner, repo) = id.split_once('/').unwrap();
    AppSummary {
        core: AppCore {
            id: id.to_string(),
            name: repo.to_string(),
            description_en: None,
            owner: owner.to_string(),
            repo: repo.to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: String::new(),
            stars: 0,
            forks: 0,
            license: String::new(),
            latest_version: "latest".to_string(),
            category: "external".to_string(),
            category_name: "跨平台开源".to_string(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: None,
            platforms: vec![],
            is_cataloged: Some(false),
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
    }
}

fn full(id: &str) -> AppSummary {
    let mut s = summary(id);
    s.core.description = "A real tool".to_string();
    s.core.description_en = Some("A real tool".to_string());
    s.core.icon = "https://avatars.githubusercontent.com/u/1".to_string();
    s.core.icon_bg = "#123456".to_string();
    s.core.stars = 1200;
    s.core.forks = 30;
    s.core.license = "MIT".to_string();
    s.core.latest_version = "v1.2.3".to_string();
    s.core.category = "dev".to_string();
    s.core.category_name = "开发工具".to_string();
    s.core.homepage = Some("https://example.com".to_string());
    s
}

fn up(summary: AppSummary, confirmed_other: bool, is_private: Option<bool>) -> RepoCardUpsert {
    RepoCardUpsert {
        summary,
        confirmed_other,
        is_private,
    }
}

fn db() -> Database {
    Database::open_in_memory().unwrap()
}

#[test]
fn data_and_body_image_icons_are_stripped_and_never_overwrite_remote_icon() {
    let db = db();
    let mut s = summary("Acme/Tool");
    s.core.icon = "  DATA:image/png;base64,AAAA ".to_string();
    db.upsert_repo_card(&up(s, false, None)).unwrap();
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(card.summary.core.icon, "");
    assert_eq!(card.summary.core.id, "acme/tool");

    db.upsert_repo_card(&up(full("acme/tool"), false, None))
        .unwrap();
    let mut s = summary("acme/tool");
    s.core.icon = "data:image/svg+xml;base64,BBBB".to_string();
    db.upsert_repo_card(&up(s, false, None)).unwrap();
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(
        card.summary.core.icon,
        "https://avatars.githubusercontent.com/u/1"
    );

    let mut s = summary("acme/tool");
    s.core.icon = "https://img.shields.io/badge/build-passing-green.svg".to_string();
    db.upsert_repo_card(&up(s, false, None)).unwrap();
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(
        card.summary.core.icon,
        "https://avatars.githubusercontent.com/u/1"
    );
}

#[test]
fn placeholders_never_overwrite_real_values() {
    let db = db();
    db.upsert_repo_card(&up(full("acme/tool"), false, None))
        .unwrap();
    for desc in [
        "开源软件项目",
        "GitHub 社区开源项目",
        "No description available",
        "...",
        " - ",
        "  ",
    ] {
        let mut s = summary("acme/tool");
        s.core.name = "加载中...".to_string();
        s.core.description = desc.to_string();
        s.core.description_en = Some(desc.to_string());
        s.core.latest_version = "...".to_string();
        s.core.license = "unknown".to_string();
        s.core.homepage = Some("  ".to_string());
        db.upsert_repo_card(&up(s, false, None)).unwrap();
    }
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    let c = &card.summary.core;
    assert_eq!(c.name, "tool");
    assert_eq!(c.description, "A real tool");
    assert_eq!(c.description_en.as_deref(), Some("A real tool"));
    assert_eq!(c.latest_version, "v1.2.3");
    assert_eq!(c.license, "MIT");
    assert_eq!(c.category, "dev");
    assert_eq!(c.category_name, "开发工具");
    assert_eq!(c.icon_bg, "#123456");
    assert_eq!(c.homepage.as_deref(), Some("https://example.com"));
    assert_eq!(c.stars, 1200);
    assert!(!c.is_verified);
    assert_eq!(c.is_cataloged, None);
    assert_eq!(c.source, None);
}

#[test]
fn empty_version_reads_back_as_latest() {
    let db = db();
    db.upsert_repo_card(&up(summary("acme/tool"), false, None))
        .unwrap();
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(card.summary.core.latest_version, "latest");
}

#[test]
fn platform_state_upgrades_monotonically() {
    let db = db();
    db.upsert_repo_card(&up(summary("acme/tool"), true, None))
        .unwrap();
    assert!(
        db.get_repo_card("acme/tool")
            .unwrap()
            .unwrap()
            .confirmed_other
    );

    // 未知空平台不冲掉已确认 Other
    db.upsert_repo_card(&up(summary("acme/tool"), false, None))
        .unwrap();
    assert!(
        db.get_repo_card("acme/tool")
            .unwrap()
            .unwrap()
            .confirmed_other
    );

    // 具体平台升级并清零 confirmed_other
    let mut s = summary("acme/tool");
    s.core.platforms = vec!["windows".to_string()];
    db.upsert_repo_card(&up(s, false, None)).unwrap();
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(card.summary.core.platforms, vec!["windows"]);
    assert!(!card.confirmed_other);

    // 空平台（未知或确认 Other）都不降级具体平台
    db.upsert_repo_card(&up(summary("acme/tool"), false, None))
        .unwrap();
    db.upsert_repo_card(&up(summary("acme/tool"), true, None))
        .unwrap();
    db.patch_repo_card_platforms("acme/tool", "acme", "tool", &[], None, true)
        .unwrap();
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(card.summary.core.platforms, vec!["windows"]);
    assert!(!card.confirmed_other);
}

#[test]
fn preseeded_platform_rows_hidden_until_full_metadata_arrives() {
    let db = db();
    db.patch_repo_card_platforms(
        "acme/tool",
        "acme",
        "tool",
        &["macos".to_string()],
        Some("v2.0.0"),
        false,
    )
    .unwrap();
    assert!(db.get_repo_card("acme/tool").unwrap().is_none());
    assert!(db
        .get_repo_cards_batch_and_touch(&["acme/tool".to_string()], 10)
        .unwrap()
        .is_empty());
    let state = db
        .get_repo_card_platform_state("acme/tool")
        .unwrap()
        .unwrap();
    assert_eq!(state.platforms, vec!["macos"]);

    let mut s = full("acme/tool");
    s.core.latest_version = "latest".to_string();
    db.upsert_repo_card(&up(s, false, None)).unwrap();
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(card.summary.core.platforms, vec!["macos"]);
    assert_eq!(card.summary.core.latest_version, "v2.0.0");
    assert!(card.updated_at > 0);
}

#[test]
fn unknown_platform_patch_without_row_is_noop() {
    let db = db();
    db.patch_repo_card_platforms("acme/tool", "acme", "tool", &[], None, false)
        .unwrap();
    assert!(db
        .get_repo_card_platform_state("acme/tool")
        .unwrap()
        .is_none());
}

#[test]
fn batch_touch_and_lru_prune_keep_recent_rows() {
    let db = db();
    let items: Vec<RepoCardUpsert> = ["a/one", "a/two", "a/three"]
        .iter()
        .map(|id| up(full(id), false, None))
        .collect();
    assert_eq!(db.upsert_repo_cards_batch(&items).unwrap(), 3);
    db.exec_write("UPDATE repo_card_cache SET last_accessed_at = 100", [])
        .unwrap();

    let hits = db
        .get_repo_cards_batch_and_touch(&["A/One".to_string(), "a/missing".to_string()], 500)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits["a/one"].last_accessed_at, 500);

    let deleted = db.prune_repo_card_cache(1).unwrap();
    assert_eq!(deleted, 2);
    assert!(db.get_repo_card("a/one").unwrap().is_some());
    assert!(db.get_repo_card("a/two").unwrap().is_none());
}

#[test]
fn purge_and_skip_cataloged_ids() {
    let db = db();
    let items: Vec<RepoCardUpsert> = ["o/remote", "o/local", "o/draft", "o/free"]
        .iter()
        .map(|id| up(full(id), false, None))
        .collect();
    db.upsert_repo_cards_batch(&items).unwrap();
    db.exec_write(
        "INSERT INTO catalog_apps (id, name, owner, repo, category, category_name) VALUES ('o/remote', 'r', 'o', 'remote', 'dev', '开发')",
        [],
    )
    .unwrap();
    db.exec_write(
        "INSERT INTO custom_apps (id, payload_json, status, created_at, updated_at, archived) VALUES
            ('o/local', '{}', 'local_collected', 1, 1, 0),
            ('o/draft', '{}', 'draft', 1, 1, 0)",
        [],
    )
    .unwrap();
    assert_eq!(db.purge_cataloged_repo_cards().unwrap(), 2);
    assert!(db.get_repo_card("o/remote").unwrap().is_none());
    assert!(db.get_repo_card("o/local").unwrap().is_none());
    assert!(db.get_repo_card("o/draft").unwrap().is_some());
    assert!(db.get_repo_card("o/free").unwrap().is_some());

    // 已收录 id 不再写入
    assert!(!db
        .upsert_repo_card(&up(full("o/remote"), false, None))
        .unwrap());
    assert!(db.get_repo_card("o/remote").unwrap().is_none());
}

#[test]
fn private_flag_preserved_on_partial_writes_and_purged() {
    let db = db();
    db.upsert_repo_card(&up(full("me/secret"), false, Some(true)))
        .unwrap();
    db.upsert_repo_card(&up(full("me/public"), false, None))
        .unwrap();
    db.upsert_repo_card(&up(summary("me/secret"), false, None))
        .unwrap();
    assert!(db.get_repo_card("me/secret").unwrap().unwrap().is_private);
    assert_eq!(db.delete_private_repo_cards().unwrap(), 1);
    assert!(db.get_repo_card("me/secret").unwrap().is_none());
    assert!(db.get_repo_card("me/public").unwrap().is_some());
}

#[test]
fn icon_sync_respects_allow_clear() {
    let db = db();
    db.upsert_repo_card(&up(full("acme/tool"), false, None))
        .unwrap();
    let before = db.get_repo_card("acme/tool").unwrap().unwrap().updated_at;
    assert!(!db
        .sync_repo_card_icon("acme/tool", "data:image/png;base64,AA", false)
        .unwrap());
    assert!(db
        .sync_repo_card_icon("acme/tool", "https://example.com/logo.png", false)
        .unwrap());
    let card = db.get_repo_card("acme/tool").unwrap().unwrap();
    assert_eq!(card.summary.core.icon, "https://example.com/logo.png");
    assert_eq!(card.updated_at, before);
    assert!(db.sync_repo_card_icon("acme/tool", "", true).unwrap());
    assert_eq!(
        db.get_repo_card("acme/tool")
            .unwrap()
            .unwrap()
            .summary
            .core
            .icon,
        ""
    );
}

#[test]
fn batch_upsert_skips_cataloged_and_merges_duplicate_ids_in_order() {
    let db = db();
    db.exec_write(
        "INSERT INTO catalog_apps (id, name, owner, repo, category, category_name) VALUES ('o/remote', 'r', 'o', 'remote', 'dev', '开发')",
        [],
    )
    .unwrap();
    let mut second = summary("O/Free");
    second.core.description = "second".to_string();
    let items = vec![
        up(full("o/remote"), false, None),
        up(full("o/free"), false, Some(true)),
        up(second, false, None),
    ];
    assert_eq!(db.upsert_repo_cards_batch(&items).unwrap(), 2);
    assert!(db.get_repo_card("o/remote").unwrap().is_none());
    let card = db.get_repo_card("o/free").unwrap().unwrap();
    // 同批后者以前者写入结果为基线：非占位描述覆盖，私有标记与 Star 保留。
    assert_eq!(card.summary.core.description, "second");
    assert_eq!(card.summary.core.stars, 1200);
    assert!(card.is_private);

    // 内存目录已判定未收录的入口跳过查表。
    assert_eq!(
        db.upsert_uncataloged_repo_cards_batch(&[up(full("o/other"), false, None)])
            .unwrap(),
        1
    );
}

#[test]
fn snapshots_batch_exposes_platform_shells_and_full_cards() {
    let db = db();
    db.patch_repo_card_platforms(
        "acme/shell",
        "acme",
        "shell",
        &["linux".to_string()],
        Some("v1.0.0"),
        false,
    )
    .unwrap();
    db.upsert_repo_card(&up(full("acme/full"), true, None))
        .unwrap();
    let snaps = db
        .get_repo_card_snapshots_batch(&[
            "ACME/Shell".to_string(),
            "acme/full".to_string(),
            "acme/missing".to_string(),
        ])
        .unwrap();
    assert_eq!(snaps.len(), 2);
    let shell = &snaps["acme/shell"];
    assert_eq!(shell.platform.platforms, vec!["linux"]);
    assert!(shell.card.is_none());
    let full = &snaps["acme/full"];
    assert!(full.card.is_some());
    assert_eq!(
        full.platform,
        db.get_repo_card_platform_state("acme/full")
            .unwrap()
            .unwrap()
    );
}

#[test]
fn hot_dao_query_plans_use_key_lookups_or_lru_index() {
    use std::cell::RefCell;
    thread_local! {static SQL:RefCell<Vec<String>>=const { RefCell::new(Vec::new()) };}
    let mut db = db();
    let ids = vec!["owner/repo".to_owned()];
    db.conn
        .trace(Some(|s| SQL.with_borrow_mut(|q| q.push(s.to_owned()))));
    db.is_cataloged_card_id(&ids[0]).unwrap();
    db.cataloged_card_ids_batch(&ids).unwrap();
    db.load_signal_briefs(&ids).unwrap();
    db.delete_repo_etags_for_ids(&ids).unwrap();
    db.prune_api_etag_cache(10).unwrap();
    db.conn.trace(None);
    let queries = SQL
        .take()
        .into_iter()
        .filter(|s| {
            let s = s.trim_start();
            s.starts_with("SELECT") || s.starts_with("DELETE")
        })
        .collect::<Vec<_>>();
    assert_eq!(queries.len(), 5);
    for sql in queries {
        let plan: Vec<String> = db
            .query_vec(&format!("EXPLAIN QUERY PLAN {sql}"), [], |r| r.get(3))
            .unwrap();
        let plan = plan.join("; ");
        assert!(plan.contains("SEARCH "), "{sql}: {plan}");
        assert!(
            !plan.split("; ").any(|row| row.starts_with("SCAN ")
                && !row.contains("USING INDEX idx_api_etag_last_checked")),
            "{sql}: {plan}"
        );
        if sql.contains("custom_apps") {
            assert!(plan.contains("idx_custom_apps_library_id_nocase"), "{plan}");
        }
        if sql.contains("WHERE repo_id") {
            assert!(plan.contains("idx_api_etag_repo_id"), "{plan}");
        }
    }
}

#[test]
fn repo_card_filters_native_display_origins_but_keeps_remote_urls() {
    let db = db();
    let id = "fixture/native";
    let remote = "https://example.invalid/icons/test.png";
    let mut seed = full(id);
    seed.core.icon = remote.into();
    assert!(db.upsert_repo_card(&up(seed, false, None)).unwrap());
    for display in [
        "yezi-asset://localhost/icons/test.png?v=0000000000000001",
        "http://yezi-asset.localhost/icons/test.png?v=0000000000000001",
        "HTTPS://YEZI-ASSET.LOCALHOST.:8070/icons/test.png",
        "http:///yezi-asset.localhost/test.png",
    ] {
        assert_eq!(sanitize_card_icon(display), "");
        assert!(!db.sync_repo_card_icon(id, display, false).unwrap());
        let mut incoming = full(id);
        incoming.core.icon = display.into();
        db.upsert_repo_card(&up(incoming, false, None)).unwrap();
        assert_eq!(
            db.get_repo_card(id).unwrap().unwrap().summary.core.icon,
            remote
        );
    }
}
