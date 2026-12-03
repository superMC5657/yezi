use super::*;
use crate::models::{AppCore, AppDetail};

pub mod fixtures {
    use crate::db::Database;
    use crate::models::{InstalledApp, VersionSource};

    pub fn test_db() -> Database {
        Database::open_in_memory().unwrap()
    }

    pub fn sample_app() -> InstalledApp {
        InstalledApp {
            app_id: "rustdesk".to_string(),
            app_name: "RustDesk".to_string(),
            version: "v1.2.6".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1700000000,
            install_method: "msi".to_string(),
            install_path: "C:\\Program Files\\RustDesk".to_string(),
            asset_name: "rustdesk-1.2.6.msi".to_string(),
            asset_sha256: "abcdef1234567890".to_string(),
            uninstall_command: Some("msiexec /x".to_string()),
            icon: None,
            icon_bg: None,
        }
    }
}

#[test]
fn test_installed_apps_crud() {
    let db = fixtures::test_db();
    let app = fixtures::sample_app();

    db.save_installed_app(&app).unwrap();
    let apps = db.get_installed_apps().unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].app_id, "rustdesk");

    let removed = db.remove_installed_app("rustdesk").unwrap();
    assert!(removed);
    let apps_after = db.get_installed_apps().unwrap();
    assert_eq!(apps_after.len(), 0);
}

#[test]
fn test_installed_apps_persists_version_source_and_migrates_legacy_table() {
    use crate::models::VersionSource;

    let db = fixtures::test_db();
    let mut app = fixtures::sample_app();
    app.version_source = VersionSource::Probed;
    db.save_installed_app(&app).unwrap();
    assert_eq!(
        db.get_installed_app("rustdesk")
            .unwrap()
            .unwrap()
            .version_source,
        VersionSource::Probed
    );

    // 模拟旧库无 version_source 列时调用 init_schema 补列并默认 'auto'
    let raw = rusqlite::Connection::open_in_memory().unwrap();
    raw.execute_batch(
        r#"
        CREATE TABLE installed_apps (
            app_id TEXT PRIMARY KEY,
            app_name TEXT NOT NULL,
            version TEXT NOT NULL,
            installed_at INTEGER NOT NULL,
            install_method TEXT NOT NULL,
            install_path TEXT NOT NULL,
            asset_name TEXT NOT NULL,
            asset_sha256 TEXT NOT NULL,
            uninstall_command TEXT
        );
        INSERT INTO installed_apps VALUES ('a/b', 'B', '1.0', 1, 'system_import', 'C:\b.exe', 'system_detected', 'system_verified', NULL);
        "#,
    )
    .unwrap();
    let migrated = Database { conn: raw };
    migrated.init_schema().unwrap();
    let row = migrated.get_installed_app("a/b").unwrap().unwrap();
    assert_eq!(row.version_source, VersionSource::Auto);
}

#[test]
fn test_etag_cache() {
    let db = fixtures::test_db();
    let ep = "https://api.github.com/repos/rustdesk/rustdesk/releases/latest";
    db.save_etag(ep, "W/\"123456\"", "{\"tag_name\":\"v1.2.6\"}", 1700000000)
        .unwrap();

    let etag = db.get_etag(ep).unwrap();
    assert_eq!(etag, Some("W/\"123456\"".to_string()));

    let payload = db.get_cached_payload(ep).unwrap();
    assert!(payload.is_some());

    // 测试更新 ETag
    db.save_etag(ep, "W/\"654321\"", "{\"tag_name\":\"v1.2.7\"}", 1700000100)
        .unwrap();
    assert_eq!(db.get_etag(ep).unwrap(), Some("W/\"654321\"".to_string()));
}

#[test]
fn test_settings_and_favorites() {
    let db = fixtures::test_db();
    db.set_setting("theme", "dark").unwrap();
    assert_eq!(db.get_setting("theme").unwrap(), Some("dark".to_string()));

    let fav_added = db.toggle_favorite("rustdesk", true).unwrap();
    assert!(fav_added);
    assert_eq!(db.get_favorites().unwrap(), vec!["rustdesk".to_string()]);
    let entries = db.get_favorite_entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].app_id, "rustdesk");
    assert!(entries[0].is_cataloged);

    // 回填写点仅更新标记，不碰时间戳/行身份
    db.set_favorite_cataloged("rustdesk", false).unwrap();
    let entries = db.get_favorite_entries().unwrap();
    assert!(!entries[0].is_cataloged);
    assert_eq!(db.get_favorites().unwrap(), vec!["rustdesk".to_string()]);

    let fav_removed = db.toggle_favorite("rustdesk", true).unwrap();
    assert!(!fav_removed);
    assert_eq!(db.get_favorites().unwrap().len(), 0);
}

#[test]
fn test_update_rules_crud() {
    let db = fixtures::test_db();

    // 1. 初始状态：无规则
    assert!(db.get_rule("rustdesk").unwrap().is_none());
    assert_eq!(db.get_all_rules().unwrap().len(), 0);

    // 2. 设置跳过版本
    db.set_skip_version("rustdesk", Some("v1.3.0")).unwrap();
    let rule = db.get_rule("rustdesk").unwrap().expect("rule exists");
    assert_eq!(rule.app_id, "rustdesk");
    assert_eq!(rule.skipped_version.as_deref(), Some("v1.3.0"));
    assert!(!rule.is_frozen);
    assert!(!rule.is_hidden);

    // 3. 锁定版本（锁定包含跳过，跳过版本被清掉）
    db.set_frozen_status("rustdesk", true).unwrap();
    let rule = db.get_rule("rustdesk").unwrap().unwrap();
    assert!(rule.is_frozen);
    assert_eq!(rule.skipped_version, None);

    // 4. 隐藏状态
    db.set_hidden_status("rustdesk", true).unwrap();
    let rule = db.get_rule("rustdesk").unwrap().unwrap();
    assert!(rule.is_hidden);

    // 5. 添加第二款应用的规则
    db.set_skip_version("localsend", Some("v1.14.1")).unwrap();
    let all = db.get_all_rules().unwrap();
    assert_eq!(all.len(), 2);

    // 6. 解锁（仍隐藏）
    db.set_frozen_status("rustdesk", false).unwrap();
    let rule = db.get_rule("rustdesk").unwrap().unwrap();
    assert!(!rule.is_frozen);
    assert!(rule.is_hidden);

    // 7. 取消隐藏后不再有任何策略，规则被删除
    db.set_hidden_status("rustdesk", false).unwrap();
    assert!(db.get_rule("rustdesk").unwrap().is_none());
    assert_eq!(db.get_all_rules().unwrap().len(), 1);
}

#[test]
fn test_update_rule_pruned_once_every_policy_is_revoked() {
    let db = fixtures::test_db();

    db.set_frozen_status("obsproject/obs-studio", true).unwrap();
    db.set_hidden_status("obsproject/obs-studio", true).unwrap();
    db.set_frozen_status("obsproject/obs-studio", false)
        .unwrap();
    assert!(db.get_rule("obsproject/obs-studio").unwrap().is_some());

    db.set_hidden_status("obsproject/obs-studio", false)
        .unwrap();
    assert!(db.get_rule("obsproject/obs-studio").unwrap().is_none());

    db.set_skip_version("wezterm/wezterm", Some("v1.0.0"))
        .unwrap();
    db.set_skip_version("wezterm/wezterm", None).unwrap();
    assert!(db.get_rule("wezterm/wezterm").unwrap().is_none());

    // 撤销一条从未存在的策略也不会留下空行
    db.set_frozen_status("neovim/neovim", false).unwrap();
    assert!(db.get_all_rules().unwrap().is_empty());
}

#[test]
fn test_frozen_rule_supersedes_skip_version() {
    let db = fixtures::test_db();

    db.set_skip_version("yetone/magpie", Some("v0.1.4000"))
        .unwrap();
    db.set_frozen_status("yetone/magpie", true).unwrap();
    let rule = db.get_rule("yetone/magpie").unwrap().unwrap();
    assert!(rule.is_frozen);
    assert_eq!(rule.skipped_version, None, "锁定清掉跳过版本");

    db.set_skip_version("yetone/magpie", Some("v0.1.5000"))
        .unwrap();
    let rule = db.get_rule("yetone/magpie").unwrap().unwrap();
    assert_eq!(rule.skipped_version, None, "已锁定时跳过版本写入被忽略");

    db.set_frozen_status("yetone/magpie", false).unwrap();
    assert!(
        db.get_rule("yetone/magpie").unwrap().is_none(),
        "解锁后无策略即删除"
    );
}

#[test]
fn test_get_all_rules_skips_legacy_empty_rows() {
    let db = fixtures::test_db();
    db.conn
        .execute(
            "INSERT INTO update_rules (app_id, skipped_version, is_frozen, is_hidden, updated_at) VALUES ('obsproject/obs-studio', NULL, 0, 0, 1)",
            [],
        )
        .unwrap();
    db.set_frozen_status("zai-org/zcode", true).unwrap();

    let all = db.get_all_rules().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].app_id, "zai-org/zcode");
}

