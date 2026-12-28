use super::{Database, CURRENT_USER_VERSION};

#[test]
fn fresh_db_stamps_user_version_and_reinit_is_idempotent() {
    let db = Database::open_in_memory().expect("内存数据库应当可用");
    assert_eq!(
        db.user_version().unwrap(),
        CURRENT_USER_VERSION,
        "新库经 init_schema 应当盖章至当前版本"
    );
    // 重复 init：版本号保持不变，不重跑已完成迁移
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
}

#[test]
fn legacy_v0_db_upgrades_column_and_stamps_version() {
    // 构造缺收录标记列且 user_version = 0 的数据库形态
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE user_favorites (
            app_id TEXT PRIMARY KEY,
            favorited_at INTEGER NOT NULL
        );
        INSERT INTO user_favorites (app_id, favorited_at) VALUES ('rustdesk/rustdesk', 1700000000);
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();

    assert_eq!(
        db.user_version().unwrap(),
        CURRENT_USER_VERSION,
        "v0 数据库应当执行 v0→v1 迁移并写入当前版本号"
    );
    let has_col: bool = db
        .query_scalar_opt(
            "SELECT 1 FROM pragma_table_info('user_favorites') WHERE name = 'is_cataloged'",
            [],
        )
        .unwrap()
        .unwrap_or(false);
    assert!(has_col, "缺列应当被幂等补齐");
    // 未标注行默认收录标记为 0（fail-closed）
    let entries = db.get_favorite_entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].app_id, "rustdesk/rustdesk");
    assert!(!entries[0].is_cataloged, "未标注行收录标记应当默认 0");
}

#[test]
fn higher_version_db_stays_readonly_without_downgrade_stamp() {
    // 高版本数据库不降级 user_version、不跑迁移链，幂等基底 DDL 仍执行（缺表/缺列自愈）。
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), 99, "高版本库不得被降级盖章");
    // 幂等基底照常执行：新表可建、查询可用。
    let tables: i64 = db
        .query_scalar_opt(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('update_results', 'catalog_apps', 'app_details')",
            [],
        )
        .unwrap()
        .unwrap_or(0);
    assert_eq!(tables, 3, "幂等基底在高版本库上仍应补齐表结构");
}

#[test]
fn v5_db_purges_fat_list_snapshots_and_creates_card_tables() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE trend_board_cache (
            cache_key TEXT PRIMARY KEY,
            board TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            payload_bytes INTEGER DEFAULT 0,
            cached_at INTEGER
        );
        CREATE TABLE starred_feed_cache (
            cache_key TEXT PRIMARY KEY,
            owner_scope TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            payload_bytes INTEGER NOT NULL DEFAULT 0,
            cached_at INTEGER NOT NULL
        );
        INSERT INTO trend_board_cache VALUES ('daily||', 'daily', '{"v":1,"repos":[]}', 10, 1);
        INSERT INTO starred_feed_cache VALUES ('@me:x', '@me:x', '{"v":1,"rows":[]}', 10, 1);
        PRAGMA user_version = 5;
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    let count = |sql: &str| -> i64 { db.query_scalar_opt(sql, []).unwrap().unwrap_or(-1) };
    assert_eq!(count("SELECT COUNT(*) FROM trend_board_cache"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM starred_feed_cache"), 0);
    assert_eq!(
        count("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('repo_card_cache', 'search_list_cache')"),
        2
    );
}

#[test]
fn v4_db_github_affinity_switch_inherits_disabled_personalization() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE user_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        INSERT INTO user_settings VALUES ('enable_local_affinity', 'false');
        PRAGMA user_version = 4;
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    assert_eq!(
        db.get_setting("enable_github_affinity").unwrap().as_deref(),
        Some("false")
    );
}

#[test]
fn v3_db_migrates_update_rules_so_lock_supersedes_skip() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE update_rules (
            app_id TEXT PRIMARY KEY,
            skipped_version TEXT,
            is_frozen INTEGER NOT NULL DEFAULT 0,
            is_hidden INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL
        );
        INSERT INTO update_rules VALUES ('yetone/magpie', 'v1', 1, 1, 1);
        INSERT INTO update_rules VALUES ('wezterm/wezterm', 'v2', 0, 0, 1);
        INSERT INTO update_rules VALUES ('obsproject/obs-studio', NULL, 0, 0, 1);
        PRAGMA user_version = 3;
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);

    let magpie = db.get_rule("yetone/magpie").unwrap().unwrap();
    assert!(magpie.is_frozen && magpie.is_hidden);
    assert_eq!(magpie.skipped_version, None);
    let wezterm = db.get_rule("wezterm/wezterm").unwrap().unwrap();
    assert_eq!(wezterm.skipped_version.as_deref(), Some("v2"));
    assert!(db.get_rule("obsproject/obs-studio").unwrap().is_none());
}

