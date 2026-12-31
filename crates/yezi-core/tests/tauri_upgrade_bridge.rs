#![cfg(yezi_desktop)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use yezi_core::config::{AppConfig, ProjectConfig};
use yezi_core::db::UI_PREF_PLATFORM_FILTER;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

/// Tauri v0.2.4 (`3ce119d`) schema version; unified v11 converges v9, v10-main (`install_scope`), and v10-gpui (`ui_prefs`).
const TAURI_V0_2_4_USER_VERSION: i64 = 9;
const GPUI_USER_VERSION: i64 = 19;

fn fixture_db() -> PathBuf {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tauri_v0_2_4_sanitized.db");
    assert!(
        path.is_file(),
        "missing Tauri fixture DB at {}",
        path.display()
    );
    path
}

fn user_version(db: &Path) -> i64 {
    let conn = rusqlite::Connection::open(db).expect("open db");
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("read user_version")
}

fn table_exists(db: &Path, table: &str) -> bool {
    let conn = rusqlite::Connection::open(db).expect("open db");
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get::<_, i64>(0),
    )
    .expect("query sqlite_master")
        > 0
}

fn column_exists(db: &Path, table: &str, column: &str) -> bool {
    let conn = rusqlite::Connection::open(db).expect("open db");
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("prepare table_info");
    let names: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .expect("table_info rows")
        .collect::<Result<_, _>>()
        .expect("collect columns");
    names.iter().any(|n| n == column)
}

fn row_count(db: &Path, table: &str) -> i64 {
    let conn = rusqlite::Connection::open(db).expect("open db");
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .expect("count rows")
}

/// Copy the fixture into `data_dir/yezi.db`, asserting it is a genuine v0.2.4 (v9) database.
fn stage_fixture(data_dir: &Path) -> PathBuf {
    std::fs::create_dir_all(data_dir).expect("create data dir");
    let target_db = data_dir.join("yezi.db");
    std::fs::copy(fixture_db(), &target_db).expect("copy fixture yezi.db");

    assert_eq!(user_version(&target_db), TAURI_V0_2_4_USER_VERSION);
    assert!(!table_exists(&target_db, "ui_prefs"));
    assert!(!column_exists(
        &target_db,
        "installed_apps",
        "install_scope"
    ));
    // Sanitized paths are ".". Stage actual entries for the inventory probe.
    let conn = rusqlite::Connection::open(&target_db).unwrap();
    for name in ["LocalSend", "RustDesk"] {
        let exe = data_dir.join(format!("{name}.exe"));
        std::fs::write(&exe, b"fixture").unwrap();
        let rows = conn
            .execute(
                "UPDATE installed_apps SET install_path=?1 WHERE app_name=?2 AND install_path='.'",
                rusqlite::params![exe.to_str().unwrap(), name],
            )
            .unwrap();
        assert_eq!(rows, 1);
    }
    target_db
}