#[test]
fn test_search_and_view_history_crud() {
    let db = fixtures::test_db();

    // 1. 搜索历史
    db.record_search_query("rustdesk").unwrap();
    db.record_search_query("localsend").unwrap();
    db.record_search_query("rustdesk").unwrap(); // 插入或更新（应当移至顶部）

    let queries = db.get_search_history().unwrap();
    assert_eq!(queries.len(), 2);
    assert_eq!(queries[0], "rustdesk");
    assert_eq!(queries[1], "localsend");

    db.remove_search_query("localsend").unwrap();
    let queries_after = db.get_search_history().unwrap();
    assert_eq!(queries_after.len(), 1);
    assert_eq!(queries_after[0], "rustdesk");

    db.clear_search_history().unwrap();
    assert!(db.get_search_history().unwrap().is_empty());

    // 2. 浏览历史：30s 防抖 + 不去重事件流水 + 展示列表去重排序
    let base_ts = 1_700_000_000i64;
    assert!(db.record_app_view_at("rustdesk", base_ts).unwrap());
    assert!(db.record_app_view_at("vlc", base_ts + 1).unwrap());
    // 30s 窗口内重复打开同一应用：防抖跳过，不写入新行
    assert!(!db.record_app_view_at("rustdesk", base_ts + 20).unwrap());
    // 超过 30s 再次打开：追加新行（不去重），且最近浏览展示列表去重并置顶
    assert!(db.record_app_view_at("rustdesk", base_ts + 31).unwrap());

    let raw_count: i64 = db
        .query_scalar_opt(
            "SELECT COUNT(*) FROM view_history WHERE app_id = 'rustdesk'",
            [],
        )
        .unwrap()
        .unwrap_or(0);
    assert_eq!(raw_count, 2, "超过 30s 的重复浏览应追加流水行而非覆盖");

    let entries = db.get_recently_viewed_entries(30).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0], ("rustdesk".to_string(), base_ts + 31));
    assert_eq!(entries[1], ("vlc".to_string(), base_ts + 1));

    let app_ids = db.get_recently_viewed_app_ids().unwrap();
    assert_eq!(app_ids, vec!["rustdesk", "vlc"]);
}

