use std::path::Path;
use yezi_core::db::UI_PREF_PLATFORM_FILTER;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

#[tokio::test]
async fn tauri_v0_2_4_database_fixture_opens_cleanly_and_preserves_all_domain_data() {
    let fixture_db =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tauri_v0_2_4_sanitized.db");
    assert!(
        fixture_db.is_file(),
        "missing Tauri fixture DB at {}",
        fixture_db.display()
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let target_db = tmp.path().join("yezi.db");
    std::fs::copy(&fixture_db, &target_db).expect("copy fixture yezi.db");

    let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
    opts.data_dir = Some(tmp.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;

    let rt = CoreRuntime::bootstrap(opts).expect("bootstrap CoreRuntime on Tauri DB");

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

    // 5. Settings
    let settings = rt.settings().get_settings().expect("get_settings");
    assert_eq!(
        settings.get("active_mirror").map(String::as_str),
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

    // 8. GPUI ui_prefs table is idempotently initialized and writable without breaking Tauri tables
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
}