fn bootstrap(data_dir: &Path) -> Arc<CoreRuntime> {
    let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
    opts.data_dir = Some(data_dir.to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    CoreRuntime::bootstrap(opts).expect("bootstrap CoreRuntime on Tauri DB")
}

async fn assert_domain_data_preserved(rt: &CoreRuntime, db: &Path) {
    assert!(table_exists(db, "installer_evidence"));
    assert!(table_exists(db, "installation_instances"));
    assert!(table_exists(db, "uninstall_history"));
    assert!(rt
        .installer()
        .uninstall_history_page(0, 1)
        .unwrap()
        .is_empty());
    // 1. Installed apps
    let installed = rt
        .installer()
        .get_installed_apps()
        .await
        .expect("get_installed_apps");
    assert_eq!(installed.len(), 2);
    assert!(installed
        .iter()
        .any(|a| a.app_id == "localsend/localsend" && a.version == "1.15.0"));
    assert!(installed
        .iter()
        .any(|a| a.app_id == "rustdesk/rustdesk" && a.version == "1.3.0"));

    // 2. Favorites (cataloged + uncataloged)
    let favorites = rt
        .social()
        .get_favorite_entries()
        .expect("get_favorite_entries");
    assert_eq!(favorites.len(), 2);
    assert!(favorites
        .iter()
        .any(|f| f.app_id == "localsend/localsend" && f.is_cataloged));
    assert!(favorites
        .iter()
        .any(|f| f.app_id == "acme/uncataloged-tool" && !f.is_cataloged));

    // 3. Watched apps & notifications
    let watched = rt.social().get_watched_apps().expect("get_watched_apps");
    assert_eq!(watched.len(), 1);
    assert_eq!(watched[0].app_id, "astral-sh/uv");
    assert_eq!(watched[0].last_notified_version.as_deref(), Some("0.5.0"));
    let watch_notifs = rt
        .social()
        .get_watch_notifications()
        .expect("get_watch_notifications");
    assert_eq!(watch_notifs.len(), 1);

    // 4. Custom apps (draft / collected / submitted)
    let custom = rt
        .custom()
        .list_custom_apps(true)
        .expect("list_custom_apps");
    assert_eq!(custom.len(), 3);
    assert!(custom
        .iter()
        .any(|c| c.id == "acme/draft-app" && c.status == "draft"));
    assert!(custom
        .iter()
        .any(|c| c.id == "acme/local-app" && c.status == "collected"));
    assert!(custom.iter().any(|c| {
        c.id == "acme/submitted-app"
            && c.status == "submitted"
            && c.pr_url.as_deref() == Some("https://github.com/superMC5657/yezi-catalog/issues/999")
    }));

    // 5. Settings (user value wins over the v0.2.4 seeded default of 60)
    let settings = rt.settings().get_settings().expect("get_settings");
    assert_eq!(
        settings.get("active_mirror").map(String::as_str),
        Some("direct")
    );
    assert_eq!(
        rt.state
            .db()
            .unwrap()
            .get_setting("active_mirror")
            .unwrap()
            .as_deref(),
        Some("gh-proxy")
    );
    assert_eq!(settings.get("theme").map(String::as_str), Some("dark"));
    assert_eq!(settings.get("language").map(String::as_str), Some("zh-CN"));
    assert_eq!(
        settings.get("detail_cache_ttl_minutes").map(String::as_str),
        Some("120")
    );

    // 6. OAuth session (token + user snapshot)
    let oauth_user = rt
        .oauth()
        .get_oauth_user()
        .await
        .expect("get_oauth_user")
        .expect("expected persisted OAuthUser");
    assert_eq!(oauth_user.login, "fixture-user");
    assert!(oauth_user.has_list_scope);
    assert!(oauth_user.has_org_scope);
    assert!(!oauth_user.is_expired);

    // 7. Update rules (skip / frozen / hidden)
    let rules = rt.updates().get_update_rules().expect("get_update_rules");
    assert_eq!(rules.len(), 3);
    assert!(rules.iter().any(
        |r| r.app_id == "localsend/localsend" && r.skipped_version.as_deref() == Some("1.15.1")
    ));
    assert!(rules
        .iter()
        .any(|r| r.app_id == "rustdesk/rustdesk" && r.is_frozen));
    assert!(rules
        .iter()
        .any(|r| r.app_id == "acme/hidden-app" && r.is_hidden));

    // 8. Search & view history
    let searches = rt
        .social()
        .get_search_history()
        .expect("get_search_history");
    assert_eq!(searches.len(), 2);
    assert!(searches.iter().any(|q| q == "localsend"));
    assert!(searches.iter().any(|q| q == "rustdesk"));
    assert_eq!(row_count(db, "view_history"), 2);
    // A v9 aggregate has no reliable provenance. Replace the cache, not the user's data.
    let bundled: Vec<yezi_model::CatalogItem> =
        serde_json::from_str(yezi_core::config::embedded_catalog_json()).expect("seed catalog");
    let sources = rt.state.db().unwrap().catalog_app_sources().unwrap();
    let official = ProjectConfig::default().catalog.default_source_url;
    assert_eq!(sources.len(), bundled.len());
    for item in bundled {
        assert_eq!(
            sources.get(&item.id).and_then(Option::as_ref),
            Some(&official)
        );
    }
    assert_eq!(
        settings.get("catalog_source_urls").map(String::as_str),
        Some("[]")
    );
    assert!(!settings.contains_key("catalog_source_url"));

    // 9. Upgrade preserves both GPUI `ui_prefs` and `installed_apps.install_scope` and adds the v14 projections and `released_at`.
    assert_eq!(user_version(db), GPUI_USER_VERSION);
    assert!(column_exists(db, "update_results", "release_target_json"));
    assert!(column_exists(db, "custom_apps", "platforms_inferred"));
    assert!(table_exists(db, "ui_prefs"));
    assert!(table_exists(db, "launchpad_feed_baselines"));
    assert!(column_exists(db, "app_details", "summary_platforms_json"));
    assert!(column_exists(db, "catalog_apps", "released_at"));
    assert!(column_exists(
        db,
        "catalog_source_snapshots",
        "conditional_ready"
    ));
    assert!(column_exists(db, "installed_apps", "install_scope"));
    rt.settings()
        .ui_prefs_set(UI_PREF_PLATFORM_FILTER, r#"["windows"]"#)
        .expect("ui_prefs_set");
    assert_eq!(
        rt.settings()
            .ui_prefs_get(UI_PREF_PLATFORM_FILTER)
            .expect("ui_prefs_get")
            .as_deref(),
        Some(r#"["windows"]"#)
    );
    {
        let mut app = installed
            .iter()
            .find(|a| a.app_id == "localsend/localsend")
            .cloned()
            .expect("localsend installed");
        app.install_scope = Some(yezi_core::models::InstallScope::SystemInstaller);
        let conn = rt.state.db().expect("db lock");
        conn.save_installed_app(&app).expect("save install_scope");
    }
    let reloaded = rt
        .installer()
        .get_installed_apps()
        .await
        .expect("reload installed");
    assert_eq!(
        reloaded
            .iter()
            .find(|a| a.app_id == "localsend/localsend")
            .and_then(|a| a.install_scope),
        Some(yezi_core::models::InstallScope::SystemInstaller)
    );
}

#[tokio::test]
async fn tauri_v0_2_4_database_migrates_v9_to_v11_and_preserves_all_domain_data() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db = stage_fixture(tmp.path());

    let rt = bootstrap(tmp.path());
    assert_domain_data_preserved(&rt, &db).await;
}

#[tokio::test]
async fn tauri_v10_main_database_migrates_to_v11_preserving_install_scope_and_creating_ui_prefs() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db = stage_fixture(tmp.path());
    {
        let conn = rusqlite::Connection::open(&db).expect("open v10-main");
        conn.execute_batch(
            r#"
            ALTER TABLE installed_apps ADD COLUMN install_scope TEXT NOT NULL DEFAULT '';
            UPDATE installed_apps SET install_scope = 'external_inplace' WHERE app_id = 'rustdesk/rustdesk';
            PRAGMA user_version = 10;
            "#,
        )
        .expect("prepare v10-main");
    }
    assert_eq!(user_version(&db), 10);
    assert!(column_exists(&db, "installed_apps", "install_scope"));
    assert!(!table_exists(&db, "ui_prefs"));

    let rt = bootstrap(tmp.path());
    let apps = rt
        .installer()
        .get_installed_apps()
        .await
        .expect("get_installed_apps");
    assert_eq!(
        apps.iter()
            .find(|a| a.app_id == "rustdesk/rustdesk")
            .and_then(|a| a.install_scope),
        Some(yezi_core::models::InstallScope::ExternalInplace)
    );
    assert_domain_data_preserved(&rt, &db).await;
}

#[tokio::test]
async fn gpui_preview_v10_database_migrates_to_v11_preserving_ui_prefs_and_adding_install_scope() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db = stage_fixture(tmp.path());
    {
        let conn = rusqlite::Connection::open(&db).expect("open v10-gpui");
        conn.execute_batch(
            r#"
            CREATE TABLE ui_prefs (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO ui_prefs (key, value, updated_at) VALUES ('ui.preview.flag', 'yes', 42);
            PRAGMA user_version = 10;
            "#,
        )
        .expect("prepare v10-gpui");
    }
    assert_eq!(user_version(&db), 10);
    assert!(table_exists(&db, "ui_prefs"));
    assert!(!column_exists(&db, "installed_apps", "install_scope"));

    let rt = bootstrap(tmp.path());
    assert_eq!(
        rt.settings()
            .ui_prefs_get("ui.preview.flag")
            .expect("read preserved pref")
            .as_deref(),
        Some("yes")
    );
    assert_domain_data_preserved(&rt, &db).await;
}

/// Parse the bundled defaults as if compiled for the given channel.
fn project_config_for_channel(channel: yezi_core::ReleaseChannel) -> ProjectConfig {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/yezi.toml");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    let mut cfg: ProjectConfig =
        toml::from_str(&raw).unwrap_or_else(|err| panic!("parse {}: {err}", path.display()));
    cfg.app.channel = channel;
    cfg
}

#[tokio::test]
async fn stable_channel_reuses_tauri_data_dir_and_stable_manifests_while_preview_stays_isolated() {
    let stable = project_config_for_channel(yezi_core::ReleaseChannel::Stable);
    let preview = project_config_for_channel(yezi_core::ReleaseChannel::Preview);

    // Stable resolves the exact Tauri v0.2.4 data directory name; preview never touches it.
    assert_eq!(stable.app.effective_identifier(), "com.yezi.app");
    assert_eq!(preview.app.effective_identifier(), "com.yezi.app.preview");
    assert!(stable.app.is_stable());
    assert!(!preview.app.is_stable());

    // Stable pulls `latest*.json` from the GitHub "latest" release; preview manifests live on a
    // fixed tag because `/releases/latest/` never resolves prereleases.
    let stable_eps = stable.updater.endpoints_for_channel(&stable.app);
    assert_eq!(stable_eps, stable.updater.endpoints_stable.as_slice());
    assert!(stable_eps
        .iter()
        .all(|u| u.contains("/releases/latest/download/latest")));
    assert!(stable_eps.iter().all(|u| !u.contains("latest-preview")));
    let preview_eps = preview.updater.endpoints_for_channel(&preview.app);
    assert_eq!(preview_eps, preview.updater.endpoints_preview.as_slice());
    assert!(!preview_eps.is_empty());
    assert!(preview_eps.iter().all(|u| u
        .contains("/releases/download/gpui-preview-latest/latest-preview")
        && !u.contains("/releases/latest/")));

    // Compiled defaults agree with the bundled config/yezi.toml.
    let defaults = AppConfig {
        identifier: "com.yezi.app".to_string(),
        channel: yezi_core::ReleaseChannel::Stable,
    };
    assert_eq!(
        defaults.effective_identifier(),
        stable.app.effective_identifier()
    );
    assert_eq!(
        ProjectConfig::default().updater.endpoints_preview,
        preview.updater.endpoints_preview
    );

    // Bootstrapping on the stable data directory upgrades the Tauri database in place.
    let tmp = tempfile::tempdir().expect("tempdir");
    let stable_dir = tmp.path().join(stable.app.effective_identifier());
    let preview_dir = tmp.path().join(preview.app.effective_identifier());
    let db = stage_fixture(&stable_dir);

    let rt = bootstrap(&stable_dir);
    assert_domain_data_preserved(&rt, &db).await;
    assert!(
        !preview_dir.exists(),
        "stable bootstrap must not create the preview data dir"
    );
}

#[test]
fn integration_tests_isolate_host_external_config() {
    assert_eq!(yezi_core::config::config_source_summary(), "embedded");
}
