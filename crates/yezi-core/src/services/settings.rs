mod catalog_sources;

use crate::AppState;
pub(crate) use catalog_sources::*;
use std::collections::HashMap;

enum SettingDefault {
    Static(&'static str),
    Appearance(&'static str, &'static [&'static str]),
    FromConfig(fn(&crate::config::ProjectConfig) -> String),
}

/// 受管设置键与默认值定义表（读写白名单同源）；凭据键由 oauth 模块独立路径读写。
const MANAGED_SETTING_DEFS: &[(&str, SettingDefault)] = &[
    (
        "theme",
        SettingDefault::Appearance("system", &["light", "dark", "system"]),
    ),
    (
        "language",
        SettingDefault::Appearance("zh-CN", &["zh-CN", "en-US"]),
    ),
    (
        "ui_scale",
        SettingDefault::Appearance("100", &["100", "110", "125", "150"]),
    ),
    (
        "font_size",
        SettingDefault::Appearance("14", &["12", "14", "16"]),
    ),
    #[cfg(yezi_desktop)]
    (
        "portable_dir",
        SettingDefault::Static("%LOCALAPPDATA%\\Programs\\yezi-apps"),
    ),
    #[cfg(yezi_desktop)]
    (
        "shared_dir",
        SettingDefault::Static(crate::installer::paths::DEFAULT_SHARED_DIR),
    ),
    #[cfg(yezi_desktop)]
    ("download_dir", SettingDefault::Static("~/Downloads")),
    #[cfg(yezi_desktop)]
    ("custom_scan_dirs", SettingDefault::Static("[]")),
    ("active_mirror", SettingDefault::Static("direct")),
    #[cfg(yezi_desktop)]
    ("launch_on_startup", SettingDefault::Static("false")),
    #[cfg(yezi_desktop)]
    ("update_frequency", SettingDefault::Static("startup")),
    (
        "detail_cache_ttl_minutes",
        SettingDefault::FromConfig(|cfg| cfg.cache.detail_ttl_minutes.to_string()),
    ),
    (
        "asset_cache_max_mb",
        SettingDefault::FromConfig(|cfg| cfg.cache.asset_max_mb.to_string()),
    ),
    (
        "asset_cache_max_files",
        SettingDefault::FromConfig(|cfg| cfg.cache.asset_max_files.to_string()),
    ),
    (CATALOG_SOURCES, SettingDefault::Static("[]")),
    ("watch_notify_frequency", SettingDefault::Static("daily")),
    // 自维护 overlay 开关（默认开；关闭即隐藏全部 custom 行）。
    ("show_custom", SettingDefault::Static("true")),
    // 推荐画像的两个信号源：本地应用信息 / GitHub 用户信息。
    ("enable_local_affinity", SettingDefault::Static("true")),
    ("enable_github_affinity", SettingDefault::Static("true")),
    (
        "strict_errors",
        SettingDefault::FromConfig(|cfg| cfg.runtime.strict_errors.to_string()),
    ),
];

fn get_default_settings() -> HashMap<String, String> {
    let cfg = crate::config::get_project_config();
    let mut map = HashMap::with_capacity(MANAGED_SETTING_DEFS.len());
    for (key, default) in MANAGED_SETTING_DEFS {
        let value = match default {
            SettingDefault::Static(s) | SettingDefault::Appearance(s, _) => (*s).to_string(),
            SettingDefault::FromConfig(f) => f(cfg),
        };
        map.insert((*key).to_string(), value);
    }
    map
}

// SQLite preferences are independent of TOML overrides and their compile locks (ADR-0034).
// Only these choices may cross the appearance editor boundary.
#[derive(Debug, serde::Serialize)]
pub struct AppearanceChoice {
    pub value: &'static str,
    pub options: &'static [&'static str],
}

pub type Appearance = std::collections::BTreeMap<&'static str, AppearanceChoice>;

/// Project the existing startup read without transferring unrelated settings to the shell.
pub fn appearance(settings: &HashMap<String, String>) -> Appearance {
    MANAGED_SETTING_DEFS
        .iter()
        .filter_map(|&(key, ref setting)| {
            let SettingDefault::Appearance(default, options) = *setting else {
                return None;
            };
            let stored = settings.get(key).map(String::as_str).unwrap_or_default();
            let normalized = match (key, stored) {
                ("font_size", "small") => "12",
                ("font_size", "18" | "20" | "medium" | "large") => "16",
                _ => stored,
            };
            let value = options
                .iter()
                .copied()
                .find(|&opt| opt == normalized)
                .unwrap_or(default);
            Some((key, AppearanceChoice { value, options }))
        })
        .collect()
}

pub(super) fn validate_appearance(key: &str, value: &str) -> crate::AppResult<()> {
    if !MANAGED_SETTING_DEFS.iter().any(|(name, setting)| {
        *name == key
            && matches!(setting, SettingDefault::Appearance(_, options) if options.contains(&value))
    }) {
        return Err(crate::AppError::invalid_input("Invalid appearance choice"));
    }
    Ok(())
}

fn is_managed_setting_key(key: &str) -> bool {
    MANAGED_SETTING_DEFS.iter().any(|(k, _)| *k == key)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RuntimeConfigPayload {
    pub online_search_page_size: usize,
    pub recent_view_display_limit: usize,
    pub web_base_url: String,
    pub app_repo: String,
    pub launchpad_discussions_repo: String,
    pub launchpad_submit_issue_url: String,
}

/// 返回运行期生效的统一项目配置快照（合并外部 `yezi.toml` 与编译期锁定结果）。
pub fn get_runtime_config() -> RuntimeConfigPayload {
    let cfg = crate::config::get_project_config();
    RuntimeConfigPayload {
        online_search_page_size: cfg.limits.online_search_page_size,
        recent_view_display_limit: cfg.limits.recent_view_display_limit,
        web_base_url: cfg.site.web_base_url.clone(),
        app_repo: cfg.site.app_repo.clone(),
        launchpad_discussions_repo: cfg.launchpad.discussions_repo.clone(),
        launchpad_submit_issue_url: cfg.launchpad.submit_issue_url.clone(),
    }
}

pub fn get_settings(state: &AppState) -> crate::AppResult<HashMap<String, String>> {
    let db_settings = {
        let db = state.db()?;
        db.get_all_settings()?
    };
    effective_settings(db_settings)
}

pub(super) fn effective_settings(
    mut db_settings: HashMap<String, String>,
) -> crate::AppResult<HashMap<String, String>> {
    let catalog_sources = catalog_extras_from_settings(&db_settings);
    db_settings.insert(
        CATALOG_SOURCES.to_string(),
        serde_json::to_string(&catalog_sources)?,
    );
    let mut map = get_default_settings();

    for (k, v) in db_settings {
        if is_managed_setting_key(&k) && !v.trim().is_empty() {
            map.insert(k, v);
        }
    }

    if let Some(value) = map.get_mut("active_mirror") {
        *value = if crate::mirror::validate_custom_proxy(value).is_ok() {
            canonical_mirror_setting(value).to_string()
        } else {
            "direct".to_string()
        };
    }
    Ok(map)
}

/// One pre-window read of settings and the explicitly requested shell preferences.
#[derive(Debug, Clone, Default)]
pub struct ShellStartupSettings {
    pub settings: HashMap<String, String>,
    #[cfg(yezi_desktop)]
    pub saved_window_size: Option<String>,
    pub ui_prefs: HashMap<String, String>,
    pub(super) revision: Option<(u64, i64)>,
    pub(super) database: std::sync::Weak<std::sync::Mutex<crate::db::Database>>,
}

pub(crate) fn shell_startup_settings(
    state: &AppState,
    pref_keys: &[&str],
) -> crate::AppResult<ShellStartupSettings> {
    let (stored, ui_prefs, revision) = {
        let db = state.db()?;
        let revision = db.read_revision().ok();
        let stored = db.get_all_settings()?;
        let pref_keys = pref_keys
            .iter()
            .map(|key| crate::db::validate_ui_pref_key(key).map_err(crate::AppError::invalid_input))
            .collect::<crate::AppResult<Vec<_>>>()?;
        let ui_prefs = db.get_ui_prefs(&pref_keys)?;
        (stored, ui_prefs, revision)
    };
    Ok(ShellStartupSettings {
        #[cfg(yezi_desktop)]
        saved_window_size: stored.get(crate::window_size::SAVED_SIZE_KEY).cloned(),
        settings: effective_settings(stored)?,
        ui_prefs,
        revision,
        database: std::sync::Arc::downgrade(&state.db),
    })
}

#[cfg(yezi_desktop)]
pub use yezi_desktop::sync_launch_on_startup_for_channel;

/// 通用设置面的值校验：专用命令自带校验的键在此对齐同一口径，防止经 `save_setting` 或备份导入绕过。
pub(crate) fn validate_setting_value(key: &str, value: &str) -> Result<(), String> {
    match key {
        "active_mirror" => crate::mirror::validate_custom_proxy(value),
        CATALOG_SOURCES => parse_catalog_sources(value).map(|_| ()),
        #[cfg(yezi_desktop)]
        "custom_scan_dirs" => crate::scanner::scan_dirs::parse_and_validate_json(value).map(|_| ()),
        _ => Ok(()),
    }
}

pub(crate) fn canonical_mirror_setting(value: &str) -> &str {
    match value.trim() {
        "" | "direct" => "direct",
        "ghproxy" => crate::config::legacy_mirror_for_migration(),
        url => url,
    }
}

/// Pure validation and normalization shared with optimistic settings editors.
pub fn prepared_setting_value(key: &str, value: &str) -> crate::AppResult<String> {
    if !is_managed_setting_key(key) {
        return Err(crate::AppError::new(format!("未知的设置键: {}", key)));
    }
    if key == CATALOG_SOURCES {
        let extras = parse_catalog_sources(value).map_err(crate::AppError::invalid_input)?;
        return Ok(serde_json::to_string(&extras)?);
    }
    validate_setting_value(key, value).map_err(crate::AppError::new)?;
    let normalized = crate::db::normalize_setting_value(key, value);
    Ok(if key == "active_mirror" {
        canonical_mirror_setting(&normalized).to_owned()
    } else {
        normalized
    })
}

/// 设置页与备份导入共用。旧记录缺少来源时，在原目录设置被替换前保留它的单文件约束。
#[cfg(yezi_desktop)]
pub(crate) fn store_setting(
    db: &crate::db::Database,
    key: &str,
    value: &str,
) -> rusqlite::Result<Option<std::path::PathBuf>> {
    if key != "shared_dir" {
        return db.set_setting(key, value).map(|()| None);
    }
    db.in_write_scope(|| {
        let old = crate::installer::paths::shared_dir(db.get_setting(key)?.as_deref());
        let changed = old != crate::installer::paths::shared_dir(Some(value));
        if changed {
            for (id, path) in db.unbound_import_paths()? {
                let entry = std::path::Path::new(crate::scanner::version::unquote_path(&path));
                if let Some(parent) = super::scanner::shared_parent(entry, &old) {
                    db.record_shared_import_dir(&id, &parent.to_string_lossy())?;
                }
            }
        }
        db.set_setting(key, value)?;
        Ok(changed.then_some(old))
    })
}

/// `save_setting` 核心逻辑（拆出供单测直测状态同步）。
pub(crate) fn save_setting_inner(
    state: &AppState,
    key: &str,
    value: &str,
) -> crate::AppResult<bool> {
    if !is_managed_setting_key(key) {
        return Err(crate::AppError::new(format!("未知的设置键: {}", key)));
    }
    if key == CATALOG_SOURCES {
        let extras = parse_catalog_sources(value).map_err(crate::AppError::invalid_input)?;
        {
            let db = state.db()?;
            let projection = db.with_immediate_transaction(|| {
                save_catalog_sources_in_tx(&state.catalog, &db, &extras)
            })?;
            state.catalog.publish_projection(projection);
        }
        state.events.emit(crate::events::CoreEvent::CatalogSynced);
        return Ok(true);
    }
    let value = prepared_setting_value(key, value)?;
    if key == "active_mirror" {
        let mut mirror = state.mirror.lock().map_err(|e| e.to_string())?;
        state.db()?.set_setting(key, &value)?;
        return Ok(mirror.set_active_mirror(&value));
    }
    {
        let db = state.db()?;
        #[cfg(not(yezi_desktop))]
        db.set_setting(key, &value)?;
        #[cfg(yezi_desktop)]
        if let Some(old) = store_setting(&db, key, &value)? {
            state.shared_scan_roots.remember(&old);
        }
    }

    #[cfg(yezi_desktop)]
    if key == "launch_on_startup" {
        let enabled = value == "true" || value == "1";
        sync_launch_on_startup_for_channel(enabled, state.channel);
    }
    if key == "enable_local_affinity" || key == "enable_github_affinity" {
        state.notify_affinity_updated();
    }

    Ok(true)
}

pub fn save_setting(state: &AppState, key: String, value: String) -> crate::AppResult<bool> {
    save_setting_inner(state, &key, &value)
}

/// 读取主窗口启动尺寸计算所需的 `(saved_window_size, ui_scale)` 设置项。
#[cfg(yezi_desktop)]
pub fn load_window_size_settings(state: &AppState) -> (Option<String>, Option<String>) {
    let Ok(db) = state.db() else {
        return (None, None);
    };
    (
        db.get_setting(crate::window_size::SAVED_SIZE_KEY)
            .ok()
            .flatten(),
        db.get_setting(crate::window_size::UI_SCALE_KEY)
            .ok()
            .flatten(),
    )
}

/// 读取独立 `ui_prefs` 键值存储中的 JSON 字符串。
pub fn ui_prefs_get(state: &AppState, key: &str) -> crate::AppResult<Option<String>> {
    let valid_key = crate::db::validate_ui_pref_key(key).map_err(crate::AppError::invalid_input)?;
    let db = state.db()?;
    Ok(db.get_ui_pref(valid_key)?)
}

/// 写入独立 `ui_prefs` 键值存储（键须符合 `ui.<domain>.<name>`，值须为合法 JSON 字符串；不进入备份导出白名单）。
pub fn ui_prefs_set(state: &AppState, key: &str, value: &str) -> crate::AppResult<()> {
    write_ui_pref(state, key, value, false).map(|_| ())
}

pub(crate) fn write_ui_pref(
    state: &AppState,
    key: &str,
    value: &str,
    only_if_missing: bool,
) -> crate::AppResult<String> {
    let valid_key = crate::db::validate_ui_pref_key(key).map_err(crate::AppError::invalid_input)?;
    let trimmed = value.trim();
    if trimmed.is_empty() || serde_json::from_str::<serde_json::Value>(trimmed).is_err() {
        return Err(crate::AppError::invalid_input(
            "UI 偏好值必须是合法的 JSON 字符串",
        ));
    }
    let db = state.db()?;
    if only_if_missing {
        db.insert_ui_pref_if_missing(valid_key, trimmed)?;
        return db
            .get_ui_pref(valid_key)?
            .ok_or_else(|| crate::AppError::new("UI preference not saved"));
    }
    db.set_ui_pref(valid_key, trimmed)?;
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod setting_gate_tests {
    use super::{
        get_default_settings, is_managed_setting_key, validate_setting_value, MANAGED_SETTING_DEFS,
    };

    #[test]
    fn active_mirror_via_save_setting_requires_https() {
        for ok in ["", "direct", "ghproxy", "https://gh-proxy.com"] {
            assert!(
                validate_setting_value("active_mirror", ok).is_ok(),
                "{ok:?}"
            );
        }
        for bad in [
            "http://gh-proxy.com",
            "https://127.0.0.1",
            "https://user:pw@gh-proxy.com",
            "ftp://mirror.example.com",
        ] {
            assert!(
                validate_setting_value("active_mirror", bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn catalog_source_url_rejects_dangerous_forms() {
        for ok in [
            "https://example.com/catalog.json",
            "HTTP://localhost:8080/catalog.json",
            "file:///C:/data/catalog.json",
            r"C:\data\catalog.json",
            "/home/me/catalog.json",
            "catalog.json",
        ] {
            assert!(
                super::validate_catalog_source_url(ok).is_ok(),
                "{ok:?} must be accepted"
            );
        }
        for bad in [
            r"\\attacker\share\catalog.json",
            "//attacker/share/catalog.json",
            "file:////attacker/share/catalog.json",
            r"file://\\attacker\share\catalog.json",
            "smb://attacker/share",
            "javascript:alert(1)",
            "https://user:pw@example.com/c.json",
            "https://",
            "https://example.com/\u{0}x",
        ] {
            assert!(
                super::validate_catalog_source_url(bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn appearance_projects_valid_choices_and_normalizes_legacy_records() {
        let mut values = get_default_settings();
        for (key, choice) in super::appearance(&values) {
            assert_eq!(choice.value, values[key]);
            for value in choice.options {
                super::validate_appearance(key, value).unwrap();
            }
            assert!(super::validate_appearance(key, "invalid").is_err());
        }
        values.insert("theme".into(), "bad".into());
        values.insert("font_size".into(), "large".into());
        let display = super::appearance(&values);
        assert_eq!(display["theme"].value, "system");
        assert_eq!(display["font_size"].value, "16");
        assert!(!display.contains_key("active_mirror"));
        assert!(super::validate_appearance("ui_scale", "16").is_err());
    }

    #[test]
    fn other_keys_are_not_value_validated() {
        assert!(validate_setting_value("theme", "anything").is_ok());
    }

    #[test]
    fn ui_setting_keys_pass_gate() {
        for key in [
            "portable_dir",
            "shared_dir",
            "download_dir",
            "custom_scan_dirs",
            "launch_on_startup",
            "update_frequency",
        ] {
            assert_eq!(is_managed_setting_key(key), cfg!(yezi_desktop), "{key}");
        }
        // 白名单与默认键集同源：全部默认键必然放行（抽 commonly written 的代表）。
        for key in [
            "theme",
            "language",
            "ui_scale",
            "font_size",
            "active_mirror",
            "detail_cache_ttl_minutes",
            "catalog_source_urls",
            "watch_notify_frequency",
            "show_custom",
            "enable_local_affinity",
            "enable_github_affinity",
            "strict_errors",
        ] {
            assert!(is_managed_setting_key(key), "{} 应当在白名单内", key);
        }
    }

    #[test]
    fn ui_preferences_do_not_reappear_in_the_project_config() {
        let baseline: toml::Table = include_str!("../../../../config/yezi.toml")
            .parse()
            .unwrap();
        for (key, default) in MANAGED_SETTING_DEFS {
            if !matches!(default, super::SettingDefault::FromConfig(_)) {
                for (section, fields) in &baseline {
                    assert!(
                        fields.get(*key).is_none(),
                        "重复的用户设置: {section}.{key}"
                    );
                }
            }
        }
    }

    #[test]
    fn managed_keys_match_default_settings_exactly() {
        use std::collections::BTreeSet;
        let defaults = get_default_settings();
        let from_defaults: BTreeSet<&str> = defaults.keys().map(String::as_str).collect();
        let managed: BTreeSet<&str> = MANAGED_SETTING_DEFS.iter().map(|(k, _)| *k).collect();
        assert_eq!(managed.len(), MANAGED_SETTING_DEFS.len(), "白名单含重复键");
        assert_eq!(managed, from_defaults);
    }

    #[test]
    fn credential_and_foreign_keys_rejected() {
        // 凭据/用户键不得经通用设置面写读；任意其他键同样拒绝。
        for key in [
            "github_oauth_token",
            "github_oauth_user",
            "github_oauth_client_id",
            "github_token",
            "catalog_source_url",
            "",
            "theme; DROP TABLE user_settings",
        ] {
            assert!(!is_managed_setting_key(key), "{} 应当被白名单拒绝", key);
        }
    }

    #[test]
    fn save_setting_active_mirror_syncs_in_memory_mirror_manager() {
        let state = crate::AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::with_items(vec![]),
        );
        assert_eq!(state.mirror.lock().unwrap().active_mirror_prefix(), None);
        super::save_setting_inner(&state, "active_mirror", "ghproxy").unwrap();
        let expected_mirror = crate::mirror::DEFAULT_GH_PROXY.to_string();
        assert_eq!(
            state
                .mirror
                .lock()
                .unwrap()
                .active_mirror_prefix()
                .as_deref(),
            Some(expected_mirror.as_str())
        );
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_setting("active_mirror")
                .unwrap()
                .as_deref(),
            Some(expected_mirror.as_str())
        );
        super::save_setting_inner(&state, "active_mirror", "https://mirror.example.com").unwrap();
        assert_eq!(
            state
                .mirror
                .lock()
                .unwrap()
                .active_mirror_prefix()
                .as_deref(),
            Some("https://mirror.example.com")
        );
        super::save_setting_inner(&state, "active_mirror", "direct").unwrap();
        assert_eq!(state.mirror.lock().unwrap().active_mirror_prefix(), None);
    }

    #[cfg(not(yezi_desktop))]
    #[test]
    fn custom_scan_dirs_setting_is_unavailable() {
        for value in ["[]", "not-json"] {
            assert!(super::prepared_setting_value("custom_scan_dirs", value).is_err());
        }
    }

    #[cfg(yezi_desktop)]
    #[test]
    fn custom_scan_dirs_setting_is_validated_on_save() {
        assert!(validate_setting_value("custom_scan_dirs", r#"["C:\\"]"#).is_err());
        assert!(validate_setting_value("custom_scan_dirs", "not-json").is_err());
        assert!(validate_setting_value("custom_scan_dirs", r#"["D:\\Tools"]"#).is_ok());
    }
}