#[test]
fn v2_db_migrates_view_history_without_unique_constraint_and_preserves_rows() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE view_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            app_id TEXT UNIQUE NOT NULL,
            viewed_at INTEGER NOT NULL
        );
        INSERT INTO view_history (id, app_id, viewed_at) VALUES (221, 'acme/alpha', 1700000100);
        INSERT INTO view_history (id, app_id, viewed_at) VALUES (239, 'acme/beta', 1700000200);
        PRAGMA user_version = 2;
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);

    // 迁移后可写入同 app_id 的多条浏览事件且旧数据完整保留
    assert!(db.record_app_view_at("acme/alpha", 1700000300).unwrap());
    let rows: i64 = db
        .query_scalar_opt("SELECT COUNT(*) FROM view_history", [])
        .unwrap()
        .unwrap_or(0);
    assert_eq!(rows, 3);
    let ids = db.get_recently_viewed_app_ids().unwrap();
    assert_eq!(ids, vec!["acme/alpha", "acme/beta"]);
}

#[test]
fn v6_db_heals_poisoned_catalog_and_custom_apps_maccy_platforms() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE catalog_apps (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            owner TEXT NOT NULL,
            repo TEXT NOT NULL,
            icon TEXT NOT NULL DEFAULT '',
            icon_bg TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            description_en TEXT,
            category TEXT NOT NULL,
            category_name TEXT NOT NULL,
            aliases_json TEXT NOT NULL DEFAULT '[]',
            alternatives_json TEXT NOT NULL DEFAULT '[]',
            default_version TEXT NOT NULL DEFAULT '',
            added_at TEXT,
            license TEXT NOT NULL DEFAULT '',
            stars INTEGER NOT NULL DEFAULT 0,
            forks INTEGER NOT NULL DEFAULT 0,
            is_verified INTEGER NOT NULL DEFAULT 0,
            homepage TEXT,
            platforms_json TEXT NOT NULL DEFAULT '[]',
            identifiers_json TEXT NOT NULL DEFAULT '{}',
            install_dirs_json TEXT NOT NULL DEFAULT '[]',
            search_subdirs_json TEXT NOT NULL DEFAULT '[]',
            publishers_json TEXT NOT NULL DEFAULT '[]',
            forge TEXT NOT NULL DEFAULT 'github',
            forge_host TEXT NOT NULL DEFAULT 'github.com',
            manifest_synced_at INTEGER NOT NULL DEFAULT 0,
            detail_synced_at INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE custom_apps (
            id TEXT PRIMARY KEY,
            payload_json TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'draft',
            pr_url TEXT,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            archived INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE app_details (
            app_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            owner TEXT NOT NULL,
            repo TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            description_en TEXT,
            icon TEXT NOT NULL DEFAULT '',
            icon_bg TEXT NOT NULL DEFAULT '',
            stars INTEGER NOT NULL DEFAULT 0,
            forks INTEGER NOT NULL DEFAULT 0,
            license TEXT NOT NULL DEFAULT '',
            latest_version TEXT NOT NULL DEFAULT '',
            category TEXT NOT NULL DEFAULT 'external',
            category_name TEXT NOT NULL DEFAULT '跨平台开源',
            forge TEXT NOT NULL DEFAULT 'github',
            forge_host TEXT NOT NULL DEFAULT 'github.com',
            homepage TEXT,
            platforms_json TEXT NOT NULL DEFAULT '[]',
            changelog TEXT NOT NULL DEFAULT '',
            readme_markdown TEXT NOT NULL DEFAULT '',
            readme_variants_json TEXT,
            releases_json TEXT NOT NULL DEFAULT '[]',
            cached_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE api_etag_cache (
            endpoint_url TEXT PRIMARY KEY,
            etag TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            last_checked_at INTEGER NOT NULL
        );
        CREATE TABLE user_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        -- 1. catalog_apps 内置 Maccy 被老版误写入 ["windows"]
        INSERT INTO catalog_apps (id, name, owner, repo, category, category_name, platforms_json, identifiers_json)
        VALUES ('p0deje/maccy', 'Maccy', 'p0deje', 'Maccy', 'system', '系统实用', '["windows"]', '{"macos":["Maccy.app"],"windows":[]}');

        -- 2. catalog_apps 非内置条目但有 app_details .app.zip 证据
        INSERT INTO catalog_apps (id, name, owner, repo, category, category_name, platforms_json, identifiers_json)
        VALUES ('acme/mac-only', 'MacOnly', 'acme', 'mac-only', 'tools', '效率工具', '["windows"]', '{}');
        INSERT INTO app_details (app_id, name, owner, repo, releases_json)
        VALUES ('acme/mac-only', 'MacOnly', 'acme', 'mac-only', '[{"name":"MacOnly.app.zip","download_url":"https://example.com/MacOnly.app.zip","size_bytes":5000000,"sha256":null,"os":"windows","arch":"universal","kind":"portable_zip"}]');

        -- 3. custom_apps：一个与截图同构（platforms=["windows"] 且 identifiers.macos=["Maccy.app"]），另一个是真 Windows 应用
        INSERT INTO custom_apps (id, payload_json, status, created_at, updated_at, archived)
        VALUES (
            'custom/maccy-like',
            '{"id":"custom/maccy-like","name":"Maccy","owner":"custom","repo":"maccy-like","icon":"","icon_bg":"","description":"desc","category":"system","category_name":"系统实用","aliases":[],"default_version":"1.0","license":"MIT","stars":1,"forks":0,"is_verified":false,"platforms":["windows"],"identifiers":{"macos":["Maccy.app"],"windows":[]}}',
            'collected',
            100,
            200,
            0
        );
        INSERT INTO custom_apps (id, payload_json, status, created_at, updated_at, archived)
        VALUES (
            'custom/win-app',
            '{"id":"custom/win-app","name":"WinApp","owner":"custom","repo":"win-app","icon":"","icon_bg":"","description":"desc","category":"system","category_name":"系统实用","aliases":[],"default_version":"1.0","license":"MIT","stars":1,"forks":0,"is_verified":false,"platforms":["windows"],"identifiers":{"windows":["winapp.exe"],"macos":[]}}',
            'collected',
            100,
            200,
            0
        );

        -- 4. 清单 ETag 与同步周期记录应被清掉，其它 ETag 保留
        INSERT INTO api_etag_cache VALUES ('https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json', 'W/"cat"', '[]', 100);
        INSERT INTO api_etag_cache VALUES ('https://api.github.com/repos/o/r', 'W/"repo"', '{}', 100);
        INSERT INTO user_settings VALUES ('catalog_last_synced_day', '2026-11-15');
        INSERT INTO user_settings VALUES ('catalog_last_synced_url', 'https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json');

        PRAGMA user_version = 6;
        "#,
    )
    .unwrap();

    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);

    assert!(db.catalog_snapshot_urls().unwrap().is_empty());
    let sources = db.catalog_app_sources().unwrap();
    assert_eq!(sources.len(), 2);
    assert!(sources.values().all(Option::is_none));

    let maccy = db.get_catalog_app("p0deje/maccy").unwrap().unwrap();
    assert_eq!(maccy.platforms, vec!["macos"]);

    let mac_only = db.get_catalog_app("acme/mac-only").unwrap().unwrap();
    assert_eq!(mac_only.platforms, vec!["macos"]);

    let custom_mac = db.get_custom_app("custom/maccy-like").unwrap().unwrap();
    assert_eq!(custom_mac.item.platforms, vec!["macos"]);
    assert_eq!(custom_mac.updated_at, 200);

    let custom_win = db.get_custom_app("custom/win-app").unwrap().unwrap();
    assert_eq!(custom_win.item.platforms, vec!["windows"]);

    assert!(db
        .get_etag("https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json")
        .unwrap()
        .is_none());
    assert!(db
        .get_etag("https://api.github.com/repos/o/r")
        .unwrap()
        .is_some());
    assert!(db.get_setting("catalog_last_synced_day").unwrap().is_none());
}

