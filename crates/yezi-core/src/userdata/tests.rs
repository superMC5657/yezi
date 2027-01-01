use super::*;

#[test]
fn test_validate_app_id() {
    assert!(validate_app_id("rustdesk/rustdesk"));
    assert!(validate_app_id("rustdesk"));
    assert!(validate_app_id("gh:rustdesk/rustdesk"));
    assert!(validate_app_id("cb:owner/repo"));
    assert!(!validate_app_id(""));
    assert!(!validate_app_id("   "));
    assert!(!validate_app_id("owner/repo with space"));
    assert!(!validate_app_id("a\nb"));
    assert!(!validate_app_id("///"));
    assert!(!validate_app_id("rm -rf /"));
}

#[test]
fn test_parse_import_payload_merge_rules() {
    let json = r#"{
        "version": 1,
        "favorites": ["RustDesk/RustDesk", " videolan/vlc ", "bareword", "bad id!", 123, "rustdesk/rustdesk"],
        "watched": ["localsend/localsend", "foo", ""],
        "settings": {
            "theme": "dark",
            "language": "en",
            "detail_cache_ttl_minutes": 60,
            "watch_notify_frequency": "daily",
            "evil_key": "rm -rf",
            "github_token": "should-be-ignored"
        }
    }"#;
    let plan = parse_import_payload(json).expect("合法导入 JSON 应当解析成功");
    assert_eq!(
        plan.favorites,
        vec!["rustdesk/rustdesk".to_string(), "videolan/vlc".to_string()]
    );
    assert_eq!(plan.watched, vec!["localsend/localsend".to_string()]);
    // 仅白名单设置项通过（evil_key 与 github_token 均被忽略），数值/布尔转字符串
    let mut keys: Vec<&str> = plan.settings.iter().map(|(k, _)| k.as_str()).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "detail_cache_ttl_minutes",
            "language",
            "theme",
            "watch_notify_frequency"
        ]
    );
    assert!(plan
        .settings
        .contains(&("detail_cache_ttl_minutes".to_string(), "60".to_string())));

    assert!(parse_import_payload(r#"{"version": 2}"#).is_err());
    assert!(parse_import_payload("not json").is_err());
    let minimal = parse_import_payload(r#"{"version": 1}"#).unwrap();
    assert!(minimal.favorites.is_empty());
    assert!(minimal.watched.is_empty());
    assert!(minimal.settings.is_empty());
}

#[test]
fn test_backup_settings_full_round_trip() {
    // 导出 → JSON → 导入往返：除 github_token 外的全部设置无损通过，
    // 混合 JSON 类型（字符串/数值/布尔）统一转字符串；version 保持为 1。
    // show_custom/showCustom 开关随备份往返（默认开；缺席即默认开，不污染旧备份）。
    let json = r#"{
        "version": 1,
        "favorites": ["rustdesk/rustdesk"],
        "watched": ["localsend/localsend"],
        "settings": {
            "theme": "dark",
            "language": "zh-CN",
            "ui_scale": "110",
            "font_size": "16",
            "portable_dir": "D:\\apps",
            "shared_dir": "D:\\bin",
            "download_dir": "D:\\dl",
            "custom_scan_dirs": "[\"D:\\\\PortableApps\"]",
            "active_mirror": "direct",
            "launch_on_startup": true,
            "update_frequency": "daily",
            "detail_cache_ttl_minutes": 60,
            "catalog_source_url": "https://example.com/catalog.json",
            "watch_notify_frequency": "startup",
            "show_custom": "true",
            "showCustom": "true",
            "github_token": "gho_should-never-leak"
        }
    }"#;
    let plan = parse_import_payload(json).expect("全量设置导入 JSON 应当解析成功");
    let got: std::collections::HashMap<&str, &str> = plan
        .settings
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    for key in IMPORT_SETTINGS_ALLOWLIST {
        assert!(got.contains_key(key), "白名单键缺失: {}", key);
    }
    assert_eq!(got.get("theme"), Some(&"dark"));
    assert_eq!(got.get("language"), Some(&"zh-CN"));
    assert_eq!(got.get("ui_scale"), Some(&"110"));
    assert_eq!(
        got.get("custom_scan_dirs"),
        Some(&"[\"D:\\\\PortableApps\"]")
    );
    assert_eq!(got.get("launch_on_startup"), Some(&"true"));
    assert_eq!(got.get("detail_cache_ttl_minutes"), Some(&"60"));
    // github_token 被刻意排除：永不经备份流转
    assert!(!got.contains_key("github_token"));
    assert!(!plan.settings.iter().any(|(_, v)| v.contains("gho_")));
}

#[test]
fn test_import_backup_merges_favorites_watch_and_settings_against_in_memory_db() {
    use crate::db::Database;
    use crate::models::InstalledApp;

    let db = Database::open_in_memory().expect("内存数据库应当可用");
    db.save_installed_app(&InstalledApp {
        app_id: "rustdesk/rustdesk".to_string(),
        app_name: "RustDesk".to_string(),
        version: "1.0.0".to_string(),
        version_source: crate::models::VersionSource::Auto,
        installed_at: 1700000000,
        install_method: "test".to_string(),
        install_scope: None,
        install_path: "C:\\test".to_string(),
        asset_name: "test.exe".to_string(),
        asset_sha256: "abc".to_string(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    })
    .expect("预置已安装应用应当成功");

    let json = r#"{
        "version": 1,
        "favorites": ["RustDesk/RustDesk", "https://github.com/videolan/vlc"],
        "watched": ["rustdesk/rustdesk"],
        "settings": {
            "theme": "light",
            "detail_cache_ttl_minutes": 999,
            "show_custom": "false",
            "github_token": "gho_secret_must_be_ignored"
        }
    }"#;

    let (result, _) =
        import_backup_with_effects(&db, &crate::github::CatalogService::new_empty(), json)
            .expect("导入应当成功");
    assert_eq!(result.favorites_added, 2);
    assert_eq!(result.watched_added, 1);
    assert_eq!(result.settings_applied, 3);

    let favs = db.get_favorites().unwrap();
    assert!(favs.contains(&"rustdesk/rustdesk".to_string()));
    assert!(favs.contains(&"videolan/vlc".to_string()));
    assert!(db
        .get_watched_apps()
        .unwrap()
        .iter()
        .any(|w| w.app_id == "rustdesk/rustdesk"));
    assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("light"));
    // 非法 TTL 挡位经 normalize_setting_value 归一为 运行期策略的默认 TTL
    let expected_ttl = crate::db::default_detail_cache_ttl_minutes().to_string();
    assert_eq!(
        db.get_setting("detail_cache_ttl_minutes")
            .unwrap()
            .as_deref(),
        Some(expected_ttl.as_str())
    );
    assert_eq!(
        db.get_setting("show_custom").unwrap().as_deref(),
        Some("false")
    );
    assert!(db.get_setting("github_token").unwrap().is_none());
}