#[test]
fn test_host_rate_limit_and_token_read() {
    let db = fixtures::test_db();

    assert!(db.get_host_token("github.com").unwrap().is_none());

    db.conn
        .execute(
            "INSERT INTO host_tokens (host, token, updated_at) VALUES (?1, ?2, 1)",
            rusqlite::params!["github.com", "gh_token_456"],
        )
        .unwrap();
    assert_eq!(
        db.get_host_token("github.com").unwrap().as_deref(),
        Some("gh_token_456")
    );

    db.update_host_rate_limit("github.com", Some(4990), Some(5000), Some(1700000000))
        .unwrap();
    let (rem, lim, tok): (Option<u32>, Option<u32>, String) = db
        .conn
        .query_row(
            "SELECT rate_limit_remaining, rate_limit_limit, token FROM host_tokens WHERE host = 'github.com'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(rem, Some(4990));
    assert_eq!(lim, Some(5000));
    assert_eq!(tok, "gh_token_456");

    // 无前置令牌的匿名/公开主机仅写入速率记录
    db.update_host_rate_limit("gitea.com", Some(55), Some(60), Some(1700000100))
        .unwrap();
    assert!(db.get_host_token("gitea.com").unwrap().is_none());
}

#[test]
fn test_app_details_cache_crud() {
    let db = fixtures::test_db();
    db.clear_app_details().unwrap();

    // 1. 初始状态：为空
    assert!(db.get_app_detail("rustdesk", None).unwrap().is_none());
    assert!(db
        .get_app_detail("github.com/rustdesk/rustdesk", None)
        .unwrap()
        .is_none());

    // 2. 保存详情缓存
    let detail = AppDetail {
        core: AppCore {
            id: "rustdesk".to_string(),
            name: "RustDesk".to_string(),
            description_en: Some("Remote desktop software".to_string()),
            owner: "rustdesk".to_string(),
            repo: "rustdesk".to_string(),
            icon: "https://github.com/rustdesk.png".to_string(),
            icon_bg: "linear-gradient(135deg, #f97316, #ea580c)".to_string(),
            description: "远程桌面软件".to_string(),
            stars: 70000,
            forks: 9000,
            license: "AGPL-3.0".to_string(),
            latest_version: "v1.3.1".to_string(),
            is_verified: true,
            category: "system".to_string(),
            category_name: "系统实用".to_string(),
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: None,
            platforms: vec!["windows".to_string()],
            is_cataloged: None,
            source: None,
            status: None,
            added_at: None,
            alternatives: Vec::new(),
        },
        changelog: "修复已知问题".to_string(),
        readme_markdown: "# RustDesk".to_string(),
        readme_variants: None,
        releases: vec![],
        cached_at: None,
        is_stale: None,
        is_private: false,
    };

    db.save_app_detail("rustdesk/rustdesk", &detail).unwrap();

    // 3. 在 TTL 有效期内通过规范化 ID 命中缓存
    let cached_by_id = db
        .get_app_detail("rustdesk/rustdesk", Some(1800))
        .unwrap()
        .expect("hit by id");
    assert_eq!(cached_by_id.core.name, "RustDesk");
    assert_eq!(
        cached_by_id.core.description_en.as_deref(),
        Some("Remote desktop software")
    );
    assert_eq!(cached_by_id.core.latest_version, "v1.3.1");
    assert!(cached_by_id.cached_at.is_some());

    // 非 canonical 形态一律不命中
    assert!(db.get_app_detail("rustdesk", Some(1800)).unwrap().is_none());
    assert!(db
        .get_app_detail("github.com/rustdesk/rustdesk", Some(1800))
        .unwrap()
        .is_none());

    // 5. 测试 TTL 过期机制
    // 使用 ttl = 0 表示已过期 / 必须重新验证
    assert!(db
        .get_app_detail("rustdesk/rustdesk", Some(0))
        .unwrap()
        .is_none());
    // 不传 TTL 时返回已存储副本
    let fallback = db
        .get_app_detail("rustdesk/rustdesk", None)
        .unwrap()
        .expect("fallback hit");
    assert_eq!(fallback.core.name, "RustDesk");

    // 6. 测试 touch_app_detail 刷新缓存时间
    let fresh_now = now_secs() + 100;
    db.touch_app_detail("rustdesk/rustdesk", fresh_now).unwrap();
    let touched = db
        .get_app_detail("rustdesk/rustdesk", Some(1800))
        .unwrap()
        .expect("touched hit");
    assert_eq!(touched.cached_at, Some(fresh_now));

    // 7. 更新缓存
    let mut updated_detail = detail.clone();
    updated_detail.core.latest_version = "v1.3.2".to_string();
    db.save_app_detail("rustdesk/rustdesk", &updated_detail)
        .unwrap();
    let cached_updated = db
        .get_app_detail("rustdesk/rustdesk", Some(1800))
        .unwrap()
        .unwrap();
    assert_eq!(cached_updated.core.latest_version, "v1.3.2");

    // 8. 清除缓存
    db.clear_app_details().unwrap();
    assert!(db
        .get_app_detail("rustdesk/rustdesk", None)
        .unwrap()
        .is_none());
}

#[test]
fn test_detail_cache_ttl_config_baseline() {
    let db = fixtures::test_db();
    // 1. 未设置数据库配置时，返回 config.toml 基线配置
    assert_eq!(
        db.get_detail_cache_ttl_minutes(),
        crate::config::get_project_config().cache.detail_ttl_minutes
    );

    // 2. 存在数据库配置时，返回规范化后的设置值
    db.set_setting("detail_cache_ttl_minutes", "60").unwrap();
    assert_eq!(db.get_detail_cache_ttl_minutes(), 60);
}

#[test]
fn test_strict_errors_defaults_to_config_baseline() {
    let db = fixtures::test_db();
    assert_eq!(
        db.is_strict_errors(),
        crate::config::get_project_config().runtime.strict_errors
    );
}

#[test]
fn test_strict_errors_strict_mode_fails_fast() {
    let db = fixtures::test_db();
    db.set_setting("strict_errors", "true").unwrap();
    assert!(db.is_strict_errors());
    assert_eq!(
        crate::db::normalize_setting_value("strict_errors", "true"),
        "true"
    );
}

#[test]
fn test_strict_errors_graceful_mode_falls_back() {
    let db = fixtures::test_db();
    db.set_setting("strict_errors", "false").unwrap();
    assert!(!db.is_strict_errors());
    assert_eq!(
        crate::db::normalize_setting_value("strict_errors", "false"),
        "false"
    );
    db.set_setting("strict_errors", "bogus").unwrap();
    assert_eq!(
        db.is_strict_errors(),
        crate::config::get_project_config().runtime.strict_errors
    );
}

#[test]
fn test_watch_notify_frequency_normalize() {
    assert_eq!(normalize_watch_notify_frequency("daily"), "daily");
    assert_eq!(normalize_watch_notify_frequency("startup"), "startup");
    assert_eq!(normalize_watch_notify_frequency("  DAILY  "), "daily");
    assert_eq!(normalize_watch_notify_frequency("hourly"), "daily");
    assert_eq!(normalize_watch_notify_frequency(""), "daily");

    let db = fixtures::test_db();
    assert_eq!(db.get_watch_notify_frequency(), "daily");
    db.set_setting("watch_notify_frequency", "startup").unwrap();
    assert_eq!(db.get_watch_notify_frequency(), "startup");
    db.set_setting("watch_notify_frequency", "bogus").unwrap();
    assert_eq!(db.get_watch_notify_frequency(), "daily");
}

#[test]
fn test_watched_apps_crud() {
    let db = fixtures::test_db();
    assert!(db.get_watched_apps().unwrap().is_empty());

    assert!(db.watch_app("rustdesk/rustdesk", false).unwrap());
    // 重复关注幂等：返回 false，不产生重复行
    assert!(!db.watch_app("rustdesk/rustdesk", false).unwrap());
    assert!(!db.watch_app("   ", false).unwrap());

    let watched = db.get_watched_apps().unwrap();
    assert_eq!(watched.len(), 1);
    assert_eq!(watched[0].app_id, "rustdesk/rustdesk");
    assert!(!watched[0].is_cataloged);
    assert!(watched[0].last_notified_version.is_none());
    // 从未提醒（列为 NULL）读作 None 而非报错：关注检查据此判定「从未提醒」
    assert_eq!(
        db.get_watch_last_notified_at("rustdesk/rustdesk").unwrap(),
        None
    );
    // 未关注的应用同样读作 None
    assert_eq!(db.get_watch_last_notified_at("nobody/none").unwrap(), None);

    // 回填写点仅更新标记，不碰通知基线
    db.set_watched_cataloged("rustdesk/rustdesk", true).unwrap();
    assert!(db.get_watched_apps().unwrap()[0].is_cataloged);

    // 基线初始化仅在 NULL 时写入
    db.init_watch_baseline("rustdesk/rustdesk", "v1.0.0")
        .unwrap();
    assert_eq!(
        db.get_watched_apps().unwrap()[0]
            .last_notified_version
            .as_deref(),
        Some("v1.0.0")
    );
    db.init_watch_baseline("rustdesk/rustdesk", "v9.9.9")
        .unwrap();
    assert_eq!(
        db.get_watched_apps().unwrap()[0]
            .last_notified_version
            .as_deref(),
        Some("v1.0.0")
    );

    // 通知更新
    db.set_watch_notified("rustdesk/rustdesk", "v1.1.0", 1700000000)
        .unwrap();
    let w = db.get_watched_apps().unwrap()[0].clone();
    assert_eq!(w.last_notified_version.as_deref(), Some("v1.1.0"));
    assert_eq!(
        db.get_watch_last_notified_at("rustdesk/rustdesk").unwrap(),
        Some(1700000000)
    );

    assert!(db.unwatch_app("rustdesk/rustdesk").unwrap());
    assert!(!db.unwatch_app("rustdesk/rustdesk").unwrap());
    assert!(db.get_watched_apps().unwrap().is_empty());
}

#[test]
fn test_watch_notifications_persist_until_dismissed() {
    let db = fixtures::test_db();
    db.watch_app("rustdesk/rustdesk", false).unwrap();
    db.watch_app("localsend/localsend", false).unwrap();
    let pending = |db: &Database| {
        db.get_pending_watch_notifications()
            .unwrap()
            .into_iter()
            .map(|p| (p.app_id, p.version))
            .collect::<Vec<_>>()
    };

    // 静默基线不是提醒
    db.init_watch_baseline("rustdesk/rustdesk", "v1.0.0")
        .unwrap();
    db.init_watch_baseline("localsend/localsend", "v2.0.0")
        .unwrap();
    assert!(pending(&db).is_empty());

    // 发出提醒后可读回，最近通知在前
    db.set_watch_notified("rustdesk/rustdesk", "v1.1.0", 1_700_000_000)
        .unwrap();
    db.set_watch_notified("localsend/localsend", "v2.1.0", 1_700_000_100)
        .unwrap();
    assert_eq!(
        pending(&db),
        vec![
            ("localsend/localsend".to_string(), "v2.1.0".to_string()),
            ("rustdesk/rustdesk".to_string(), "v1.1.0".to_string()),
        ]
    );

    // 确认后不再出现；重复确认无变化
    assert!(db.dismiss_watch_notification("rustdesk/rustdesk").unwrap());
    assert!(!db.dismiss_watch_notification("rustdesk/rustdesk").unwrap());
    assert_eq!(
        pending(&db),
        vec![("localsend/localsend".to_string(), "v2.1.0".to_string())]
    );

    // 已确认列表可读回，恢复后回到待处理
    let dismissed = db.get_dismissed_watch_notifications().unwrap();
    assert_eq!(dismissed.len(), 1);
    assert_eq!(dismissed[0].app_id, "rustdesk/rustdesk");
    assert_eq!(dismissed[0].version, "v1.1.0");
    assert!(dismissed[0].dismissed_at > 0);
    assert!(db.restore_watch_notification("rustdesk/rustdesk").unwrap());
    assert!(!db.restore_watch_notification("rustdesk/rustdesk").unwrap());
    assert!(db.get_dismissed_watch_notifications().unwrap().is_empty());
    assert_eq!(pending(&db).len(), 2);
    db.dismiss_watch_notification("rustdesk/rustdesk").unwrap();

    // 静默基线不可确认
    db.watch_app("alacritty/alacritty", false).unwrap();
    db.init_watch_baseline("alacritty/alacritty", "v0.17.0")
        .unwrap();
    assert!(!db
        .dismiss_watch_notification("alacritty/alacritty")
        .unwrap());
    assert_eq!(db.get_dismissed_watch_notifications().unwrap().len(), 1);

    // 更新的 Release 再次提醒，旧确认不再列为已确认
    db.set_watch_notified("rustdesk/rustdesk", "v1.2.0", 1_700_000_200)
        .unwrap();
    assert_eq!(
        pending(&db)[0],
        ("rustdesk/rustdesk".to_string(), "v1.2.0".to_string())
    );
    assert!(db.get_dismissed_watch_notifications().unwrap().is_empty());

    // 取消关注即移除其提醒
    db.unwatch_app("localsend/localsend").unwrap();
    assert_eq!(
        pending(&db),
        vec![("rustdesk/rustdesk".to_string(), "v1.2.0".to_string())]
    );
}

#[test]
fn test_watch_notifications_survive_reopen_and_legacy_column_upgrade() {
    let dir = std::env::temp_dir().join(format!(
        "yezi-watch-notif-{}-{}",
        std::process::id(),
        crate::now_secs()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("legacy.db");
    {
        // 旧库形态：watched_apps 无 dismissed_version 列，已有一条发出过的提醒和一条静默基线
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE watched_apps (
                app_id TEXT PRIMARY KEY,
                added_at INTEGER NOT NULL,
                last_notified_version TEXT,
                last_notified_at INTEGER,
                is_cataloged INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO watched_apps VALUES ('rustdesk/rustdesk', 1, 'v1.1.0', 1700000000, 0);
            INSERT INTO watched_apps VALUES ('localsend/localsend', 1, 'v2.0.0', NULL, 0);
            "#,
        )
        .unwrap();
    }
    {
        let db = Database::open(&path).unwrap();
        let pending = db.get_pending_watch_notifications().unwrap();
        assert_eq!(pending.len(), 1, "升级后已发出的提醒可读回，静默基线不计入");
        assert_eq!(pending[0].app_id, "rustdesk/rustdesk");
        assert_eq!(pending[0].version, "v1.1.0");
    }
    {
        // 重新打开（模拟重启）提醒仍在；确认后再次重启不再出现
        let db = Database::open(&path).unwrap();
        assert_eq!(db.get_pending_watch_notifications().unwrap().len(), 1);
        db.dismiss_watch_notification("rustdesk/rustdesk").unwrap();
    }
    {
        let db = Database::open(&path).unwrap();
        assert!(db.get_pending_watch_notifications().unwrap().is_empty());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_cataloged_flags_fail_closed_default_and_backfill() {
    // 新库 fail-closed：缺省不带标记建行读出为 false，回填置 true 校准。
    let db = fixtures::test_db();
    for table in ["user_favorites", "watched_apps"] {
        let dflt: Option<String> = db
            .conn
            .query_row(
                "SELECT dflt_value FROM pragma_table_info(?1) WHERE name = 'is_cataloged'",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            dflt.as_deref(),
            Some("0"),
            "{table} default must fail closed"
        );
    }
    db.conn
        .execute(
            "INSERT INTO user_favorites (app_id, favorited_at) VALUES ('fail/closed', 1700000000)",
            [],
        )
        .unwrap();
    let entries = db.get_favorite_entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(
        !entries[0].is_cataloged,
        "fresh favorite without flag must fail closed"
    );
    db.conn
        .execute(
            "INSERT INTO watched_apps (app_id, added_at) VALUES ('fail/closed', 1700000000)",
            [],
        )
        .unwrap();
    let watched = db.get_watched_apps().unwrap();
    assert_eq!(watched.len(), 1);
    assert!(
        !watched[0].is_cataloged,
        "fresh watched without flag must fail closed"
    );
    // 启动回填语义：目录命中即置 true。
    db.set_favorite_cataloged("fail/closed", true).unwrap();
    assert!(db.get_favorite_entries().unwrap()[0].is_cataloged);
    db.set_watched_cataloged("fail/closed", true).unwrap();
    assert!(db.get_watched_apps().unwrap()[0].is_cataloged);
}

#[test]
fn test_icon_cache_meta_crud() {
    let db = fixtures::test_db();
    assert_eq!(db.get_icon_cache_url("agalwood_Motrix.png").unwrap(), None);

    db.save_icon_cache_url("agalwood_Motrix.png", "https://github.com/agalwood.png")
        .unwrap();
    assert_eq!(
        db.get_icon_cache_url("agalwood_Motrix.png")
            .unwrap()
            .as_deref(),
        Some("https://github.com/agalwood.png")
    );

    // 覆盖更新为官方新图标 URL
    db.save_icon_cache_url(
        "agalwood_Motrix.png",
        "https://raw.githubusercontent.com/agalwood/Motrix/HEAD/public/app-icon.png",
    )
    .unwrap();
    assert_eq!(
        db.get_icon_cache_url("agalwood_Motrix.png")
            .unwrap()
            .as_deref(),
        Some("https://raw.githubusercontent.com/agalwood/Motrix/HEAD/public/app-icon.png")
    );

    // 删除单条缓存记录
    db.delete_icon_cache_url("agalwood_Motrix.png").unwrap();
    assert_eq!(db.get_icon_cache_url("agalwood_Motrix.png").unwrap(), None);
}

#[test]
fn test_icon_cycle_crud() {
    let db = fixtures::test_db();
    let app_id = "rustdesk/rustdesk";

    // 1. 初始状态：无记录
    assert!(db.get_icon_cycle(app_id).unwrap().is_none());
    assert!(db
        .get_icon_cycle_by_repo("rustdesk", "rustdesk")
        .unwrap()
        .is_none());

    // 2. 插入新记录
    let cycle = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "rustdesk".to_string(),
        repo: "rustdesk".to_string(),
        is_cataloged: true,
        level: 1,
        l1_url: "https://example.com/l1.png".to_string(),
        l2_url: "https://example.com/l2.png".to_string(),
        l3_url: "https://example.com/l3.svg".to_string(),
        l4_url: "https://example.com/l4.png".to_string(),
        selected_url: "https://example.com/l1.png".to_string(),
        cache_file: "rustdesk_rustdesk_l1.png".to_string(),
        updated_at: 1700000000,
        pinned: false,
    };
    db.upsert_icon_cycle(&cycle).unwrap();

    // 3. 按 app_id 查询
    let fetched = db.get_icon_cycle(app_id).unwrap().expect("cycle exists");
    assert_eq!(fetched.app_id, app_id);
    assert_eq!(fetched.owner, "rustdesk");
    assert_eq!(fetched.repo, "rustdesk");
    assert!(fetched.is_cataloged);
    assert_eq!(fetched.level, 1);
    assert_eq!(fetched.l1_url, "https://example.com/l1.png");
    assert_eq!(fetched.l2_url, "https://example.com/l2.png");
    assert_eq!(fetched.l3_url, "https://example.com/l3.svg");
    assert_eq!(fetched.l4_url, "https://example.com/l4.png");
    assert_eq!(fetched.selected_url, "https://example.com/l1.png");
    assert_eq!(fetched.cache_file, "rustdesk_rustdesk_l1.png");
    assert_eq!(fetched.updated_at, 1700000000);

    // 4. 按 (owner, repo) 索引查询
    let fetched_by_repo = db
        .get_icon_cycle_by_repo("rustdesk", "rustdesk")
        .unwrap()
        .expect("cycle exists by repo");
    assert_eq!(fetched_by_repo.app_id, app_id);

    // 5. 删除记录
    assert!(db.delete_icon_cycle(app_id).unwrap());
    assert!(!db.delete_icon_cycle(app_id).unwrap());
    assert!(db.get_icon_cycle(app_id).unwrap().is_none());
}

#[test]
fn test_icon_cycle_upsert_on_conflict() {
    let db = fixtures::test_db();
    let app_id = "agalwood/Motrix";

    let initial = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "agalwood".to_string(),
        repo: "Motrix".to_string(),
        is_cataloged: false,
        level: 1,
        l1_url: "https://example.com/motrix_l1.png".to_string(),
        l2_url: "".to_string(),
        l3_url: "".to_string(),
        l4_url: "https://avatars.githubusercontent.com/u/123".to_string(),
        selected_url: "https://example.com/motrix_l1.png".to_string(),
        cache_file: "motrix_1.png".to_string(),
        updated_at: 1000,
        pinned: false,
    };
    db.upsert_icon_cycle(&initial).unwrap();

    let fetched1 = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(fetched1.level, 1);
    assert!(!fetched1.is_cataloged);
    assert_eq!(fetched1.l2_url, "");

    // 冲突更新：同 app_id 覆盖写入升级后的完整字段
    let updated = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "agalwood".to_string(),
        repo: "Motrix".to_string(),
        is_cataloged: true,
        level: 2,
        l1_url: "https://example.com/motrix_l1.png".to_string(),
        l2_url: "https://example.com/motrix_l2.png".to_string(),
        l3_url: "https://cdn.simpleicons.org/motrix".to_string(),
        l4_url: "https://avatars.githubusercontent.com/u/123".to_string(),
        selected_url: "https://example.com/motrix_l2.png".to_string(),
        cache_file: "motrix_2.png".to_string(),
        updated_at: 2000,
        pinned: false,
    };
    db.upsert_icon_cycle(&updated).unwrap();

    let fetched2 = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(fetched2.level, 2);
    assert!(fetched2.is_cataloged);
    assert_eq!(fetched2.l2_url, "https://example.com/motrix_l2.png");
    assert_eq!(fetched2.l3_url, "https://cdn.simpleicons.org/motrix");
    assert_eq!(fetched2.selected_url, "https://example.com/motrix_l2.png");
    assert_eq!(fetched2.cache_file, "motrix_2.png");
    assert_eq!(fetched2.updated_at, 2000);

    // 确认表中只有 1 条记录，无重复
    let count: i64 = db
        .conn
        .query_row(
            "SELECT COUNT(*) FROM app_icon_cycles WHERE app_id = ?1",
            [app_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn test_icon_cycle_set_level() {
    let db = fixtures::test_db();
    let app_id = "localsend/localsend";

    let item = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "localsend".to_string(),
        repo: "localsend".to_string(),
        is_cataloged: true,
        level: 1,
        l1_url: "https://example.com/ls_l1.png".to_string(),
        l2_url: "https://example.com/ls_l2.png".to_string(),
        l3_url: "https://example.com/ls_l3.png".to_string(),
        l4_url: "https://example.com/ls_l4.png".to_string(),
        selected_url: "https://example.com/ls_l1.png".to_string(),
        cache_file: "ls_1.png".to_string(),
        updated_at: 1000,
        pinned: false,
    };
    db.upsert_icon_cycle(&item).unwrap();

    // 1. 使用 set_icon_cycle_level 切换到 level 2
    db.set_icon_cycle_level(app_id, 2).unwrap();
    let after_l2 = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(after_l2.level, 2);
    assert_eq!(after_l2.selected_url, "https://example.com/ls_l2.png");
    assert!(after_l2.updated_at >= 1000);

    // 2. set_icon_cycle_level 切换到 level 3
    db.set_icon_cycle_level(app_id, 3).unwrap();
    let after_l3 = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(after_l3.level, 3);
    assert_eq!(after_l3.selected_url, "https://example.com/ls_l3.png");

    // 3. set_icon_cycle_selected 显式覆盖 selected_url 和 cache_file
    db.set_icon_cycle_selected(app_id, 2, "https://custom.com/icon.png", "custom.png")
        .unwrap();
    let custom = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(custom.level, 2);
    assert_eq!(custom.selected_url, "https://custom.com/icon.png");
    assert_eq!(custom.cache_file, "custom.png");

    // 5. 辅助方法 url_for_level 验证
    assert_eq!(item.url_for_level(1), Some("https://example.com/ls_l1.png"));
    assert_eq!(item.url_for_level(2), Some("https://example.com/ls_l2.png"));
    assert_eq!(item.url_for_level(3), Some("https://example.com/ls_l3.png"));
    assert_eq!(item.url_for_level(4), Some("https://example.com/ls_l4.png"));
    assert_eq!(item.url_for_level(5), None);
}

#[test]
fn test_history_prune_limit_n_plus_one() {
    let db = fixtures::test_db();
    // 裁剪唯一落点 prune_history_table，插入 LIMIT+1 条断言仍为 LIMIT
    let search_limit = crate::config::get_project_config()
        .limits
        .search_history_limit;
    assert!(search_limit > 0);
    for i in 0..(search_limit + 1) {
        db.record_search_query(&format!("prune-q-{i}")).unwrap();
    }
    let queries = db.get_search_history().unwrap();
    assert_eq!(queries.len(), search_limit);

    let view_limit = crate::config::get_project_config()
        .limits
        .view_history_limit;
    assert!(view_limit > 0);
    for i in 0..(view_limit + 1) {
        db.record_app_view(&format!("prune-app-{i}")).unwrap();
    }
    let viewed = db.get_recently_viewed_app_ids().unwrap();
    assert_eq!(viewed.len(), view_limit);

    // 直接调用白名单裁剪：limit=1 时仅保留最新 1 条
    db.prune_history_table(ValidatedTable::SearchHistory, 1)
        .unwrap();
    assert_eq!(db.get_search_history().unwrap().len(), 1);
    db.prune_history_table(ValidatedTable::ViewHistory, 1)
        .unwrap();
    assert_eq!(db.get_recently_viewed_app_ids().unwrap().len(), 1);
}

#[test]
fn test_trend_board_cache_roundtrip_passthrough() {
    let db = fixtures::test_db();
    // 空 key 拒绝：不触库，直接 None
    assert!(db.get_trend_board_cache("   ").unwrap().is_none());
    assert!(db
        .get_trend_board_cache("trends:daily:v1")
        .unwrap()
        .is_none());

    // 透存往返：原样写入、原样读出（后端不判 TTL，落库即命中）
    let payload = r#"{"board":"daily","items":[{"id":"rustdesk/rustdesk"}]}"#;
    db.save_trend_board_cache("  trends:daily:v1  ", "daily", payload)
        .unwrap();
    let (got, cached_at) = db
        .get_trend_board_cache("trends:daily:v1")
        .unwrap()
        .expect("saved payload hits without TTL check");
    assert_eq!(got, payload);
    assert!(cached_at > 0 && cached_at <= now_secs());
    let stored_bytes: i64 = db
        .conn
        .query_row(
            "SELECT payload_bytes FROM trend_board_cache WHERE cache_key = ?1",
            ["trends:daily:v1"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored_bytes, payload.len() as i64);

    // key 不做大小写归一：不同大小写视为不同 key
    assert!(db
        .get_trend_board_cache("TRENDS:DAILY:V1")
        .unwrap()
        .is_none());

    // 全列 UPSERT 覆盖
    let v2 = r#"{"board":"weekly","items":[]}"#;
    db.save_trend_board_cache("trends:daily:v1", "weekly", v2)
        .unwrap();
    let (got2, _) = db
        .get_trend_board_cache("trends:daily:v1")
        .unwrap()
        .unwrap();
    assert_eq!(got2, v2);

    // 空 payload 拒绝：不覆盖已有行
    db.save_trend_board_cache("trends:daily:v1", "daily", "")
        .unwrap();
    let (got3, _) = db
        .get_trend_board_cache("trends:daily:v1")
        .unwrap()
        .unwrap();
    assert_eq!(got3, v2);

    // 空 key/board 静默跳过
    db.save_trend_board_cache("   ", "daily", payload).unwrap();
    db.save_trend_board_cache("trends:empty-board", "  ", payload)
        .unwrap();
    assert!(db.get_trend_board_cache("   ").unwrap().is_none());
    assert!(db
        .get_trend_board_cache("trends:empty-board")
        .unwrap()
        .is_none());
}

#[test]
fn test_trend_board_cache_payload_too_large_rejected() {
    let db = fixtures::test_db();
    let big = "x".repeat(cache::TREND_BOARD_CACHE_MAX_BYTES + 1);
    let err = db
        .save_trend_board_cache("trends:oversize", "daily", &big)
        .unwrap_err();
    match err {
        rusqlite::Error::ToSqlConversionFailure(inner) => {
            assert!(
                inner.to_string().contains("trend_board_payload_too_large"),
                "oversize error must carry marker, got: {inner}"
            );
        }
        other => panic!("oversize save must fail with ToSqlConversionFailure, got: {other}"),
    }
    // 超限拒绝不落库
    assert!(db
        .get_trend_board_cache("trends:oversize")
        .unwrap()
        .is_none());

    // 边界：恰为上限字节数允许落库
    let edge = "y".repeat(cache::TREND_BOARD_CACHE_MAX_BYTES);
    db.save_trend_board_cache("trends:edge", "daily", &edge)
        .unwrap();
    assert_eq!(
        db.get_trend_board_cache("trends:edge")
            .unwrap()
            .unwrap()
            .0
            .len(),
        cache::TREND_BOARD_CACHE_MAX_BYTES
    );
}

#[test]
fn test_trend_board_cache_prune_two_tiers_and_idempotent_schema() {
    let db = fixtures::test_db();
    let now = now_secs();
    let seed = |key: &str, board: &str, cached_at: i64| {
        db.conn
            .execute(
                "INSERT INTO trend_board_cache (cache_key, board, payload_json, payload_bytes, cached_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![key, board, "{\"items\":[]}", 12i64, cached_at],
            )
            .unwrap();
    };
    // 保留窗口 7 天（604800s），超 7 天清理，7 天内保留供弱网/离线回退
    seed("t:daily-stale", "daily", now - 7 * 86400 - 100);
    seed("t:daily-fresh", "daily", now - 3700);
    seed("t:daily-future", "daily", now + 3600);
    seed("t:weekly-stale", "weekly", now - 7 * 86400 - 100);
    seed("t:weekly-fresh", "weekly", now - 43300);
    seed("t:weekly-future", "rising", now + 100_000);

    let deleted = db.prune_expired_trend_board_cache(now).unwrap();
    assert_eq!(deleted, 2);
    assert!(db.get_trend_board_cache("t:daily-stale").unwrap().is_none());
    assert!(db
        .get_trend_board_cache("t:weekly-stale")
        .unwrap()
        .is_none());
    for key in [
        "t:daily-fresh",
        "t:daily-future",
        "t:weekly-fresh",
        "t:weekly-future",
    ] {
        assert!(
            db.get_trend_board_cache(key).unwrap().is_some(),
            "{key} must survive prune"
        );
    }

    // 幂等建表：重复执行 schema 不报错、不丢已保留行
    db.init_schema().unwrap();
    db.init_schema().unwrap();
    for key in [
        "t:daily-fresh",
        "t:daily-future",
        "t:weekly-fresh",
        "t:weekly-future",
    ] {
        assert!(
            db.get_trend_board_cache(key).unwrap().is_some(),
            "{key} must survive re-init"
        );
    }
}

#[test]
fn test_list_snapshot_caps_are_64_kib() {
    assert_eq!(cache::TREND_BOARD_CACHE_MAX_BYTES, 64 * 1024);
    assert_eq!(cache::STARRED_FEED_CACHE_MAX_BYTES, 64 * 1024);
    assert_eq!(cache::SEARCH_LIST_CACHE_MAX_BYTES, 64 * 1024);
}

#[test]
fn test_trend_board_cache_prune_caps_row_count() {
    let db = fixtures::test_db();
    let now = now_secs();
    for i in 0..(cache::TREND_BOARD_CACHE_MAX_ROWS + 5) {
        db.conn
            .execute(
                "INSERT INTO trend_board_cache (cache_key, board, payload_json, payload_bytes, cached_at) VALUES (?1, 'daily', '{}', 2, ?2)",
                rusqlite::params![format!("k{:02}", i), now - i as i64],
            )
            .unwrap();
    }
    assert_eq!(db.prune_expired_trend_board_cache(now).unwrap(), 5);
    assert!(db.get_trend_board_cache("k00").unwrap().is_some());
    assert!(db
        .get_trend_board_cache(&format!("k{:02}", cache::TREND_BOARD_CACHE_MAX_ROWS))
        .unwrap()
        .is_none());
}

#[test]
fn test_search_list_cache_roundtrip_cap_and_private_purge() {
    let db = fixtures::test_db();
    assert!(db.get_search_list_cache(" ").unwrap().is_none());
    db.save_search_list_cache(
        " rust|1|20 ",
        "rust",
        " {\"v\":2,\"ids\":[\"a/b\"],\"hasMore\":true} ",
        false,
    )
    .unwrap();
    let (payload, cached_at, has_private) = db.get_search_list_cache("rust|1|20").unwrap().unwrap();
    assert_eq!(payload, "{\"v\":2,\"ids\":[\"a/b\"],\"hasMore\":true}");
    assert!(cached_at > 0);
    assert!(!has_private);

    // 空键/空查询/空载荷跳过。
    db.save_search_list_cache("x", " ", "{}", false).unwrap();
    db.save_search_list_cache("y", "y", "  ", false).unwrap();
    assert!(db.get_search_list_cache("x").unwrap().is_none());
    assert!(db.get_search_list_cache("y").unwrap().is_none());

    let edge = "a".repeat(cache::SEARCH_LIST_CACHE_MAX_BYTES);
    db.save_search_list_cache("edge|1|20", "edge", &edge, false)
        .unwrap();
    let big = "a".repeat(cache::SEARCH_LIST_CACHE_MAX_BYTES + 1);
    let err = db
        .save_search_list_cache("rust|1|20", "rust", &big, false)
        .unwrap_err();
    assert!(err.to_string().contains("search_list_payload_too_large"));
    assert!(db
        .get_search_list_cache("rust|1|20")
        .unwrap()
        .unwrap()
        .0
        .starts_with("{"));

    db.save_search_list_cache("mine|1|20", "mine", "{}", true)
        .unwrap();
    assert!(db.get_search_list_cache("mine|1|20").unwrap().unwrap().2);
    assert_eq!(db.delete_private_search_list_cache().unwrap(), 1);
    assert!(db.get_search_list_cache("mine|1|20").unwrap().is_none());
    assert!(db.get_search_list_cache("rust|1|20").unwrap().is_some());
}

#[test]
fn test_search_list_cache_prune_retention_and_row_cap() {
    let db = fixtures::test_db();
    let now = now_secs();
    let seed = |key: &str, cached_at: i64| {
        db.conn
            .execute(
                "INSERT INTO search_list_cache (cache_key, norm_query, payload_json, payload_bytes, has_private, cached_at) VALUES (?1, ?1, '{}', 2, 0, ?2)",
                rusqlite::params![key, cached_at],
            )
            .unwrap();
    };
    seed("expired", now - 7 * 86400 - 1);
    for i in 0..(cache::SEARCH_LIST_CACHE_MAX_ROWS + 3) {
        seed(&format!("q{:03}", i), now - i as i64);
    }
    assert_eq!(db.prune_search_list_cache(now).unwrap(), 1 + 3);
    assert!(db.get_search_list_cache("expired").unwrap().is_none());
    assert!(db.get_search_list_cache("q000").unwrap().is_some());
    assert!(db
        .get_search_list_cache(&format!("q{:03}", cache::SEARCH_LIST_CACHE_MAX_ROWS))
        .unwrap()
        .is_none());

    // 写入时同样按行数上限裁剪。
    db.save_search_list_cache("fresh|1|20", "fresh", "{}", false)
        .unwrap();
    let count: i64 = db
        .query_scalar_opt("SELECT COUNT(*) FROM search_list_cache", [])
        .unwrap()
        .unwrap();
    assert_eq!(count as usize, cache::SEARCH_LIST_CACHE_MAX_ROWS);
    assert!(db.get_search_list_cache("fresh|1|20").unwrap().is_some());
}

#[test]
fn test_starred_feed_cache_roundtrip_and_size_cap() {
    let db = fixtures::test_db();
    assert!(db.get_starred_feed_cache("  ").unwrap().is_none());
    db.save_starred_feed_cache("  torvalds ", "torvalds", " {\"v\":1} ")
        .unwrap();
    let (payload, cached_at) = db.get_starred_feed_cache("torvalds").unwrap().unwrap();
    assert_eq!(payload, "{\"v\":1}");
    assert!(cached_at > 0);
    // 空键/空范围/空载荷跳过。
    db.save_starred_feed_cache("x", "  ", "{}").unwrap();
    db.save_starred_feed_cache("y", "y", "   ").unwrap();
    assert!(db.get_starred_feed_cache("x").unwrap().is_none());
    assert!(db.get_starred_feed_cache("y").unwrap().is_none());
    // 64 KiB 上限：恰好上限可写，超出拒绝且不覆盖旧值。
    let edge = "a".repeat(cache::STARRED_FEED_CACHE_MAX_BYTES);
    db.save_starred_feed_cache("edge", "edge", &edge).unwrap();
    let big = "a".repeat(cache::STARRED_FEED_CACHE_MAX_BYTES + 1);
    let err = db
        .save_starred_feed_cache("torvalds", "torvalds", &big)
        .unwrap_err();
    assert!(err.to_string().contains("starred_feed_payload_too_large"));
    assert_eq!(
        db.get_starred_feed_cache("torvalds").unwrap().unwrap().0,
        "{\"v\":1}"
    );
}

#[test]
fn test_starred_feed_cache_prune_retention_and_row_cap() {
    let db = fixtures::test_db();
    let now = now_secs();
    let seed = |key: &str, cached_at: i64| {
        db.conn
            .execute(
                "INSERT INTO starred_feed_cache (cache_key, owner_scope, payload_json, payload_bytes, cached_at) VALUES (?1, ?1, '{}', 2, ?2)",
                rusqlite::params![key, cached_at],
            )
            .unwrap();
    };
    seed("expired", now - 7 * 86400 - 1);
    for i in 0..20 {
        seed(&format!("u{:02}", i), now - i as i64 * 60);
    }
    let deleted = db.prune_starred_feed_cache(now).unwrap();
    assert_eq!(deleted, 1 + 5);
    assert!(db.get_starred_feed_cache("expired").unwrap().is_none());
    for i in 0..cache::STARRED_FEED_CACHE_MAX_ROWS {
        assert!(db
            .get_starred_feed_cache(&format!("u{:02}", i))
            .unwrap()
            .is_some());
    }
    for i in cache::STARRED_FEED_CACHE_MAX_ROWS..20 {
        assert!(db
            .get_starred_feed_cache(&format!("u{:02}", i))
            .unwrap()
            .is_none());
    }
    db.init_schema().unwrap();
    assert!(db.get_starred_feed_cache("u00").unwrap().is_some());
}

#[test]
fn test_starred_feed_cache_scope_prefix_delete() {
    let db = fixtures::test_db();
    db.save_starred_feed_cache("@me:alice", "@me:alice", "{}")
        .unwrap();
    db.save_starred_feed_cache("@me:bob", "@me:bob", "{}")
        .unwrap();
    db.save_starred_feed_cache("torvalds", "torvalds", "{}")
        .unwrap();
    assert_eq!(db.delete_starred_feed_cache_by_scope_prefix("").unwrap(), 0);
    assert_eq!(
        db.delete_starred_feed_cache_by_scope_prefix("@me:")
            .unwrap(),
        2
    );
    assert!(db.get_starred_feed_cache("torvalds").unwrap().is_some());
}

#[test]
fn test_icon_cycle_pinned_roundtrip() {
    // pinned 标记落库往返：手动选择后置 true，读回保持。
    let db = fixtures::test_db();
    let app_id = "pinned/roundtrip";
    let mut cycle = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "roundtrip".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: "https://cdn.simpleicons.org/pinned".to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: "https://cdn.simpleicons.org/pinned".to_string(),
        cache_file: "pinned_l2.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    db.upsert_icon_cycle(&cycle).unwrap();
    let fetched = db.get_icon_cycle(app_id).unwrap().expect("cycle exists");
    assert!(fetched.pinned);
    assert_eq!(fetched.level, 2);
    assert_eq!(fetched.selected_url, "https://cdn.simpleicons.org/pinned");

    // 非 pinned 行默认 false（未手动选择）。
    cycle.app_id = "pinned/unpinned".to_string();
    cycle.pinned = false;
    db.upsert_icon_cycle(&cycle).unwrap();
    let fetched2 = db
        .get_icon_cycle("pinned/unpinned")
        .unwrap()
        .expect("cycle exists");
    assert!(!fetched2.pinned);
}

#[test]
fn fresh_schema_has_pinned_default_zero() {
    // 基线 schema：新建库 `app_icon_cycles` 即含 `pinned` 列，缺省为 0。
    let db = fixtures::test_db();
    let mut stmt = db
        .conn
        .prepare("PRAGMA table_info(app_icon_cycles)")
        .unwrap();
    let cols: Vec<(String, Option<String>)> = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(1)?, row.get::<_, Option<String>>(4)?))
        })
        .unwrap()
        .map(|c| c.unwrap())
        .collect();
    let pinned = cols.iter().find(|(name, _)| name == "pinned");
    assert!(pinned.is_some(), "fresh schema must contain pinned column");
    assert_eq!(pinned.unwrap().1.as_deref(), Some("0"));
    // 缺省写入即 false。
    let cycle = AppIconCycle {
        app_id: "pinned/fresh".to_string(),
        owner: "pinned".to_string(),
        repo: "fresh".to_string(),
        ..Default::default()
    };
    db.upsert_icon_cycle(&cycle).unwrap();
    assert!(!db.get_icon_cycle("pinned/fresh").unwrap().unwrap().pinned);
}

#[test]
fn test_detail_refresh_keeps_pinned_selection_and_fills_slot() {
    // 02 验收①：pinned 行（用户手动选 L2）遇详情最强探测（L4 README）时，
    // 保持 level/selected_url/updated_at，仅补齐 l4 备选槽。
    let db = fixtures::test_db();
    let app_id = "pinned/keep";
    let l2 = "https://cdn.simpleicons.org/keep";
    let l4 = "https://raw.githubusercontent.com/pinned/keep/main/logo.png";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "keep".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: l2.to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: l2.to_string(),
        cache_file: "keep_l2.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let was_pinned = crate::icons::merge_detail_icon(&mut loaded, 4, l4, false, 2000);
    assert!(was_pinned, "pinned row must report pinned");
    assert_eq!(loaded.level, 2);
    assert_eq!(loaded.selected_url, l2);
    assert_eq!(loaded.l4_url, l4);
    assert_eq!(
        loaded.updated_at, 1000,
        "pinned merge must not bump updated_at"
    );
    db.upsert_icon_cycle(&loaded).unwrap();
    let re = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(re.pinned);
    assert_eq!(re.level, 2);
    assert_eq!(re.selected_url, l2);
    assert_eq!(re.l4_url, l4);

    // pinned 补槽不覆盖已有备选值。
    let mut loaded2 = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(crate::icons::merge_detail_icon(
        &mut loaded2,
        2,
        "https://cdn.simpleicons.org/other",
        false,
        3000
    ));
    assert_eq!(loaded2.l2_url, l2);
    assert_eq!(loaded2.selected_url, l2);
}

#[test]
fn test_detail_refresh_updates_unpinned_selection() {
    // 02 验收②：未 pinned 行仍按最强探测更新选中图（level/selected/对应槽/updated_at 推进）。
    let db = fixtures::test_db();
    let app_id = "pinned/unpinned-update";
    let l2 = "https://cdn.simpleicons.org/update";
    let l4 = "https://raw.githubusercontent.com/pinned/update/main/logo.png";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "update".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: l2.to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: l2.to_string(),
        cache_file: "update_l2.png".to_string(),
        updated_at: 1000,
        pinned: false,
    };
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let was_pinned = crate::icons::merge_detail_icon(&mut loaded, 4, l4, false, 2000);
    assert!(!was_pinned);
    assert_eq!(loaded.level, 4);
    assert_eq!(loaded.selected_url, l4);
    assert_eq!(loaded.l4_url, l4);
    assert_eq!(loaded.updated_at, 2000);
    assert!(!loaded.pinned);
}