#[test]
fn migrate_v8_to_v9_creates_launchpad_discussion_cache() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA user_version = 8;").unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    db.record_launchpad_upvote("superMC5657/yezi-launchpad", 3, "D_3", 5, true, 100)
        .unwrap();
    let st = db
        .get_launchpad_discussion_state("supermc5657/yezi-launchpad", 3)
        .unwrap()
        .unwrap();
    assert_eq!(st.upvote_count, 5);
    assert_eq!(st.viewer_has_upvoted, Some(true));
}

#[test]
fn migrate_v9_to_v11_creates_ui_prefs_and_install_scope() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE installed_apps (
            app_id TEXT PRIMARY KEY,
            app_name TEXT NOT NULL,
            version TEXT NOT NULL,
            version_source TEXT NOT NULL DEFAULT 'auto',
            installed_at INTEGER NOT NULL,
            install_method TEXT NOT NULL,
            install_path TEXT NOT NULL,
            asset_name TEXT NOT NULL,
            asset_sha256 TEXT NOT NULL,
            uninstall_command TEXT
        );
        INSERT INTO installed_apps VALUES ('o/app', 'App', '1.0', 'auto', 1, 'portable_zip', 'D:\bin\app.exe', 'app.zip', 'sha', NULL);
        PRAGMA user_version = 9;
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    let row = db.get_installed_app("o/app").unwrap().unwrap();
    assert_eq!(row.install_scope, None);
    db.set_ui_pref("ui.filter.platforms", r#"["windows"]"#)
        .unwrap();
    assert_eq!(
        db.get_ui_pref("ui.filter.platforms").unwrap().as_deref(),
        Some(r#"["windows"]"#)
    );
}

#[test]
fn migrate_v10_main_with_install_scope_upgrades_to_v11_with_ui_prefs() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE installed_apps (
            app_id TEXT PRIMARY KEY,
            app_name TEXT NOT NULL,
            version TEXT NOT NULL,
            version_source TEXT NOT NULL DEFAULT 'auto',
            installed_at INTEGER NOT NULL,
            install_method TEXT NOT NULL,
            install_scope TEXT NOT NULL DEFAULT '',
            install_path TEXT NOT NULL,
            asset_name TEXT NOT NULL,
            asset_sha256 TEXT NOT NULL,
            uninstall_command TEXT
        );
        INSERT INTO installed_apps VALUES ('o/main', 'Main', '2.0', 'auto', 10, 'portable_binary', 'external_inplace', 'D:\bin\main.exe', 'main.exe', 'sha', NULL);
        PRAGMA user_version = 10;
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    let row = db.get_installed_app("o/main").unwrap().unwrap();
    assert_eq!(
        row.install_scope,
        Some(yezi_model::models::InstallScope::ExternalInplace)
    );
    db.set_ui_pref("ui.theme", "dark").unwrap();
    assert_eq!(db.get_ui_pref("ui.theme").unwrap().as_deref(), Some("dark"));
}