#[test]
fn test_import_backup_skips_malformed_ids_and_validates_settings_atomically() {
    use crate::db::Database;

    let db = Database::open_in_memory().expect("内存数据库应当可用");
    // 1. 缺斜杠等畸形 ID（如 "bareword"）优雅跳过，不中断其余合法条目与设置导入
    let mixed_json = r#"{
        "version": 1,
        "favorites": ["rustdesk/rustdesk", "bareword", "foo"],
        "watched": ["slashless"],
        "settings": {
            "theme": "light",
            "active_mirror": "direct",
            "launch_on_startup": true
        }
    }"#;
    let (res, effects) =
        import_backup_with_effects(&db, &crate::github::CatalogService::new_empty(), mixed_json)
            .expect("畸形 ID 应当被优雅跳过");
    assert_eq!(res.favorites_added, 1);
    assert_eq!(res.watched_added, 0);
    assert_eq!(res.settings_applied, 3);
    assert_eq!(db.get_favorites().unwrap(), vec!["rustdesk/rustdesk"]);
    assert_eq!(effects.active_mirror.as_deref(), Some("direct"));
    assert_eq!(effects.launch_on_startup, Some(true));

    // 2. 不安全设置项（非 HTTPS/环回镜像、UNC/危险协议清单源）必须 fail-fast 拒绝且零写入
    for bad_settings_json in [
        r#"{"version":1,"favorites":["a/b"],"settings":{"active_mirror":"http://evil.local"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"active_mirror":"https://127.0.0.1"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"catalog_source_url":"\\\\attacker\\share\\c.json"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"catalog_source_url":"smb://attacker/share"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"catalog_source_url":"https://user:pw@example.com/c.json"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"custom_scan_dirs":"[\"C:\\\\\"]"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"custom_scan_dirs":"[\"/\"]"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"custom_scan_dirs":"[\"C:\\\\Windows\"]"}}"#,
        r#"{"version":1,"favorites":["a/b"],"settings":{"custom_scan_dirs":"[\"\\\\\\\\host\\\\share\"]"}}"#,
    ] {
        let fresh_db = Database::open_in_memory().unwrap();
        assert!(
            import_backup_with_effects(
                &fresh_db,
                &crate::github::CatalogService::new_empty(),
                bad_settings_json
            )
            .is_err(),
            "unsafe backup must be rejected: {bad_settings_json}"
        );
        assert!(fresh_db.get_favorites().unwrap().is_empty());
        assert!(fresh_db.get_setting("active_mirror").unwrap().is_none());
        assert!(fresh_db
            .get_setting("catalog_source_url")
            .unwrap()
            .is_none());
    }

    // 3. 事务性锁值：合入中途失败整体回滚
    let fresh_db = Database::open_in_memory().unwrap();
    let err = fresh_db
        .with_immediate_transaction(|| -> rusqlite::Result<()> {
            fresh_db.add_favorite("rustdesk/rustdesk", true)?;
            Err(rusqlite::Error::InvalidParameterName(
                "注入的写入失败".to_string(),
            ))
        })
        .expect_err("注入的写入失败应当上浮");
    assert!(err.to_string().contains("注入的写入失败"));
    assert!(fresh_db.get_favorites().unwrap().is_empty());
    assert!(fresh_db.get_watched_apps().unwrap().is_empty());
}

