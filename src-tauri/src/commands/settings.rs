use crate::AppState;
use std::collections::HashMap;
use tauri::State;

enum SettingDefault {
    Static(&'static str),
    FromConfig(fn(&crate::config::ProjectConfig) -> String),
}

/// 受管设置键与默认值定义表（读写白名单同源）；凭据键由 oauth 模块独立路径读写。
const MANAGED_SETTING_DEFS: &[(&str, SettingDefault)] = &[
    ("theme", SettingDefault::Static("system")),
    ("language", SettingDefault::Static("zh-CN")),
    ("ui_scale", SettingDefault::Static("100")),
    ("font_size", SettingDefault::Static("14")),
    (
        "portable_dir",
        SettingDefault::Static("%LOCALAPPDATA%\\Programs\\z-store-apps"),
    ),
    ("download_dir", SettingDefault::Static("~/Downloads")),
    ("custom_scan_dirs", SettingDefault::Static("[]")),
    ("active_mirror", SettingDefault::Static("ghproxy")),
    ("launch_on_startup", SettingDefault::Static("false")),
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
    (
        "catalog_source_url",
        SettingDefault::FromConfig(|cfg| cfg.catalog.default_source_url.clone()),
    ),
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
            SettingDefault::Static(s) => (*s).to_string(),
            SettingDefault::FromConfig(f) => f(cfg),
        };
        map.insert((*key).to_string(), value);
    }
    map
}