#[test]
fn migrate_v10_gpui_with_ui_prefs_upgrades_to_v11_with_install_scope() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE installed_apps (
            app_id TEXT PRIMARY KEY,
            app_name TEXT NOT NULL,
            version TEXT NOT NULL,
            version_source TEXT NOT NULL DEFAULT 'auto',
            installed_at INTEGER NOT NULL,
            install_method TEXT NOT NULL,
            install_path TEXT NOT NULL,
            asset_name TEXT NOT NULL,
            asset_sha256 TEXT NOT NULL,
            uninstall_command TEXT
        );
        CREATE TABLE ui_prefs (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO installed_apps VALUES ('o/gpui', 'Gpui', '1.0', 'auto', 10, 'portable_zip', 'D:\yezi\o-gpui', 'gpui.zip', 'sha', NULL);
        INSERT INTO ui_prefs VALUES ('ui.filter.platforms', '["linux"]', 100);
        PRAGMA user_version = 10;
        "#,
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    assert_eq!(
        db.get_ui_pref("ui.filter.platforms").unwrap().as_deref(),
        Some(r#"["linux"]"#)
    );
    let mut row = db.get_installed_app("o/gpui").unwrap().unwrap();
    assert_eq!(row.install_scope, None);
    row.install_scope = Some(yezi_model::models::InstallScope::YeziPortable);
    db.save_installed_app(&row).unwrap();
    assert_eq!(
        db.get_installed_app("o/gpui")
            .unwrap()
            .unwrap()
            .install_scope,
        Some(yezi_model::models::InstallScope::YeziPortable)
    );
}

#[test]
fn both_v11_shapes_get_identity_not_deletion_rights() {
    for evidence in [false, true] {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA user_version=11;
            CREATE TABLE installed_apps(app_id TEXT PRIMARY KEY);
            INSERT INTO installed_apps VALUES ('demo/cli');",
        )
        .unwrap();
        if evidence {
            conn.execute_batch("CREATE TABLE installer_evidence(app_id TEXT PRIMARY KEY, installed_at INTEGER, path TEXT, receipt TEXT);
                INSERT INTO installer_evidence VALUES ('demo/cli',42,'/bin/cli','legacy');").unwrap();
        }
        let db = Database::from_connection(conn);
        db.init_schema().unwrap();
        let first = db.installation("demo/cli").unwrap();
        assert!(first.file_proof.is_none() && first.removal_grant.is_none());
        assert!(!db
            .record_exists("SELECT 1 FROM receipt_bindings", [])
            .unwrap());
        db.init_schema().unwrap();
        assert_eq!(db.installation("demo/cli").unwrap(), first);
    }
}

#[test]
fn failed_v12_rolls_back_before_version_stamp() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA user_version=11; CREATE TABLE uninstall_history(broken TEXT);")
        .unwrap();
    let db = Database::from_connection(conn);
    assert!(db.init_schema().is_err());
    assert_eq!(db.user_version().unwrap(), 11);
    assert!(!db
        .record_exists(
            "SELECT 1 FROM sqlite_master WHERE name='installation_instances'",
            []
        )
        .unwrap());
}

fn legacy_etag_db(path: &std::path::Path, version: i64) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE api_etag_cache(endpoint_url TEXT PRIMARY KEY, etag TEXT NOT NULL,
             payload_json TEXT NOT NULL, last_checked_at INTEGER NOT NULL);
         CREATE TABLE app_details(app_id TEXT PRIMARY KEY, name TEXT NOT NULL,
             owner TEXT NOT NULL, repo TEXT NOT NULL, cached_at INTEGER NOT NULL DEFAULT 0,
             forge TEXT DEFAULT 'github', releases_json TEXT NOT NULL DEFAULT '[]');
         INSERT INTO app_details(app_id,name,owner,repo,cached_at) VALUES
             ('Owner/Repo','old','O','R',8), ('owner/repo','tie','O','R',9),
             ('OWNER/REPO','winner','O','R',9), ('oWner/repo','older','O','R',5);",
    )
    .unwrap();
    for (url, _) in ENDPOINTS {
        conn.execute(
            "INSERT INTO api_etag_cache VALUES (?1,'tag','{}',10)",
            [url],
        )
        .unwrap();
    }
    conn.pragma_update(None, "user_version", version).unwrap();
}