mod draft_restore {
    use crate::github::models::CatalogItem;
    use crate::models::ImportUserDataResult;
    use crate::services::{export_backup_to, import_user_data, save_custom_app};
    use crate::{db::Database, github::CatalogService, AppState};
    use serde_json::{json, Value};

    fn state(dir: &tempfile::TempDir, filename: &str) -> AppState {
        AppState::test_with_dir(
            Database::open(dir.path().join(filename)).unwrap(),
            CatalogService::with_items(vec![]),
            dir.path().to_path_buf(),
        )
    }

    pub(super) fn item(repo: &str, name: &str) -> CatalogItem {
        serde_json::from_value(json!({
            "id": format!("owner/{repo}"), "owner": "owner", "repo": repo,
            "name": name, "icon": "", "icon_bg": "", "description": "description",
            "category": "dev", "category_name": "开发工具", "aliases": [],
            "default_version": "v1", "license": "MIT", "stars": 1, "forks": 0,
            "is_verified": true, "homepage": "https://example.org", "platforms": []
        }))
        .unwrap()
    }

    fn installed_app(path: &std::path::Path) -> crate::models::InstalledApp {
        serde_json::from_value(json!({
            "app_id": "acme/widget", "app_name": "Widget", "version": "1.0.0",
            "installed_at": 1, "install_method": "portable", "install_path": path,
            "asset_name": "widget.zip", "asset_sha256": "", "uninstall_command": "remove-widget"
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn unreadable_inventory_fails_the_export_and_keeps_the_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = std::sync::Arc::new(state(&dir, "source.db"));
        source
            .db()
            .unwrap()
            .exec_write("DROP TABLE installed_apps", [])
            .unwrap();
        let path = dir.path().join("backup.json");
        std::fs::write(&path, "previous").unwrap();
        assert!(export_backup_to(&source, &path).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous");
    }

    #[tokio::test]
    async fn v1_file_round_trip_replays_drafts_without_reviving_or_resetting_existing_entries() {
        let dir = tempfile::tempdir().unwrap();
        let source = std::sync::Arc::new(state(&dir, "source.db"));
        let target = state(&dir, "target.db");
        for repo in ["new", "active", "retired", "excluded"] {
            save_custom_app(&source, item(repo, "backup")).unwrap();
        }
        {
            let db = source.db().unwrap();
            db.retire_custom_apps_in_tx(&["owner/excluded".into()])
                .unwrap();
            db.add_favorite("owner/new", false).unwrap();
            db.watch_app("owner/new", false).unwrap();
            db.set_setting("theme", "dark").unwrap();
            db.set_setting("github_token", "secret-pat").unwrap();
            db.set_setting("github_oauth_token", "secret-oauth")
                .unwrap();
            db.set_setting("github_oauth_user", "secret-account")
                .unwrap();
            db.set_setting("oauth_device_pending", "secret-attempt")
                .unwrap();
            db.set_setting("github_oauth_client_id", "secret-override")
                .unwrap();
            db.set_ui_pref("test", "secret-pref").unwrap();
        }
        let widget = dir.path().join("widget");
        std::fs::write(&widget, b"widget").unwrap();
        let app = installed_app(&widget);
        source.db().unwrap().save_installed_app(&app).unwrap();
        let report = export_backup_to(&source, &dir.path().join("backup.json"))
            .await
            .unwrap();
        assert_eq!(
            (report.installed, report.favorites, report.watched),
            (1, 1, 1)
        );
        let raw = std::fs::read_to_string(report.path).unwrap();
        assert!(!raw.contains("secret-"));
        assert!(!raw.contains("owner/excluded"));
        let backup: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(backup["version"], 1);
        assert_eq!(backup["custom_apps"].as_array().unwrap().len(), 3);
        assert_eq!(backup["installed_apps"], json!([app]));

        for repo in ["active", "retired"] {
            save_custom_app(&target, item(repo, "local")).unwrap();
        }
        let url = "https://example.org/issue";
        {
            let db = target.db().unwrap();
            db.mark_custom_app_collected("owner/active").unwrap();
            db.mark_custom_app_submitted("owner/active", url).unwrap();
            db.retire_custom_apps_in_tx(&["owner/retired".into()])
                .unwrap();
            db.exec_write("UPDATE custom_apps SET created_at=1, updated_at=2", [])
                .unwrap();
        }
        for added in [1, 0] {
            let result = import_user_data(&target, raw.clone()).unwrap();
            assert_eq!(
                result,
                ImportUserDataResult {
                    favorites_added: added,
                    watched_added: added,
                    settings_applied: 3, // theme、watch_notify_frequency 和空的额外清单源列表
                    custom_apps_restored: 3,
                    ..Default::default()
                }
            );
            let db = target.db().unwrap();
            assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("dark"));
            // 安装记录只对原设备有效，导入不写入本机安装列表。
            assert!(db.get_installed_apps().unwrap().is_empty());
            assert_eq!(db.list_custom_apps(false).unwrap().len(), 2);
            assert_eq!(db.list_custom_apps(true).unwrap().len(), 3);
            let new = db.get_custom_app("owner/new").unwrap().unwrap();
            assert_eq!(new.status, "draft");
            for id in ["owner/active", "owner/retired"] {
                let row = db.get_custom_app(id).unwrap().unwrap();
                assert_eq!(row.item.name, "backup");
                assert_eq!(row.created_at, 1);
                assert!(row.updated_at > 2);
                assert_eq!(row.archived, id == "owner/retired");
                if id == "owner/active" {
                    assert_eq!(row.status, "submitted");
                    assert_eq!(row.pr_url.as_deref(), Some(url));
                    assert_eq!(target.catalog.get_catalog_item(id).unwrap().name, "backup");
                }
            }
        }
    }

    #[test]
    fn tauri_backup_matches_shared_partial_result_and_writes_each_draft_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let target = state(&dir, "tauri.db");
        let fixture: Value =
            serde_json::from_str(include_str!("../../../../tests/fixtures/backup-v1.json"))
                .unwrap();
        let mut backup = fixture["backup"].clone();
        let entries = backup["custom_apps"].as_array_mut().unwrap();
        entries.extend(
            fixture["invalid_entries"]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        entries.push(fixture["blocked_entry"].clone());
        {
            let db = target.db().unwrap();
            db.exec_write(
                "CREATE TRIGGER reject_backup_app BEFORE INSERT ON custom_apps
                WHEN NEW.id = 'owner/blocked' BEGIN SELECT RAISE(ABORT, 'blocked'); END",
                [],
            )
            .unwrap();
            db.exec_write(
                "CREATE TRIGGER reject_duplicate BEFORE UPDATE ON custom_apps
                BEGIN SELECT RAISE(ABORT, 'duplicate save'); END",
                [],
            )
            .unwrap();
        }
        let result = import_user_data(&target, backup.to_string()).unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            fixture["partial_result"]
        );
        let db = target.db().unwrap();
        assert_eq!(db.list_custom_apps(true).unwrap().len(), 1);
        assert_eq!(
            db.get_setting("showCustom").unwrap().as_deref(),
            Some("false")
        );
    }

    #[test]
    fn mixed_rows_report_skips_rejections_and_sql_failures_and_continue_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let target = state(&dir, "mixed.db");
        {
            let db = target.db().unwrap();
            db.set_setting("github_oauth_token", "local").unwrap();
            db.exec_write(
                "CREATE TRIGGER reject_one BEFORE INSERT ON custom_apps
                WHEN NEW.id = 'owner/blocked' BEGIN SELECT RAISE(ABORT, 'blocked'); END",
                [],
            )
            .unwrap();
        }
        let mut bad = item("bad", "bad");
        bad.owner = "mismatch".into();
        let mut last = item("app", "last");
        last.license.clear(); // 暂存档不要求协议。
        let payload = json!({
            "version": 1, "favorites": ["owner/app"],
            "settings": {"theme": "light", "github_token": "ignore", "github_oauth_token": "ignore"},
            "custom_apps": [
                {"id": "owner/app", "item": item("app", "first")},
                null, {"item": last}, {"id":" ", "item":last}, {"id":"x"}, {"id":"x", "item":{}},
                {"id": "owner/bad", "item": bad},
                {"id": "owner/blocked", "item": item("blocked", "blocked")},
                {"id": "owner/app", "item": last, "status":"submitted", "archived": true}
            ]
        });
        let result = import_user_data(&target, payload.to_string()).unwrap();
        assert_eq!(
            result,
            ImportUserDataResult {
                favorites_added: 1,
                settings_applied: 1,
                custom_apps_restored: 2,
                custom_apps_skipped: 6,
                custom_apps_failed: 1,
                ..Default::default()
            }
        );
        let db = target.db().unwrap();
        assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("light"));
        assert_eq!(
            db.get_setting("github_oauth_token").unwrap().as_deref(),
            Some("local")
        );
        assert_eq!(db.get_setting("github_token").unwrap(), None);
        assert_eq!(db.list_custom_apps(true).unwrap().len(), 1);
        let row = db.get_custom_app("owner/app").unwrap().unwrap();
        assert_eq!(row.item.name, "last");
        assert!(!row.item.is_verified);
        assert_eq!(row.status, "draft");
        assert!(!row.archived);
    }