#[test]
fn test_detail_refresh_keeps_pinned_l5_badge() {
    let db = fixtures::test_db();
    let app_id = "pinned/l5";
    let l2 = "https://cdn.simpleicons.org/l5keep";
    let l4 = "https://raw.githubusercontent.com/pinned/l5/main/logo.png";
    let mut before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "l5".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: l2.to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: l2.to_string(),
        cache_file: "l5_l2.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    crate::icons::seal_empty_selection(&mut before);
    before.pinned = true;
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(loaded.level, 5);
    assert!(crate::icons::merge_detail_icon(
        &mut loaded,
        4,
        l4,
        false,
        2000
    ));
    assert_eq!(loaded.level, 5);
    assert!(loaded.selected_url.is_empty());
    assert!(loaded.cache_file.is_empty());
    assert_eq!(loaded.l4_url, l4);
    // l1..l4 备选保留供重选。
    assert_eq!(loaded.l2_url, l2);
}

#[test]
fn test_cycle_recovery_paths_preserve_pinned() {
    // 恢复路径（set_icon_cycle_level / set_icon_cycle_selected）不改变 pinned：
    // 文件缺失重下等自动恢复永不丢失用户手动选择状态。
    let db = fixtures::test_db();
    let app_id = "pinned/recovery";
    let cycle = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "recovery".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: "https://cdn.simpleicons.org/recovery".to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: "https://cdn.simpleicons.org/recovery".to_string(),
        cache_file: "recovery_l2.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    db.upsert_icon_cycle(&cycle).unwrap();

    db.set_icon_cycle_selected(app_id, 2, "https://cdn.simpleicons.org/recovery", "re.png")
        .unwrap();
    assert!(db.get_icon_cycle(app_id).unwrap().unwrap().pinned);
    db.set_icon_cycle_level(app_id, 2).unwrap();
    assert!(db.get_icon_cycle(app_id).unwrap().unwrap().pinned);
}