fn is_managed_setting_key(key: &str) -> bool {
    MANAGED_SETTING_DEFS.iter().any(|(k, _)| *k == key)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> crate::AppResult<HashMap<String, String>> {
    let db = state.db()?;
    let db_settings = db.get_all_settings()?;

    let mut map = get_default_settings();

    for (k, v) in db_settings {
        if is_managed_setting_key(&k) && !v.trim().is_empty() {
            map.insert(k, v);
        }
    }

    Ok(map)
}

#[cfg(target_os = "windows")]
pub fn sync_launch_on_startup(enabled: bool) {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run_path = std::path::Path::new("Software")
        .join("Microsoft")
        .join("Windows")
        .join("CurrentVersion")
        .join("Run");

    if let Ok((key, _)) = hkcu.create_subkey_with_flags(&run_path, KEY_ALL_ACCESS) {
        if enabled {
            if let Ok(exe_path) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe_path.to_string_lossy());
                let _ = key.set_value("ZStore", &cmd);
            }
        } else {
            let _ = key.delete_value("ZStore");
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_launch_on_startup(_enabled: bool) {}

/// 收录清单源校验：空串（回退默认源）、带主机且无内嵌凭据的 `http(s)://` URL、
/// `file://` 或本地路径；拒绝其它协议与 Windows 网络路径（UNC 读取会触发 SMB/NTLM 外泄）。
fn validate_catalog_source_url(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("收录清单源不得包含控制字符".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let parsed = reqwest::Url::parse(trimmed)
            .map_err(|_| format!("收录清单源不是合法 URL: {}", trimmed))?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("收录清单源不应携带用户凭据（user:pass@host 形态）".to_string());
        }
        if parsed.host_str().is_none_or(str::is_empty) {
            return Err(format!("收录清单源缺少主机名: {}", trimmed));
        }
        return Ok(());
    }
    let local = if lower.starts_with("file://") {
        &trimmed["file://".len()..]
    } else {
        // 其它 `scheme:` 形态一律拒绝；单字母 scheme 即 Windows 盘符（`C:\...`）。
        if let Some(colon) = trimmed.find(':') {
            let scheme = &trimmed[..colon];
            let looks_like_scheme = scheme.len() > 1
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
            if looks_like_scheme {
                return Err(format!("收录清单源不支持 {}: 协议", scheme));
            }
        }
        trimmed
    };
    if super::system::is_windows_network_path(local) {
        return Err(format!("收录清单源不支持网络路径: {}", trimmed));
    }
    Ok(())
}

pub const MAX_CUSTOM_SCAN_DIRS: usize = 20;

fn expand_custom_scan_env_for_check(raw: &str) -> String {
    let base = crate::installer::paths::expand_env_path(raw)
        .to_string_lossy()
        .to_string();
    let mut out = base;
    for var in ["WINDIR", "SystemRoot", "ProgramData"] {
        let token = format!("%{var}%");
        if let Some(pos) = out.to_ascii_lowercase().find(&token.to_ascii_lowercase()) {
            if let Ok(val) = std::env::var(var) {
                let mut replaced = String::with_capacity(out.len() + val.len());
                replaced.push_str(&out[..pos]);
                replaced.push_str(&val);
                replaced.push_str(&out[pos + token.len()..]);
                out = replaced;
            }
        }
    }
    out
}

fn is_drive_or_root_path(path_str: &str) -> bool {
    let s = path_str.trim();
    if s == "/" || s == "\\" {
        return true;
    }
    let stripped = s
        .strip_prefix(r"\\?\")
        .or_else(|| s.strip_prefix("//?/"))
        .unwrap_or(s);
    let bytes = stripped.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &stripped[2..];
        return rest.is_empty() || rest.chars().all(|c| c == '\\' || c == '/');
    }
    false
}

fn is_protected_system_scan_dir(path_str: &str) -> bool {
    let trimmed = path_str.trim();
    let lower_raw = trimmed.to_ascii_lowercase();
    if lower_raw == "%windir%"
        || lower_raw.starts_with("%windir%\\")
        || lower_raw.starts_with("%windir%/")
        || lower_raw == "%systemroot%"
        || lower_raw.starts_with("%systemroot%\\")
        || lower_raw.starts_with("%systemroot%/")
    {
        return true;
    }

    let win = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();

    // Windows 保护目录：<drive>:\windows（含子目录）与 <drive>:\programdata\microsoft（含子目录）
    if let Some(after_drive) = win.get(2..) {
        if win.as_bytes().get(1) == Some(&b':')
            && (after_drive == "\\windows"
                || after_drive.starts_with("\\windows\\")
                || after_drive == "\\programdata\\microsoft"
                || after_drive.starts_with("\\programdata\\microsoft\\"))
        {
            return true;
        }
    }
    if let Ok(windir) = std::env::var("WINDIR") {
        let wd = windir.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
        if !wd.is_empty() && (win == wd || win.starts_with(&format!("{wd}\\"))) {
            return true;
        }
    }

    // Unix 保护目录：/、/bin、/sbin、/usr、/etc、/var、/System、/Library
    let unix_raw = trimmed.replace('\\', "/");
    let unix_trimmed = unix_raw.trim_end_matches('/');
    let unix_norm = if unix_trimmed.is_empty() {
        "/"
    } else {
        unix_trimmed
    };
    let unix_lower = unix_norm.to_ascii_lowercase();
    if matches!(
        unix_lower.as_str(),
        "/" | "/bin" | "/sbin" | "/usr" | "/etc" | "/var" | "/system" | "/library"
    ) {
        return true;
    }
    for prefix in ["/bin/", "/sbin/", "/etc/", "/system/"] {
        if unix_lower.starts_with(prefix) {
            return true;
        }
    }
    false
}

fn normalize_stored_scan_dir(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" || trimmed == "/" {
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches(['/', '\\']);
    if stripped.is_empty() {
        trimmed.to_string()
    } else {
        stripped.to_string()
    }
}

fn scan_dir_dedup_key(normalized: &str) -> String {
    let is_windows_like = cfg!(target_os = "windows")
        || (normalized.len() >= 2
            && normalized.as_bytes()[0].is_ascii_alphabetic()
            && normalized.as_bytes()[1] == b':')
        || normalized.contains('\\');
    if is_windows_like {
        normalized
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    } else {
        normalized.trim_end_matches('/').to_string()
    }
}

/// 校验并归一化自定义本地扫描目录列表：拒绝空串、控制字符、UNC 网络路径、盘符根与系统关键目录，去重并限制 20 条。
pub(crate) fn validate_and_normalize_custom_scan_dirs(
    dirs: &[String],
) -> Result<Vec<String>, String> {
    if dirs.len() > MAX_CUSTOM_SCAN_DIRS {
        return Err(format!(
            "自定义扫描路径最多支持 {} 个目录",
            MAX_CUSTOM_SCAN_DIRS
        ));
    }
    let mut out: Vec<String> = Vec::with_capacity(dirs.len());
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for raw in dirs {
        if raw.chars().any(char::is_control) {
            return Err("自定义扫描路径不得包含控制字符".to_string());
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("自定义扫描路径不能为空".to_string());
        }
        if super::system::is_windows_network_path(trimmed)
            || trimmed.starts_with("//")
            || trimmed.starts_with("\\\\")
        {
            return Err(format!("不支持网络共享路径 (UNC): {}", trimmed));
        }

        let expanded = expand_custom_scan_env_for_check(trimmed);
        if is_drive_or_root_path(trimmed) || is_drive_or_root_path(&expanded) {
            return Err(format!("不允许添加磁盘或文件系统根目录: {}", trimmed));
        }
        if is_protected_system_scan_dir(trimmed) || is_protected_system_scan_dir(&expanded) {
            return Err(format!("不允许添加系统关键目录: {}", trimmed));
        }

        let normalized = normalize_stored_scan_dir(trimmed);
        let key = scan_dir_dedup_key(&normalized);
        if seen.insert(key) {
            out.push(normalized);
        }
    }
    if out.len() > MAX_CUSTOM_SCAN_DIRS {
        return Err(format!(
            "自定义扫描路径最多支持 {} 个目录",
            MAX_CUSTOM_SCAN_DIRS
        ));
    }
    Ok(out)
}

pub(crate) fn parse_and_validate_custom_scan_dirs_json(value: &str) -> Result<Vec<String>, String> {
    if value.chars().any(char::is_control) {
        return Err("custom_scan_dirs 不得包含控制字符".to_string());
    }
    let dirs: Vec<String> = serde_json::from_str(value)
        .map_err(|e| format!("custom_scan_dirs 必须是 JSON 字符串数组: {}", e))?;
    validate_and_normalize_custom_scan_dirs(&dirs)
}

/// 通用设置面的值校验：专用命令自带校验的键在此对齐同一口径，防止经 `save_setting` 或备份导入绕过。
pub(crate) fn validate_setting_value(key: &str, value: &str) -> Result<(), String> {
    match key {
        "active_mirror" => crate::mirror::validate_custom_proxy(value),
        "catalog_source_url" => validate_catalog_source_url(value),
        "custom_scan_dirs" => parse_and_validate_custom_scan_dirs_json(value).map(|_| ()),
        _ => Ok(()),
    }
}

/// 同步内存中的下载镜像状态（供 `save_setting` 与 `import_user_data` 共用；调用时不得持有 `state.db()` 锁）。
pub(crate) fn sync_active_mirror(state: &AppState, mirror_id: &str) {
    if let Ok(mut mirror) = state.mirror.lock() {
        let _ = mirror.set_active_mirror(mirror_id);
    }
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
    validate_setting_value(key, value).map_err(crate::AppError::new)?;
    let value = crate::db::normalize_setting_value(key, value);
    {
        let db = state.db()?;
        db.set_setting(key, &value)?;
    }

    if key == "launch_on_startup" {
        let enabled = value == "true" || value == "1";
        sync_launch_on_startup(enabled);
    } else if key == "active_mirror" {
        sync_active_mirror(state, &value);
    } else if key == "enable_local_affinity" || key == "enable_github_affinity" {
        crate::notify_affinity_updated();
    }

    Ok(true)
}

#[tauri::command]
pub fn save_setting(
    state: State<'_, AppState>,
    key: String,
    value: String,
) -> crate::AppResult<bool> {
    save_setting_inner(&state, &key, &value)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn select_folder(
    default_path: Option<String>,
    title: Option<String>,
) -> crate::AppResult<Option<String>> {
    let res = tokio::task::spawn_blocking(move || {
        let dialog_title = title.unwrap_or_else(|| "选择目录".to_string());
        let mut dialog = rfd::FileDialog::new().set_title(&dialog_title);
        if let Some(ref path_str) = default_path {
            let expanded = crate::installer::expand_env_path(path_str);
            if expanded.exists() {
                dialog = dialog.set_directory(&expanded);
            }
        }
        let folder = dialog.pick_folder();
        folder.map(|p| p.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))?;
    Ok(res)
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
            "",
            "https://example.com/catalog.json",
            "HTTP://localhost:8080/catalog.json",
            "file:///C:/data/catalog.json",
            r"C:\data\catalog.json",
            "/home/me/catalog.json",
            "catalog.json",
        ] {
            assert!(
                validate_setting_value("catalog_source_url", ok).is_ok(),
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
                validate_setting_value("catalog_source_url", bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn other_keys_are_not_value_validated() {
        assert!(validate_setting_value("theme", "anything").is_ok());
    }

    #[test]
    fn ui_setting_keys_pass_gate() {
        // 白名单与默认键集同源：全部默认键必然放行（抽 commonly written 的代表）。
        for key in [
            "theme",
            "language",
            "ui_scale",
            "font_size",
            "portable_dir",
            "download_dir",
            "custom_scan_dirs",
            "active_mirror",
            "launch_on_startup",
            "update_frequency",
            "detail_cache_ttl_minutes",
            "catalog_source_url",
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
            "",
            "theme; DROP TABLE user_settings",
        ] {
            assert!(!is_managed_setting_key(key), "{} 应当被白名单拒绝", key);
        }
    }

    #[test]
    fn save_setting_active_mirror_syncs_in_memory_mirror_manager() {
        let state = crate::AppState {
            db: std::sync::Arc::new(std::sync::Mutex::new(
                crate::db::Database::open_in_memory().unwrap(),
            )),
            catalog: crate::github::CatalogService::with_items(vec![]),
            mirror: std::sync::Mutex::new(crate::mirror::MirrorManager::new()),
            github_token: std::sync::Mutex::new(None),
            sync_lock: tokio::sync::Mutex::new(()),
            startup_catalog_synced: std::sync::atomic::AtomicBool::new(false),
        };
        assert_eq!(state.mirror.lock().unwrap().active_mirror_prefix(), None);
        super::save_setting_inner(&state, "active_mirror", "ghproxy").unwrap();
        assert_eq!(
            state
                .mirror
                .lock()
                .unwrap()
                .active_mirror_prefix()
                .as_deref(),
            Some(crate::mirror::DEFAULT_GH_PROXY)
        );
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_setting("active_mirror")
                .unwrap()
                .as_deref(),
            Some("ghproxy")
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

    #[test]
    fn custom_scan_dirs_validation_rejects_unsafe_paths_and_deduplicates() {
        for bad in [
            r"C:\",
            "D:",
            "/",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\ProgramData\Microsoft\Windows",
            "%WINDIR%",
            "/usr",
            "/bin",
            "/etc",
            "/System",
            "/Library",
            r"\\attacker\share",
            "//attacker/share",
            "",
            "   ",
            "D:\\Apps\u{0}Evil",
        ] {
            assert!(
                super::validate_and_normalize_custom_scan_dirs(&[bad.to_string()]).is_err(),
                "{bad:?} must be rejected"
            );
        }

        let too_many: Vec<String> = (0..21).map(|i| format!(r"D:\Portable\App{i}")).collect();
        assert!(super::validate_and_normalize_custom_scan_dirs(&too_many).is_err());

        let ok = super::validate_and_normalize_custom_scan_dirs(&[
            r" D:\PortableApps\ ".to_string(),
            r"d:/PortableApps".to_string(),
            r"~/bin/".to_string(),
        ])
        .expect("valid paths should normalize and deduplicate");
        assert_eq!(ok, vec![r"D:\PortableApps".to_string(), "~/bin".to_string()]);

        assert!(validate_setting_value("custom_scan_dirs", r#"["C:\\"]"#).is_err());
        assert!(validate_setting_value("custom_scan_dirs", "not-json").is_err());
        assert!(validate_setting_value("custom_scan_dirs", r#"["D:\\Tools"]"#).is_ok());
    }
}