    #[test]
    fn absent_drafts_are_compatible_but_malformed_sections_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let target = state(&dir, "legacy.db");
        let old_result: ImportUserDataResult = serde_json::from_value(json!({
            "favorites_added": 0, "watched_added": 0, "settings_applied": 0
        }))
        .unwrap();
        for backup in [json!({"version":1}), json!({"version":1,"custom_apps":[]})] {
            assert_eq!(
                import_user_data(&target, backup.to_string()).unwrap(),
                old_result
            );
        }
        for invalid in [json!({}), Value::Null, json!(false)] {
            let raw = json!({"version":1, "custom_apps":invalid, "settings":{"theme":"light"}});
            let result = import_user_data(&target, raw.to_string()).unwrap();
            assert_eq!(
                result,
                ImportUserDataResult {
                    settings_applied: 1,
                    custom_apps_invalid: true,
                    ..Default::default()
                }
            );
        }
    }

    #[test]
    fn rejected_or_rolled_back_main_import_cannot_write_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let target = state(&dir, "reject.db");
        target
            .db()
            .unwrap()
            .exec_write(
                "CREATE TRIGGER reject_setting BEFORE INSERT ON user_settings
            WHEN NEW.key = 'theme' BEGIN SELECT RAISE(ABORT, 'blocked'); END",
                [],
            )
            .unwrap();
        for settings in [
            json!({"active_mirror":"http://evil.local"}),
            json!({"theme":"dark"}),
        ] {
            let payload = json!({
                "version":1, "favorites":["owner/app"], "watched":["owner/app"], "settings":settings,
                "custom_apps":[{"id":"owner/app","item":item("app", "test")}]
            });
            assert!(import_user_data(&target, payload.to_string()).is_err());
            let db = target.db().unwrap();
            assert!(db.get_favorites().unwrap().is_empty());
            assert!(db.get_watched_apps().unwrap().is_empty());
            assert!(db.list_custom_apps(true).unwrap().is_empty());
        }
    }
}