#[test]
fn test_cycle_restore_fresh_requires_row_and_file() {
    // 03 过期刷新：恢复路径与请求路径同口径判鲜（行 7 天有效 + 文件 7 天新鲜双检），
    // 任一过期即走下载分支；pinned 选择不受判鲜影响（落库经 set_icon_cycle_selected 保持）。
    let now = crate::now_secs();
    let fresh_row = AppIconCycle {
        app_id: "o/r".to_string(),
        owner: "o".to_string(),
        repo: "r".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: "https://example.com/2.png".to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: "https://example.com/2.png".to_string(),
        cache_file: "abc123.png".to_string(),
        updated_at: now,
        pinned: true,
    };
    // 双新鲜即命中（pinned 行同样命中直接返回，刷新只走下载分支，不丢选择）。
    assert!(crate::icons::is_cycle_restore_fresh(&fresh_row, true, now));
    // 行过期（缓存生存时效外）即走下载分支。
    let mut stale_row = fresh_row.clone();
    stale_row.updated_at = now - crate::icons::ICON_TTL_SECS - 1;
    assert!(!crate::icons::is_cycle_restore_fresh(&stale_row, true, now));
    // 文件过期即走下载分支。
    assert!(!crate::icons::is_cycle_restore_fresh(
        &fresh_row, false, now
    ));
    // 空 cache_file 永不命中。
    let mut empty_file = fresh_row.clone();
    empty_file.cache_file = String::new();
    assert!(!crate::icons::is_cycle_restore_fresh(
        &empty_file,
        true,
        now
    ));
    // 行零时间戳视为过期。
    let mut zero_row = fresh_row.clone();
    zero_row.updated_at = 0;
    assert!(!crate::icons::is_cycle_restore_fresh(&zero_row, true, now));
}