const ENDPOINTS: &[(&str, Option<&str>)] = &[
    (
        "https://api.github.com/repos/Owner/Repo/releases?page=2",
        Some("owner/repo"),
    ),
    (
        "https://codeberg.org/api/v1/repos/O/R",
        Some("codeberg:o/r"),
    ),
    (
        "https://forge.test:8443/api/v1/repos/O/R",
        Some("gitea:forge.test:8443/o/r"),
    ),
    (
        "https://gitlab.com/api/v4/projects/O%2FR/releases",
        Some("gitlab:o/r"),
    ),
    (
        "https://git.example/api/v4/projects/O%2fR",
        Some("gitlab:git.example/o/r"),
    ),
    ("https://api.github.com.evil/repos/O/R", None),
    ("https://gitlab.com/api/v4/projects/1234", None),
    ("https://api.github.com/user/starred", None),
];

const INDEXES: &[&str] = &[
    "idx_api_etag_last_checked",
    "idx_api_etag_repo_id",
    "idx_user_repo_signals_relation",
    "idx_lifecycle_ops_app_kind_status",
    "idx_catalog_apps_source_url",
    "idx_user_feed_feedback_created",
];

fn assert_v13(db: &Database) {
    for index in INDEXES {
        assert!(db
            .record_exists(
                "SELECT 1 FROM sqlite_schema WHERE type='index' AND name=?1",
                [index]
            )
            .unwrap());
    }
    for (url, expected) in ENDPOINTS {
        let actual: Option<String> = db
            .conn
            .query_row(
                "SELECT repo_id FROM api_etag_cache WHERE endpoint_url=?1",
                [url],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(actual.as_deref(), *expected, "{url}");
    }
    let rows: Vec<(String, String)> = db
        .query_vec("SELECT app_id,name FROM app_details", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(rows, vec![("owner/repo".into(), "winner".into())]);
}

#[test]
fn v10_and_v11_open_through_v13_and_reopen() {
    for version in [10, 11] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upgrade.db");
        legacy_etag_db(&path, version);
        for _ in 0..2 {
            let db = Database::open(&path).unwrap();
            assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
            assert_v13(&db);
            assert_connection_pragmas(&db);
        }
    }
}

#[test]
fn failed_v13_open_rolls_back_data_ddl_and_stamp_and_can_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retry.db");
    legacy_etag_db(&path, 11);
    let blocker = "idx_user_feed_feedback_created";
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(&format!("CREATE TABLE {blocker}(id INTEGER)"))
            .unwrap();
    }
    assert!(Database::open(&path).is_err());
    {
        let db = Database::from_connection(rusqlite::Connection::open(&path).unwrap());
        assert_eq!(db.user_version().unwrap(), 12);
        assert_eq!(
            db.query_scalar_opt::<i64, _>("SELECT COUNT(*) FROM app_details", [])
                .unwrap(),
            Some(4)
        );
        assert!(!db
            .record_exists(
                "SELECT 1 FROM pragma_table_info('api_etag_cache') WHERE name='repo_id'",
                []
            )
            .unwrap());
        assert!(!db
            .record_exists(
                "SELECT 1 FROM sqlite_schema WHERE name='idx_api_etag_last_checked'",
                []
            )
            .unwrap());
        db.conn
            .execute_batch(&format!("DROP TABLE {blocker}"))
            .unwrap();
    }
    let db = Database::open(&path).unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    assert_v13(&db);
}

fn assert_connection_pragmas(db: &Database) {
    for (pragma, value) in [
        ("foreign_keys", 1),
        ("cache_size", -16000),
        ("temp_store", 2),
    ] {
        assert_eq!(
            db.conn
                .pragma_query_value(None, pragma, |row| row.get::<_, i64>(0))
                .unwrap(),
            value
        );
    }
}

#[test]
fn configured_connections_enforce_foreign_keys_and_cascade() {
    let db = Database::open_in_memory().unwrap();
    assert_connection_pragmas(&db);
    // Disable the pre-existing compatibility trigger to test the FK action itself.
    db.conn
        .execute_batch(
            "DROP TRIGGER desktop_shortcut_ended;
        INSERT INTO installation_instances(app_id, installation_id) VALUES ('a','valid');
        INSERT INTO desktop_shortcuts VALUES ('valid','p','t','proof');
        DELETE FROM installation_instances WHERE app_id='a'",
        )
        .unwrap();
    assert!(!db
        .record_exists("SELECT 1 FROM desktop_shortcuts", [])
        .unwrap());
    assert!(db
        .conn
        .execute(
            "INSERT INTO desktop_shortcuts VALUES ('absent','p','t','proof')",
            []
        )
        .is_err());
}