mod catalog_backups {
    use super::*;
    use crate::services::{get_settings, import_user_data, save_setting_inner};
    use crate::{db::Database, events::CoreEvent, github::CatalogService, AppState};
    use serde_json::json;

    fn state() -> AppState {
        AppState::test_with(
            Database::open_in_memory().unwrap(),
            CatalogService::new_empty(),
        )
    }

    #[test]
    fn legacy_import_exports_only_the_ordered_list_and_new_key_wins_even_when_empty() {
        let source = state();
        let mut events = source.events.subscribe();
        let old =
            json!({"version":1, "settings":{"catalog_source_url":" https://z.test/index.json "}});
        let result = import_user_data(&source, old.to_string()).unwrap();
        assert_eq!(result.settings_applied, 1);
        assert!(matches!(events.try_recv(), Ok(CoreEvent::CatalogSynced)));
        assert_eq!(
            get_settings(&source).unwrap()[CATALOG_SOURCES],
            r#"["https://z.test/index.json"]"#
        );
        assert!(source
            .db()
            .unwrap()
            .get_setting(LEGACY_CATALOG_SOURCE)
            .unwrap()
            .is_none());

        let extras = r#"["https://z.test/index.json","local.json"]"#;
        save_setting_inner(&source, CATALOG_SOURCES, extras).unwrap();
        let raw = build_user_data_backup(&source.db().unwrap()).unwrap();
        let backup: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(backup["settings"][CATALOG_SOURCES], extras);
        assert!(backup["settings"].get(LEGACY_CATALOG_SOURCE).is_none());
        let target = state();
        import_user_data(&target, raw).unwrap();
        assert_eq!(get_settings(&target).unwrap()[CATALOG_SOURCES], extras);

        let official = crate::config::CatalogConfig::default().default_source_url;
        for ignored in ["", &official] {
            let old = json!({"version":1, "settings":{"catalog_source_url":ignored}});
            import_user_data(&target, old.to_string()).unwrap();
            assert_eq!(get_settings(&target).unwrap()[CATALOG_SOURCES], extras);
        }
        let both = json!({"version":1, "settings":{"catalog_source_url":"old.json","catalog_source_urls":"[]"}});
        import_user_data(&target, both.to_string()).unwrap();
        assert_eq!(get_settings(&target).unwrap()[CATALOG_SOURCES], "[]");
    }