#[test]
fn test_stream_merge_keeps_existing_slots_for_unpinned() {
    // 05 多槽合并：流式命中（L2品牌库）落库先读旧行合并——已有 l3/l4 槽保留，
    // 本次命中进对应来源槽并收编选中图；pinned 标记保持 false。
    let db = fixtures::test_db();
    let app_id = "merge/stream";
    let l2 = "https://cdn.simpleicons.org/stream";
    let l3 = "https://raw.githubusercontent.com/merge/stream/main/icon.png";
    let l4 = "https://raw.githubusercontent.com/merge/stream/main/blob/logo.png";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "merge".to_string(),
        repo: "stream".to_string(),
        is_cataloged: false,
        level: 3,
        l1_url: String::new(),
        l2_url: String::new(),
        l3_url: l3.to_string(),
        l4_url: l4.to_string(),
        selected_url: l3.to_string(),
        cache_file: "stream_l3.png".to_string(),
        updated_at: 1000,
        pinned: false,
    };
    db.upsert_icon_cycle(&before).unwrap();

    // 与流式命中落库 `icons::lanes::record_stream_hit` 同口径：读旧行 → `merge_detail_icon` → 落库。
    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let keep_cataloged = loaded.is_cataloged;
    let was_pinned = crate::icons::merge_detail_icon(&mut loaded, 2, l2, keep_cataloged, 2000);
    assert!(!was_pinned);
    db.upsert_icon_cycle(&loaded).unwrap();

    let re = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(!re.pinned);
    assert_eq!(re.level, 2);
    assert_eq!(re.l2_url, l2);
    assert_eq!(re.l3_url, l3, "existing L3 slot must be kept");
    assert_eq!(re.l4_url, l4, "existing L4 slot must be kept");
    assert_eq!(re.selected_url, l2);
    assert_eq!(re.updated_at, 2000);
}