#[test]
fn fresh_and_upgraded_v13_have_same_logical_schema() {
    let fresh = Database::open_in_memory().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v12.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        // Historical v9 snapshot and its actual migrations give us a non-current layout.
        conn.execute_batch(include_str!(
            "../../yezi-core/tests/fixtures/tauri_v0_2_4_sanitized.sql"
        ))
        .unwrap();
    }
    let upgraded = Database::open(&path).unwrap();
    // Historical app tables can differ in physical column order; compare names/types/
    // defaults/PK positions and index targets/order rather than CREATE TABLE text.
    let schema = |db: &Database| -> Vec<String> {
        db.query_vec(
            "SELECT 'C:'||s.name||':'||p.name||':'||p.type||':'||p.[notnull]||':'||coalesce(p.dflt_value,'NULL')||':'||p.pk
             FROM sqlite_schema s, pragma_table_info(s.name) p WHERE s.type='table'
             UNION ALL SELECT 'I:'||s.name||':'||i.name||':'||i.[unique]||':'||i.partial||':'||x.seqno||':'||x.name||':'||x.[desc]
             FROM sqlite_schema s, pragma_index_list(s.name) i, pragma_index_xinfo(i.name) x
             WHERE s.type='table' AND x.[key]=1 ORDER BY 1", [], |r| r.get(0)
        ).unwrap()
    };
    assert_eq!(schema(&fresh), schema(&upgraded));
}

#[test]
fn v12_and_v14_user_data_survive_concurrent_opens_and_reopen() {
    for version in [12, 14] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("yezi.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(include_str!("../tests/fixtures/legacy_user_data.sql"))
                .unwrap();
            conn.execute_batch(include_str!("installer_v12.sql"))
                .unwrap();
            if version == 14 {
                conn.execute_batch(
                    "CREATE TABLE catalog_source_snapshots (
                    url TEXT PRIMARY KEY NOT NULL, items_json TEXT NOT NULL, etag TEXT,
                    trusted INTEGER NOT NULL DEFAULT 0, conditional_ready INTEGER NOT NULL DEFAULT 0
                );",
                )
                .unwrap();
            }
            conn.pragma_update(None, "user_version", version).unwrap();
        }
        let verify = || {
            let mut conn = rusqlite::Connection::open(&path).unwrap();
            conn.trace(Some(|sql| {
                if sql.starts_with("ALTER TABLE installed_apps ADD COLUMN shared_import_dir") {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }));
            let db = Database::open_connection(conn).unwrap();
            assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
            assert_eq!(
                db.get_setting("download_dir").unwrap().as_deref(),
                Some("private/download")
            );
            let app = db.get_installed_app("demo/tool").unwrap().unwrap();
            assert_eq!(app.version, "1.0");
            assert_eq!(app.install_path, "private/tool");
            let draft = db.get_custom_app("demo/draft").unwrap().unwrap();
            assert_eq!(draft.item.name, "Draft");
            assert!(!draft.version_token.is_empty());
            draft.version_token
        };
        let ready = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            let readers = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        ready.wait();
                        verify()
                    })
                })
                .collect::<Vec<_>>();
            let tokens = readers
                .into_iter()
                .map(|r| r.join().unwrap())
                .collect::<Vec<_>>();
            let reopened = verify();
            assert!(tokens.iter().all(|t| t == &reopened));
        });
    }
}

#[test]
fn disk_full_rolls_back_install_and_inventory_and_allows_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("full.db");
    let db = Database::open(&path).unwrap();
    let mut app = crate::tests::fixtures::sample_app();
    app.version = "1.0".into();
    db.save_installed_app(&app).unwrap();
    let revision = db.inventory_revision();
    app.version = "2.0".into();
    let pages: u32 = db
        .conn
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .unwrap();
    db.conn
        .execute_batch(&format!("PRAGMA max_page_count={pages}"))
        .unwrap();
    // Exercise SQLite's own SQLITE_FULL rollback without filling the host volume.
    let err = db
        .with_immediate_transaction(|| {
            db.save_installed_app(&app)?;
            db.publish_inventory(std::slice::from_ref(&app.app_id), &[]);
            db.conn.execute(
                "INSERT INTO user_settings(key,value) VALUES ('large', zeroblob(1048576))",
                [],
            )?;
            Ok(())
        })
        .unwrap_err();
    assert_eq!(err.sqlite_error_code(), Some(rusqlite::ErrorCode::DiskFull));
    assert!(db.conn.is_autocommit());
    assert_eq!(db.inventory_revision(), revision);
    assert_eq!(
        db.get_installed_app(&app.app_id).unwrap().unwrap().version,
        "1.0"
    );
    assert!(db.get_setting("large").unwrap().is_none());
    db.conn
        .execute_batch("PRAGMA max_page_count=1000000")
        .unwrap();
    db.with_immediate_transaction(|| db.save_installed_app(&app))
        .unwrap();
    drop(db);
    let db = Database::open(path).unwrap();
    assert_eq!(
        db.get_installed_app(&app.app_id).unwrap().unwrap().version,
        "2.0"
    );
}