    #[test]
    fn failed_commit_never_publishes_the_staged_catalog() {
        let state = state();
        state
            .catalog
            .set_collected_items(vec![super::draft_restore::item("sentinel", "local")]);
        let mut events = state.events.subscribe();
        state
            .db()
            .unwrap()
            .conn()
            .execute_batch(
                "PRAGMA foreign_keys=ON;
             CREATE TABLE parent(id INTEGER PRIMARY KEY);
             CREATE TABLE pending(id INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);
             CREATE TRIGGER fail_commit AFTER INSERT ON user_settings
             WHEN NEW.key = 'catalog_source_urls' BEGIN INSERT INTO pending VALUES (1); END;",
            )
            .unwrap();
        let backup = json!({"version":1,"settings":{"catalog_source_urls":"[]"}});
        let err = import_user_data(&state, backup.to_string()).unwrap_err();
        assert!(err.to_string().contains("FOREIGN KEY"));
        assert!(state.catalog.get_catalog_item("owner/sentinel").is_some());
        assert!(save_setting_inner(&state, CATALOG_SOURCES, "[]").is_err());
        assert!(state.catalog.get_catalog_item("owner/sentinel").is_some());
        assert!(state
            .db()
            .unwrap()
            .get_setting(CATALOG_SOURCES)
            .unwrap()
            .is_none());
        assert!(events.try_recv().is_err());
        state
            .db()
            .unwrap()
            .exec_write("DROP TRIGGER fail_commit", [])
            .unwrap();
        import_user_data(&state, backup.to_string()).unwrap();
        assert!(state.catalog.get_catalog_item("owner/sentinel").is_none());
        assert!(matches!(events.try_recv(), Ok(CoreEvent::CatalogSynced)));
    }