#[test]
fn test_stream_merge_on_pinned_row_only_fills_slot() {
    // 05 + 02：流式命中落到已 pinned 行时只补对应空槽，
    // level/selected_url/updated_at 保持手动选择，不丢 pinned。
    let db = fixtures::test_db();
    let app_id = "merge/pinned";
    let l3 = "https://raw.githubusercontent.com/merge/pinned/main/icon.png";
    let l2 = "https://cdn.simpleicons.org/pinned";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "merge".to_string(),
        repo: "pinned".to_string(),
        is_cataloged: false,
        level: 3,
        l1_url: String::new(),
        l2_url: String::new(),
        l3_url: l3.to_string(),
        l4_url: String::new(),
        selected_url: l3.to_string(),
        cache_file: "pinned_l3.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let keep_cataloged = loaded.is_cataloged;
    assert!(crate::icons::merge_detail_icon(
        &mut loaded,
        2,
        l2,
        keep_cataloged,
        2000
    ));
    db.upsert_icon_cycle(&loaded).unwrap();

    let re = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(re.pinned);
    assert_eq!(re.level, 3);
    assert_eq!(re.selected_url, l3);
    assert_eq!(re.l2_url, l2, "empty L2 slot is filled");
    assert_eq!(re.updated_at, 1000, "pinned merge must not bump updated_at");
}

#[test]
fn test_probe_cache_file_adopt_only_when_selected_matches() {
    // 05 槽满不錯配选中图：仅选中即真地址才认领新文件，否则保持原配对。
    let mut adopted = AppIconCycle {
        app_id: "probe/adopt".to_string(),
        selected_url: "https://cdn.simpleicons.org/a".to_string(),
        cache_file: "old.png".to_string(),
        ..Default::default()
    };
    assert!(crate::icons::adopt_probe_cache_file(
        &mut adopted,
        "https://cdn.simpleicons.org/a",
        "new.png".to_string()
    ));
    assert_eq!(adopted.cache_file, "new.png");

    // 选中是旧图（pinned/槽满未收编）：不认领，保持原配对。
    let mut kept = AppIconCycle {
        app_id: "probe/keep".to_string(),
        selected_url: "https://example.com/old.png".to_string(),
        cache_file: "old.png".to_string(),
        ..Default::default()
    };
    assert!(!crate::icons::adopt_probe_cache_file(
        &mut kept,
        "https://cdn.simpleicons.org/new",
        "new.png".to_string()
    ));
    assert_eq!(kept.cache_file, "old.png");
    assert_eq!(kept.selected_url, "https://example.com/old.png");

    // 空文件名永不认领（写盘失败不破坏原配对）。
    let mut empty = AppIconCycle {
        app_id: "probe/empty".to_string(),
        selected_url: "https://cdn.simpleicons.org/a".to_string(),
        cache_file: "old.png".to_string(),
        ..Default::default()
    };
    assert!(!crate::icons::adopt_probe_cache_file(
        &mut empty,
        "https://cdn.simpleicons.org/a",
        String::new()
    ));
    assert_eq!(empty.cache_file, "old.png");
}