#[test]
fn immediate_rollback_restores_inventory_hidden_ids_and_revision() {
    let db = Database::open_in_memory().unwrap();
    let app = crate::tests::fixtures::sample_app();
    db.save_installed_app(&app).unwrap();
    db.publish_inventory(std::slice::from_ref(&app.app_id), &[]);
    let before = db.inventory_revision();
    let failed: rusqlite::Result<()> = db.with_immediate_transaction(|| {
        db.save_installed_app(&app)?;
        assert!(db.get_installed_app(&app.app_id)?.is_some());
        db.publish_inventory(&["other".into()], &[]);
        Err(rusqlite::Error::InvalidQuery)
    });
    assert!(failed.is_err());
    assert!(db.get_installed_app(&app.app_id).unwrap().is_none());
    assert_eq!(db.inventory_revision(), before);
}

#[test]
fn v14_rollback_preserves_v13_then_backfills_before_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v14-retry.sqlite");
    legacy_etag_db(&path, 11);
    let blocker = "idx_launchpad_feed_baselines_repo";
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE {blocker}(broken TEXT);
             CREATE TABLE launchpad_feed_cache (
                source_url TEXT PRIMARY KEY, payload_json TEXT NOT NULL,
                payload_bytes INTEGER NOT NULL, cached_at INTEGER NOT NULL
             );"
        ))
        .unwrap();
        let manifest = r#"{"version":1,"items":[{
            "id":"o/r","owner":"o","repo":"r","discussion_repo":"board/feed",
            "discussion_number":55,"discussion_node_id":"D_55","discussion_upvotes":6,
            "discussion_comments_count":3,"stars":10} ]}"#;
        conn.execute(
            "INSERT INTO launchpad_feed_cache VALUES('feed',?1,length(?1),?2)",
            rusqlite::params![manifest, crate::now_secs()],
        )
        .unwrap();
        conn.execute(
            "UPDATE app_details SET releases_json=?1 WHERE name='winner'",
            [r#"[{"name":"r-2.0.AppImage","download_url":"https://example.test/r.AppImage","size_bytes":50000000,"kind":"other","os":"other","arch":"other","recommended":false}]"#],
        ).unwrap();
    }
    assert!(Database::open(&path).is_err(), "v14 index name is occupied");
    {
        let db = Database::from_connection(rusqlite::Connection::open(&path).unwrap());
        assert_eq!(db.user_version().unwrap(), 13);
        assert_v13(&db);
        assert!(!db
            .record_exists(
                "SELECT 1 FROM sqlite_schema WHERE name='launchpad_feed_baselines'",
                []
            )
            .unwrap());
        assert!(!db.record_exists("SELECT 1 FROM pragma_table_info('app_details') WHERE name='summary_platforms_json'", []).unwrap());
        db.conn
            .execute_batch(&format!("DROP TABLE {blocker}"))
            .unwrap();
    }
    for delta in [1, 2] {
        let db = Database::open(&path).unwrap();
        assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
        assert_connection_pragmas(&db);
        assert_v13(&db);
        let projected = db
            .query_scalar_opt::<String, _>(
                "SELECT summary_platforms_json FROM app_details WHERE app_id='owner/repo'",
                [],
            )
            .unwrap();
        assert_eq!(projected.as_deref(), Some(r#"["linux"]"#));
        db.adjust_launchpad_repo_stars("O", "R", 1).unwrap();
        let st = db
            .get_launchpad_discussion_state("board/feed", 55)
            .unwrap()
            .unwrap();
        assert_eq!(
            (st.stars, st.upvote_count, st.comments_count),
            (Some(10 + delta), 6, Some(3))
        );
        assert_eq!(st.node_id, "D_55");
    }
}

#[test]
fn lifecycle_guard_v15_discards_only_unverified_node_updates_once() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("yezi.db");
    {
        let db = Database::open(&path).unwrap();
        for method in ["npm", " pnpm ", "Yarn", "bun", "portable_zip"] {
            db.conn
                .execute(
                    "INSERT INTO installed_apps (app_id, app_name, version, installed_at,
                install_method, install_path, asset_name, asset_sha256)
                VALUES (?1, 'Tool', '1.0.0', 1, ?2, 'fixture', 'tool', '')",
                    rusqlite::params![method.trim().to_lowercase(), method],
                )
                .unwrap();
        }
        db.conn
            .execute_batch(
                "INSERT INTO update_results (app_id, app_name, installed_version,
            latest_version, has_update, checked_at)
            SELECT app_id, app_name, version, '2.0.0', 1, 1 FROM installed_apps;
            PRAGMA user_version = 15;",
            )
            .unwrap();
    }
    {
        let db = Database::open(&path).unwrap();
        let updates = db.get_cached_updates().unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].app_id, "portable_zip");
        for id in ["npm", "pnpm", "yarn", "bun"] {
            assert!(db.get_cached_update_version(id).unwrap().is_none());
            assert!(db.get_managed_record(id).unwrap().is_some());
        }
        db.conn
            .execute_batch(
                "INSERT INTO update_results (app_id, app_name, installed_version,
            latest_version, has_update, checked_at) VALUES ('npm','Tool','1.0.0','2.0.0',1,2);",
            )
            .unwrap();
    }
    let reopened = Database::open(&path).unwrap();
    assert_eq!(reopened.get_cached_updates().unwrap().len(), 2);
}