    #[test]
    fn rejected_import_or_reconciliation_rolls_back_settings_and_emits_nothing() {
        let state = state();
        let saved = r#"["keep.json"]"#;
        save_setting_inner(&state, CATALOG_SOURCES, saved).unwrap();
        let mut events = state.events.subscribe();
        for invalid in [
            json!(null),
            json!([]),
            json!(false),
            json!(""),
            json!("{}"),
            json!(r#"["a.json","a.json"]"#),
            json!(r#"["file://host/share/data"]"#),
            json!(r#"["https://user:password@example.org/"]"#),
        ] {
            let backup = json!({"version":1, "favorites":["a/b"], "settings":{
                "theme":"light", "catalog_source_urls":invalid, "catalog_source_url":"old.json"
            }});
            assert!(import_user_data(&state, backup.to_string()).is_err());
        }
        state
            .db()
            .unwrap()
            .exec_write(
                "CREATE TRIGGER fail_reconcile BEFORE INSERT ON user_settings
             WHEN NEW.key = 'catalog_sources_revision' BEGIN SELECT RAISE(ABORT, 'failed'); END",
                [],
            )
            .unwrap();
        let backup = json!({"version":1,"favorites":["a/b"],"settings":{
            "active_mirror":"ghproxy","theme":"light","catalog_source_urls":"[]"
        }});
        assert!(import_user_data(&state, backup.to_string()).is_err());
        assert!(save_setting_inner(&state, CATALOG_SOURCES, "[]").is_err());
        assert_eq!(get_settings(&state).unwrap()[CATALOG_SOURCES], saved);
        assert!(state
            .mirror
            .lock()
            .unwrap()
            .active_mirror_prefix()
            .is_none());
        assert!(events.try_recv().is_err());
        let db = state.db().unwrap();
        assert!(db.get_favorites().unwrap().is_empty());
        assert!(db.get_setting("theme").unwrap().is_none());
        assert!(db.get_setting("active_mirror").unwrap().is_none());
    }
}