#[test]
fn commit_failure_rolls_back_and_leaves_no_open_transaction() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE parent (id INTEGER PRIMARY KEY);
         CREATE TABLE child (pid INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);",
    )
    .unwrap();
    let db = Database { conn };
    // 延迟外键只在 COMMIT 时校验：插入孤立行使 COMMIT 必定失败。
    let res: Result<()> = db.with_immediate_transaction(|| {
        db.exec_write("INSERT INTO child (pid) VALUES (42)", [])?;
        Ok(())
    });
    assert!(res.is_err(), "延迟约束违规应使 COMMIT 返回错误");
    // 失败后已回滚：连接不在事务中，可重新 BEGIN（否则报 transaction within a transaction）。
    db.conn
        .execute_batch("BEGIN IMMEDIATE")
        .expect("COMMIT 失败后连接不得停留在未结束的事务里");
    db.conn.execute_batch("ROLLBACK").unwrap();
    let rows: i64 = db
        .query_scalar_opt("SELECT count(*) FROM child", [])
        .unwrap()
        .unwrap();
    assert_eq!(rows, 0, "失败事务的写入应随回滚丢弃");
}

#[test]
fn test_level_for_known_url_and_detail_icon_resolution_slots() {
    let db = fixtures::test_db();
    let app_id = "owner/readme-only";
    // 1. 仅命中 README L4（外部 CDN 或 /HEAD/）：必须写入 l4_url 且 level=4，绝不误入 l3_url。
    let l4_cdn = "https://media.example.com/brand-logo.png";
    let res_l4 = crate::icons::pick_detail_icon_with_level("", None, Some(l4_cdn.to_string()));
    let mut cycle = AppIconCycle::new(app_id, "owner", "readme-only");
    let was_pinned = crate::icons::apply_detail_icon_resolution(
        &mut cycle,
        &res_l4.icon,
        Some(&res_l4),
        3,
        false,
        1000,
    );
    assert!(!was_pinned);
    assert_eq!(cycle.level, 4);
    assert_eq!(cycle.l4_url, l4_cdn);
    assert!(
        cycle.l3_url.is_empty(),
        "L4 README logo must not pollute l3_url"
    );
    assert_eq!(cycle.selected_url, l4_cdn);
    assert_eq!(cycle.level_for_known_url(l4_cdn), Some(4));
    assert_eq!(
        cycle.level_for_known_url("https://unknown.example.com/x.png"),
        None
    );

    // 2. 后续 304 缓存复用或 get_or_fetch_icon 下载同一已知 L4 URL 时，level_for_known_url 保持 level=4。
    let was_pinned_304 =
        crate::icons::apply_detail_icon_resolution(&mut cycle, l4_cdn, None, 3, false, 2000);
    assert!(!was_pinned_304);
    assert_eq!(cycle.level, 4);
    assert_eq!(cycle.l4_url, l4_cdn);
    assert!(cycle.l3_url.is_empty());

    // 3. L3（Git Trees）与 L4（README）双命中：主选中为 L3（level=3，l3_url），且 l4_url 同步补齐。
    let l3_tree = "https://raw.githubusercontent.com/owner/dual/main/assets/icon.png";
    let l4_readme = "https://raw.githubusercontent.com/owner/dual/HEAD/docs/logo.png";
    let res_dual = crate::icons::pick_detail_icon_with_level(
        "",
        Some((crate::icons::ProbeIconLevel::L3Trees, l3_tree.to_string())),
        Some(l4_readme.to_string()),
    );
    let mut dual_cycle = AppIconCycle::new("owner/dual", "owner", "dual");
    crate::icons::apply_detail_icon_resolution(
        &mut dual_cycle,
        &res_dual.icon,
        Some(&res_dual),
        3,
        false,
        3000,
    );
    assert_eq!(dual_cycle.level, 3);
    assert_eq!(dual_cycle.l3_url, l3_tree);
    assert_eq!(dual_cycle.l4_url, l4_readme);
    assert_eq!(dual_cycle.selected_url, l3_tree);
    // 验证轮换完整性：3 -> 4 -> 5 -> 3
    assert_eq!(crate::icons::next_cycle_level(3, &dual_cycle), 4);
    assert_eq!(crate::icons::next_cycle_level(4, &dual_cycle), 5);
    assert_eq!(crate::icons::next_cycle_level(5, &dual_cycle), 3);

    // 4. load_or_new_cycle 对大小写混合 app_id 统一归一为小写主键，不产生大小写重复行。
    db.upsert_icon_cycle(&dual_cycle).unwrap();
    let loaded_mixed = crate::icons::load_or_new_cycle(&db, "Owner/Dual");
    assert_eq!(loaded_mixed.app_id, "owner/dual");
    assert_eq!(loaded_mixed.l3_url, l3_tree);
    let created_mixed = crate::icons::load_or_new_cycle(&db, "NewOwner/NewRepo");
    assert_eq!(created_mixed.app_id, "newowner/newrepo");
    assert_eq!(created_mixed.owner, "NewOwner");
    assert_eq!(created_mixed.repo, "NewRepo");
}

#[test]
fn test_prune_bounded_caches_lru_and_asset_protection() {
    let db = fixtures::test_db();
    db.save_etag("https://api.github.com/1", "e1", "{}", 100)
        .unwrap();
    db.save_etag("https://api.github.com/2", "e2", "{}", 200)
        .unwrap();
    db.save_etag("https://api.github.com/3", "e3", "{}", 300)
        .unwrap();

    let mk_detail = |id: &str| AppDetail {
        core: AppCore {
            id: id.to_string(),
            name: id.to_string(),
            owner: "o".to_string(),
            repo: id.to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: String::new(),
            description_en: None,
            stars: 1,
            forks: 0,
            license: "MIT".to_string(),
            latest_version: "v1.0.0".to_string(),
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: None,
            platforms: vec![],
            added_at: None,
            is_cataloged: Some(false),
            source: None,
            status: None,
            alternatives: Vec::new(),
        },
        readme_markdown: String::new(),
        readme_variants: None,
        changelog: String::new(),
        releases: vec![],
        is_stale: None,
        cached_at: None,
        is_private: false,
    };

    db.save_app_detail("o/protected", &mk_detail("o/protected"))
        .unwrap();
    db.touch_app_detail("o/protected", 10).unwrap();
    db.add_favorite("o/protected", false).unwrap();

    db.save_app_detail("o/evict", &mk_detail("o/evict"))
        .unwrap();
    db.touch_app_detail("o/evict", 20).unwrap();

    db.save_app_detail("o/keep", &mk_detail("o/keep")).unwrap();
    db.touch_app_detail("o/keep", 30).unwrap();

    let (etag_del, detail_del) = db.prune_bounded_caches(2, 1).unwrap();
    assert_eq!(etag_del, 1);
    assert_eq!(detail_del, 1);
    assert!(db.get_etag("https://api.github.com/1").unwrap().is_none());
    assert!(db.get_etag("https://api.github.com/2").unwrap().is_some());
    assert!(db.get_app_detail("o/evict", None).unwrap().is_none());
    assert!(db.get_app_detail("o/protected", None).unwrap().is_some());
    assert!(db.get_app_detail("o/keep", None).unwrap().is_some());
}

#[test]
fn test_cataloged_app_icon_cycle_pinned_reset_and_l1_priority() {
    let mut cycle = AppIconCycle {
        app_id: "pingdotgg/t3code".to_string(),
        owner: "pingdotgg".to_string(),
        repo: "t3code".to_string(),
        is_cataloged: false,
        level: 5,
        l1_url: String::new(),
        l2_url: String::new(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: String::new(),
        cache_file: String::new(),
        updated_at: 1000,
        pinned: true,
    };

    // 1. 收录且添加官方图标时：pinned 必须重置为 false，level 切换为 1，selected_url 与 l1_url 更新为官方图
    let l1_icon = "https://example.com/t3.png";
    let was_pinned = crate::icons::merge_detail_icon(&mut cycle, 1, l1_icon, true, 2000);
    assert!(!was_pinned);
    assert!(!cycle.pinned);
    assert!(cycle.is_cataloged);
    assert_eq!(cycle.level, 1);
    assert_eq!(cycle.l1_url, l1_icon);
    assert_eq!(cycle.selected_url, l1_icon);

    // 2. 收录应用后续探测命中（如 L2 SimpleIcons）：仅填充槽位，绝不覆盖 L1 选中
    let l2_icon = "https://cdn.simpleicons.org/t3";
    let probe_pinned = crate::icons::merge_detail_icon(&mut cycle, 2, l2_icon, true, 3000);
    assert!(!probe_pinned);
    assert_eq!(cycle.level, 1);
    assert_eq!(cycle.selected_url, l1_icon);
    assert_eq!(cycle.l2_url, l2_icon);
}