#[test]
fn v14_catalog_snapshots_are_refetched_once_to_gain_release_dates() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("yezi.db");
    {
        let db = Database::open(&path).unwrap();
        db.conn
            .execute_batch(
                "ALTER TABLE catalog_apps DROP COLUMN released_at;
                 INSERT INTO catalog_source_snapshots (url, items_json, etag, trusted)
                     VALUES ('https://example.com/catalog.json', '[]', 'W/\"1\"', 0);
                 UPDATE catalog_source_snapshots SET conditional_ready = 1;
                 INSERT OR REPLACE INTO user_settings (key, value)
                     VALUES ('catalog_last_synced_day', '2026-12-22'), ('theme', 'dark');
                 PRAGMA user_version = 14;",
            )
            .unwrap();
    }
    let url = "https://example.com/catalog.json";
    let db = Database::open(&path).unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    assert!(!db.can_reuse_catalog_source_etag(url).unwrap());
    let snapshot = db.catalog_snapshot(url).unwrap().unwrap();
    assert_eq!(snapshot.etag, None);
    assert_eq!(db.get_setting("catalog_last_synced_day").unwrap(), None);
    assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("dark"));
    assert!(db
        .record_exists(
            "SELECT 1 FROM pragma_table_info('catalog_apps') WHERE name='released_at'",
            []
        )
        .unwrap());
}

#[test]
fn readme_projection_restores_raw_text_and_invalidates_only_affected_entries() {
    let db = Database::open_in_memory().unwrap();
    db.conn.execute_batch(r#"
        PRAGMA user_version=16;
        INSERT INTO app_details(app_id,name,owner,repo,readme_markdown,readme_variants_json,cached_at)
        VALUES ('o/a','a','o','a','[docs]: https://raw.githubusercontent.com/o/a/HEAD/doc.md%23x','["%23gh-dark-mode-only"]',100),
               ('o/b','b','o','b','![x](x.png%23gh-light-mode-only)',NULL,100),
               ('o/c','c','o','c','plain','[]',100);
        INSERT INTO api_etag_cache(endpoint_url,etag,payload_json,last_checked_at)
        VALUES ('https://api.github.com/repos/o/a/readme','etag','[docs]: doc.md#x',99);
    "#).unwrap();
    db.init_schema().unwrap();
    let rows: Vec<(String,Option<String>,i64)> = db.query_vec(
        "SELECT readme_markdown,readme_variants_json,cached_at FROM app_details ORDER BY app_id",
        [],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(
        rows,
        vec![
            ("[docs]: doc.md#x".into(), None, 100),
            ("".into(), None, 0),
            ("plain".into(), Some("[]".into()), 100),
        ]
    );
}

#[test]
fn split_v18_migration_preserves_updates_and_keeps_existing_platforms_manual() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("yezi.db");
    {
        let db = Database::open(&path).unwrap();
        db.conn.execute_batch(
            r#"ALTER TABLE update_results DROP COLUMN release_target_json;
               ALTER TABLE custom_apps DROP COLUMN platforms_inferred;
               INSERT INTO update_results (app_id, app_name, installed_version, latest_version, has_update, checked_at)
                  VALUES ('o/r', 'Tool', 'v1', 'v2', 1, 10);
               INSERT INTO custom_apps (id, payload_json, created_at, updated_at, version_token)
                  VALUES ('o/r', '{"platforms":["linux"]}', 1, 2, 'draft-token');
               PRAGMA user_version = 18;"#
        ).unwrap();
    }
    let db = Database::open(&path).unwrap();
    assert_eq!(db.user_version().unwrap(), CURRENT_USER_VERSION);
    let updates = db.get_cached_updates().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].latest_version, "v2");
    assert!(updates[0].release_target.is_none());
    assert!(db.record_exists("SELECT 1 FROM custom_apps WHERE id='o/r' AND version_token='draft-token' AND json_extract(payload_json, '$.platforms[0]')='linux'", []).unwrap());
    assert!(!db.draft_platforms_inferred("o/r").unwrap());
}

#[test]
fn split_v17_same_repo_detail_survives_as_unbound_offline_data() {
    let db = Database::open_in_memory().unwrap();
    db.conn
        .execute_batch(
            "ALTER TABLE app_details DROP COLUMN release_json;
    INSERT INTO app_details(app_id,name,owner,repo,latest_version,cached_at)
    VALUES ('o/r','tool','o','r','v1',strftime('%s','now'));
    PRAGMA user_version=17;",
        )
        .unwrap();
    db.init_schema().unwrap();
    let row = db.get_app_detail("o/r", None).unwrap().unwrap();
    assert_eq!(row.core.latest_version, "v1");
    assert!(row.release.is_none() && row.release_target.is_none());
}
