use super::*;
use yezi_model::models::{AppCore, AppDetail};

pub mod fixtures {
    use crate::Database;
    use yezi_model::models::{InstalledApp, VersionSource};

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
            install_scope: None,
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
    use yezi_model::models::VersionSource;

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
    let migrated = Database::from_connection(raw);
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
    // 1. 全新数据库未预置 detail_cache_ttl_minutes，直接回落至运行期策略的默认值
    assert!(db
        .get_setting("detail_cache_ttl_minutes")
        .unwrap()
        .is_none());
    assert_eq!(
        db.get_detail_cache_ttl_minutes(),
        yezi_model::runtime_policy::get_db_runtime_policy().detail_ttl_minutes
    );

    // 2. 存在数据库配置时，优先返回规范化后的设置值
    db.set_setting("detail_cache_ttl_minutes", "360").unwrap();
    assert_eq!(db.get_detail_cache_ttl_minutes(), 360);
}

#[test]
fn test_strict_errors_defaults_to_config_baseline() {
    let db = fixtures::test_db();
    assert_eq!(
        db.is_strict_errors(),
        yezi_model::runtime_policy::get_db_runtime_policy().strict_errors
    );
}

#[test]
fn test_strict_errors_strict_mode_fails_fast() {
    let db = fixtures::test_db();
    db.set_setting("strict_errors", "true").unwrap();
    assert!(db.is_strict_errors());
    assert_eq!(
        crate::normalize_setting_value("strict_errors", "true"),
        "true"
    );
}

#[test]
fn test_strict_errors_graceful_mode_falls_back() {
    let db = fixtures::test_db();
    db.set_setting("strict_errors", "false").unwrap();
    assert!(!db.is_strict_errors());
    assert_eq!(
        crate::normalize_setting_value("strict_errors", "false"),
        "false"
    );
    db.set_setting("strict_errors", "bogus").unwrap();
    assert_eq!(
        db.is_strict_errors(),
        yezi_model::runtime_policy::get_db_runtime_policy().strict_errors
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
fn test_watch_dismissal_does_not_acknowledge_a_newer_version() {
    let db = fixtures::test_db();
    let id = "org/app";
    db.watch_app(id, false).unwrap();
    db.set_watch_notified(id, "release-A", 1).unwrap();
    let displayed = db.get_pending_watch_notifications().unwrap().remove(0);
    db.set_watch_notified(id, "release-B", 2).unwrap();

    assert!(!db
        .dismiss_watch_notification_if_version(id, Some(&displayed.version))
        .unwrap());
    assert_eq!(
        db.get_pending_watch_notifications().unwrap()[0].version,
        "release-B"
    );
    assert!(db.get_dismissed_watch_notifications().unwrap().is_empty());

    assert!(db
        .dismiss_watch_notification_if_version(id, Some("release-B"))
        .unwrap());
    db.set_watch_notified(id, "release-C", 3).unwrap();
    assert_eq!(
        db.get_pending_watch_notifications().unwrap()[0].version,
        "release-C"
    );
    assert!(db.get_dismissed_watch_notifications().unwrap().is_empty());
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
        yezi_model::now_secs()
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
    assert_eq!(
        db.get_icon_cache_record("agalwood_Motrix.png").unwrap(),
        None
    );

    db.save_icon_cache_url("agalwood_Motrix.png", "https://github.com/agalwood.png")
        .unwrap();
    assert_eq!(
        db.get_icon_cache_record("agalwood_Motrix.png")
            .unwrap()
            .map(|(u, _)| u)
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
        db.get_icon_cache_record("agalwood_Motrix.png")
            .unwrap()
            .map(|(u, _)| u)
            .as_deref(),
        Some("https://raw.githubusercontent.com/agalwood/Motrix/HEAD/public/app-icon.png")
    );

    // 删除单条缓存记录
    db.delete_icon_cache_url("agalwood_Motrix.png").unwrap();
    assert_eq!(
        db.get_icon_cache_record("agalwood_Motrix.png").unwrap(),
        None
    );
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

    db.set_icon_cycle_selected(app_id, 2, "https://custom.com/icon.png", "custom.png")
        .unwrap();
    let custom = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(custom.level, 2);
    assert_eq!(custom.selected_url, "https://custom.com/icon.png");
    assert_eq!(custom.cache_file, "custom.png");
    assert!(custom.updated_at >= 1000);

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
    let search_limit = yezi_model::runtime_policy::get_db_runtime_policy().search_history_limit;
    assert!(search_limit > 0);
    for i in 0..(search_limit + 1) {
        db.record_search_query(&format!("prune-q-{i}")).unwrap();
    }
    let queries = db.get_search_history().unwrap();
    assert_eq!(queries.len(), search_limit);

    let view_limit = yezi_model::runtime_policy::get_db_runtime_policy().view_history_limit;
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
