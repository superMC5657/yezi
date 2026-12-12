//! 应用配置目录解析与旧目录迁移（与 Tauri 稳定版布局一致）：
//! - 所有平台统一将 `config.toml`、`yezi.db`、`icons/`、`cache/` 与 `logs/` 存放在配置目录下；
//! - 启动期幂等迁移历史数据目录（Linux `$XDG_DATA_HOME`）与历史日志目录中的文件。

use crate::config::AppConfig;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// 运行时解析出的关键目录路径集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimePaths {
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub cache_dir: PathBuf,
}

/// 解析平台路径时注入的环境变量快照（用于生产取环境与单测隔离注入）。
/// 使用 `OsStr` 保留 Unix 非 UTF-8 路径，避免 `std::env::var` 静默丢弃非 UTF-8 环境变量。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PlatformEnv<'a> {
    pub app_data: Option<&'a OsStr>,
    pub local_app_data: Option<&'a OsStr>,
    pub xdg_config_home: Option<&'a OsStr>,
    pub xdg_data_home: Option<&'a OsStr>,
    pub home: Option<&'a OsStr>,
    pub user_profile: Option<&'a OsStr>,
}

impl PlatformEnv<'_> {
    fn non_empty(v: Option<&OsStr>) -> Option<&OsStr> {
        let raw = v?;
        if raw.is_empty() {
            return None;
        }
        match raw.to_str() {
            Some(s) => {
                let trimmed = s.trim();
                (!trimmed.is_empty()).then(|| OsStr::new(trimmed))
            }
            None => Some(raw),
        }
    }

    /// 按 XDG 规范校验绝对 Unix 路径（仅接受以 `/` 开头的非空路径，兼容非 UTF-8 字节）。
    fn unix_abs(v: Option<&OsStr>) -> Option<&OsStr> {
        Self::non_empty(v).filter(|p| p.as_encoded_bytes().starts_with(b"/"))
    }
}

pub(crate) struct OwnedPlatformEnv {
    app_data: Option<OsString>,
    local_app_data: Option<OsString>,
    xdg_config_home: Option<OsString>,
    xdg_data_home: Option<OsString>,
    home: Option<OsString>,
    user_profile: Option<OsString>,
}

#[cfg(target_os = "windows")]
fn windows_known_folder(folder_id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Globalization::lstrlenW;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;

    let mut path_ptr: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: `path_ptr` 初始化为空指针；`SHGetKnownFolderPath` 分配的缓冲区在返回后统一由 `CoTaskMemFree` 释放。
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, std::ptr::null_mut(), &mut path_ptr) };
    let out = if hr == 0 && !path_ptr.is_null() {
        let len = unsafe { lstrlenW(path_ptr) }.max(0) as usize;
        let slice = unsafe { std::slice::from_raw_parts(path_ptr, len) };
        let path = PathBuf::from(std::ffi::OsString::from_wide(slice));
        (!path.as_os_str().is_empty()).then_some(path)
    } else {
        None
    };
    if !path_ptr.is_null() {
        unsafe { CoTaskMemFree(path_ptr as *const core::ffi::c_void) };
    }
    out
}

impl OwnedPlatformEnv {
    pub(crate) fn from_process() -> Self {
        #[cfg(target_os = "windows")]
        let app_data =
            windows_known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_RoamingAppData)
                .map(PathBuf::into_os_string)
                .or_else(|| std::env::var_os("APPDATA"));
        #[cfg(not(target_os = "windows"))]
        let app_data = std::env::var_os("APPDATA");

        #[cfg(target_os = "windows")]
        let local_app_data =
            windows_known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)
                .map(PathBuf::into_os_string)
                .or_else(|| std::env::var_os("LOCALAPPDATA"));
        #[cfg(not(target_os = "windows"))]
        let local_app_data = std::env::var_os("LOCALAPPDATA");

        Self {
            app_data,
            local_app_data,
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME"),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
            home: std::env::var_os("HOME"),
            user_profile: std::env::var_os("USERPROFILE"),
        }
    }

    pub(crate) fn as_ref(&self) -> PlatformEnv<'_> {
        PlatformEnv {
            app_data: self.app_data.as_deref(),
            local_app_data: self.local_app_data.as_deref(),
            xdg_config_home: self.xdg_config_home.as_deref(),
            xdg_data_home: self.xdg_data_home.as_deref(),
            home: self.home.as_deref(),
            user_profile: self.user_profile.as_deref(),
        }
    }
}

pub fn is_non_empty_os_str(v: Option<&std::ffi::OsStr>) -> bool {
    v.is_some_and(|s| !s.to_string_lossy().trim().is_empty())
}

pub(crate) fn has_custom_data_dir_env() -> bool {
    is_non_empty_os_str(std::env::var_os("YEZI_DATA_DIR").as_deref())
}

pub(crate) fn normalize_identifier(identifier: &str) -> String {
    let trimmed = identifier.trim();
    if trimmed.is_empty() {
        crate::config::ProjectConfig::default()
            .app
            .effective_identifier()
    } else {
        trimmed.to_string()
    }
}

/// 按 OS 与应用标识解析默认配置目录：
/// - Windows：`%APPDATA%\<id>`
/// - macOS：`~/Library/Application Support/<id>`
/// - Linux：`$XDG_CONFIG_HOME/<id>` 或 `~/.config/<id>`
/// - 回退：`$HOME/.<id>` / `%USERPROFILE%/.<id>` / `temp_dir/<id>`
pub(crate) fn resolve_platform_config_dir_for_os(
    os: &str,
    identifier: &str,
    env: PlatformEnv<'_>,
) -> PathBuf {
    let id = normalize_identifier(identifier);
    match os {
        "windows" => {
            if let Some(dir) = PlatformEnv::non_empty(env.app_data) {
                return PathBuf::from(dir).join(&id);
            }
        }
        "macos" => {
            if let Some(h) = PlatformEnv::non_empty(env.home) {
                return PathBuf::from(h)
                    .join("Library")
                    .join("Application Support")
                    .join(&id);
            }
        }
        "linux" => {
            if let Some(xdg) = PlatformEnv::unix_abs(env.xdg_config_home) {
                return PathBuf::from(xdg).join(&id);
            }
            if let Some(h) = PlatformEnv::non_empty(env.home) {
                return PathBuf::from(h).join(".config").join(&id);
            }
        }
        _ => {}
    }

    if let Some(h) =
        PlatformEnv::non_empty(env.home).or_else(|| PlatformEnv::non_empty(env.user_profile))
    {
        return PathBuf::from(h).join(format!(".{id}"));
    }
    std::env::temp_dir().join(id)
}

/// 按显式 OS 与环境变量快照解析平台默认应用数据目录（与配置目录同域）。
pub fn resolve_platform_app_data_dir_for_os(
    os: &str,
    identifier: &str,
    app_data: Option<&str>,
    xdg_config_home: Option<&str>,
    home: Option<&str>,
    user_profile: Option<&str>,
) -> PathBuf {
    resolve_platform_config_dir_for_os(
        os,
        identifier,
        PlatformEnv {
            app_data: app_data.map(OsStr::new),
            xdg_config_home: xdg_config_home.map(OsStr::new),
            home: home.map(OsStr::new),
            user_profile: user_profile.map(OsStr::new),
            local_app_data: None,
            xdg_data_home: None,
        },
    )
}

/// 按宿主平台与 [`AppConfig`] 有效标识解析默认应用数据目录（`preview` 带 `.preview` 后缀）。
pub fn resolve_platform_app_data_dir(app: &AppConfig) -> PathBuf {
    let env = OwnedPlatformEnv::from_process();
    resolve_platform_config_dir_for_os(
        std::env::consts::OS,
        &app.effective_identifier(),
        env.as_ref(),
    )
}

/// 按当前进程生效通道解析平台默认应用数据目录（`preview` 通道带 `.preview` 后缀）；
/// 不读取外部 `config.toml`，因此不会提前冻结全局配置。
pub fn resolve_default_app_data_dir() -> PathBuf {
    resolve_platform_app_data_dir(&crate::config::active_process_app_config())
}

/// 按 OS 与应用标识解析默认日志目录（`<配置目录>/logs`）。
pub(crate) fn resolve_platform_log_dir_for_os(
    os: &str,
    identifier: &str,
    env: PlatformEnv<'_>,
) -> PathBuf {
    resolve_platform_config_dir_for_os(os, identifier, env).join("logs")
}

/// 解析历史分离数据目录（仅 Linux 曾使用 `$XDG_DATA_HOME/<id>` / `~/.local/share/<id>`）。
pub(crate) fn resolve_legacy_data_dir_for_os(
    os: &str,
    identifier: &str,
    env: PlatformEnv<'_>,
) -> Option<PathBuf> {
    if os != "linux" {
        return None;
    }
    let id = normalize_identifier(identifier);
    if let Some(xdg) = PlatformEnv::unix_abs(env.xdg_data_home) {
        return Some(PathBuf::from(xdg).join(id));
    }
    PlatformEnv::non_empty(env.home).map(|h| PathBuf::from(h).join(".local").join("share").join(id))
}

/// 解析历史默认日志目录，供首次启动静默迁出日志至 `<配置目录>/logs`。
pub(crate) fn resolve_legacy_log_dir_for_os(
    os: &str,
    identifier: &str,
    env: PlatformEnv<'_>,
) -> Option<PathBuf> {
    let id = normalize_identifier(identifier);
    match os {
        "windows" => {
            if let Some(local) = PlatformEnv::non_empty(env.local_app_data) {
                return Some(PathBuf::from(local).join(&id).join("logs"));
            }
            PlatformEnv::non_empty(env.user_profile).map(|profile| {
                PathBuf::from(profile)
                    .join("AppData")
                    .join("Local")
                    .join(&id)
                    .join("logs")
            })
        }
        "macos" => PlatformEnv::non_empty(env.home)
            .map(|h| PathBuf::from(h).join("Library").join("Logs").join(&id)),
        "linux" => resolve_legacy_data_dir_for_os("linux", &id, env).map(|p| p.join("logs")),
        _ => None,
    }
}

/// 原子迁移一组 `(src, dst)` 文件（优先 `rename`，跨卷回退 `copy`），任一步失败则回滚全部已迁移项。
fn move_files_atomically(pairs: &[(PathBuf, PathBuf)]) -> bool {
    move_files_atomically_with(
        pairs,
        |src, dst| std::fs::rename(src, dst),
        |src, dst| std::fs::copy(src, dst).map(|_| ()),
    )
}

fn move_files_atomically_with<R, C>(
    pairs: &[(PathBuf, PathBuf)],
    mut rename_fn: R,
    mut copy_fn: C,
) -> bool
where
    R: FnMut(&Path, &Path) -> std::io::Result<()>,
    C: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    let mut renamed: Vec<(&PathBuf, &PathBuf)> = Vec::new();
    let mut copied: Vec<(&PathBuf, &PathBuf)> = Vec::new();

    for (src, dst) in pairs {
        if !src.is_file() || dst.exists() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                rollback_moved_files(&renamed, &copied);
                return false;
            }
        }
        if rename_fn(src, dst).is_ok() {
            renamed.push((src, dst));
            continue;
        }
        if copy_fn(src, dst).is_ok() {
            copied.push((src, dst));
        } else {
            let _ = std::fs::remove_file(dst);
            rollback_moved_files(&renamed, &copied);
            return false;
        }
    }

    for (src, _) in copied {
        let _ = std::fs::remove_file(src);
    }
    true
}

fn rollback_moved_files(renamed: &[(&PathBuf, &PathBuf)], copied: &[(&PathBuf, &PathBuf)]) {
    for (_, dst) in copied {
        let _ = std::fs::remove_file(dst);
    }
    for (src, dst) in renamed.iter().rev() {
        let _ = std::fs::rename(dst, src);
    }
}

fn move_file_if_missing(src: &Path, dst: &Path) {
    if !src.is_file() || dst.exists() {
        return;
    }
    let _ = move_files_atomically(&[(src.to_path_buf(), dst.to_path_buf())]);
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

/// 将 `src` 目录迁入 `dst`：目标不存在时整目录迁移；目标已存在（含空目录）时按文件不覆盖合并，并清理空的源目录。
fn migrate_dir_merge(src: &Path, dst: &Path) {
    if !src.is_dir() {
        return;
    }
    if !dst.exists() {
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(src, dst).is_ok() {
            return;
        }
        if let (Some(parent), Some(name)) = (dst.parent(), dst.file_name().and_then(|n| n.to_str()))
        {
            let staging = parent.join(format!(".{name}.migrating"));
            let _ = std::fs::remove_dir_all(&staging);
            if copy_dir_recursive(src, &staging).is_ok() && std::fs::rename(&staging, dst).is_ok() {
                let _ = std::fs::remove_dir_all(src);
            } else {
                let _ = std::fs::remove_dir_all(&staging);
            }
            return;
        }
    }

    if !dst.is_dir() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(src) {
        for entry in entries.flatten() {
            let src_path = entry.path();
            let dst_path = dst.join(entry.file_name());
            if src_path.is_dir() {
                migrate_dir_merge(&src_path, &dst_path);
            } else if src_path.is_file() {
                move_file_if_missing(&src_path, &dst_path);
            }
        }
    }
    let _ = std::fs::remove_dir(src);
}

/// 将 SQLite 主库及其 WAL/SHM 伴生文件作为一个整体迁出，避免主库与 WAL 分裂。
fn migrate_sqlite_bundle(src_dir: &Path, dst_dir: &Path) {
    let src_db = src_dir.join("yezi.db");
    let dst_db = dst_dir.join("yezi.db");
    if !src_db.is_file() || dst_db.exists() {
        return;
    }
    let pairs: Vec<(PathBuf, PathBuf)> = ["yezi.db", "yezi.db-wal", "yezi.db-shm"]
        .into_iter()
        .filter_map(|name| {
            let s = src_dir.join(name);
            let d = dst_dir.join(name);
            (s.is_file() && !d.exists()).then_some((s, d))
        })
        .collect();
    let _ = move_files_atomically(&pairs);
}

pub(crate) fn migrate_legacy_dirs_with(
    legacy_data_dir: Option<&Path>,
    legacy_log_dir: Option<&Path>,
    config_dir: &Path,
) {
    if let Some(legacy_data) = legacy_data_dir {
        if legacy_data != config_dir && legacy_data.is_dir() {
            move_file_if_missing(
                &legacy_data.join("config.toml"),
                &config_dir.join("config.toml"),
            );
            migrate_sqlite_bundle(legacy_data, config_dir);
            migrate_dir_merge(&legacy_data.join("icons"), &config_dir.join("icons"));
            migrate_dir_merge(&legacy_data.join("cache"), &config_dir.join("cache"));
        }
    }

    let new_log_dir = config_dir.join("logs");
    if let Some(legacy_logs) = legacy_log_dir {
        if legacy_logs != new_log_dir && legacy_logs.is_dir() {
            if let Ok(entries) = std::fs::read_dir(legacy_logs) {
                for entry in entries.flatten() {
                    let src = entry.path();
                    if src.is_file() {
                        move_file_if_missing(&src, &new_log_dir.join(entry.file_name()));
                    }
                }
            }
            let _ = std::fs::remove_dir(legacy_logs);
        }
    }
}

pub fn migrate_legacy_dirs_for_identifier(
    identifier: &str,
    migrate_data: bool,
    migrate_logs: bool,
) {
    let owned = OwnedPlatformEnv::from_process();
    let env = owned.as_ref();
    let os = std::env::consts::OS;
    let config_dir = resolve_platform_config_dir_for_os(os, identifier, env);
    let legacy_data = migrate_data
        .then(|| resolve_legacy_data_dir_for_os(os, identifier, env))
        .flatten();
    let legacy_logs = migrate_logs
        .then(|| resolve_legacy_log_dir_for_os(os, identifier, env))
        .flatten();
    migrate_legacy_dirs_with(legacy_data.as_deref(), legacy_logs.as_deref(), &config_dir);
}

/// 启动期幂等迁移默认配置目录下的旧版数据与日志；若设置了 `YEZI_DATA_DIR` 覆盖则跳过。
pub fn migrate_legacy_dirs() {
    if has_custom_data_dir_env() {
        return;
    }
    // 不读取外部 `config.toml` 以免在迁移前固化 `GLOBAL_CONFIG`，直接以当前进程生效通道为真源。
    let identifier = crate::config::active_process_app_config().effective_identifier();
    migrate_legacy_dirs_for_identifier(&identifier, true, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_ID: &str = "com.yezi.app.preview";

    #[test]
    fn migrates_yezi_data_and_logs_while_preserving_other_files() {
        let root = tempfile::tempdir().unwrap();
        let legacy_data = root.path().join("local_share").join(TEST_ID);
        let legacy_logs = legacy_data.join("logs");
        let config_dir = root.path().join("config").join(TEST_ID);

        std::fs::create_dir_all(legacy_data.join("EBWebView")).unwrap();
        std::fs::write(legacy_data.join("EBWebView").join("Cache.bin"), b"wv").unwrap();
        std::fs::write(
            legacy_data.join("config.toml"),
            b"[runtime]\nstrict_errors = true\n",
        )
        .unwrap();
        std::fs::write(legacy_data.join("yezi.db"), b"sqlite-main").unwrap();
        std::fs::write(legacy_data.join("yezi.db-wal"), b"sqlite-wal").unwrap();
        std::fs::create_dir_all(legacy_data.join("icons")).unwrap();
        std::fs::write(legacy_data.join("icons").join("a.png"), b"png").unwrap();
        std::fs::create_dir_all(legacy_data.join("cache").join("assets")).unwrap();
        std::fs::write(
            legacy_data.join("cache").join("assets").join("x.png"),
            b"asset",
        )
        .unwrap();
        std::fs::create_dir_all(&legacy_logs).unwrap();
        std::fs::write(legacy_logs.join("yezi.log"), b"log-line\n").unwrap();
        std::fs::write(legacy_logs.join("yezi.log.1"), b"rotated-line\n").unwrap();

        migrate_legacy_dirs_with(Some(&legacy_data), Some(&legacy_logs), &config_dir);

        assert!(legacy_data.join("EBWebView").join("Cache.bin").is_file());
        assert!(config_dir.join("config.toml").is_file());
        assert_eq!(
            std::fs::read(config_dir.join("yezi.db")).unwrap(),
            b"sqlite-main"
        );
        assert_eq!(
            std::fs::read(config_dir.join("yezi.db-wal")).unwrap(),
            b"sqlite-wal"
        );
        assert!(config_dir.join("icons").join("a.png").is_file());
        assert!(config_dir
            .join("cache")
            .join("assets")
            .join("x.png")
            .is_file());
        assert_eq!(
            std::fs::read(config_dir.join("logs").join("yezi.log")).unwrap(),
            b"log-line\n"
        );
        assert_eq!(
            std::fs::read(config_dir.join("logs").join("yezi.log.1")).unwrap(),
            b"rotated-line\n"
        );
        assert!(!legacy_data.join("yezi.db").exists());
        assert!(!legacy_data.join("icons").exists());
        assert!(!legacy_data.join("cache").exists());
        assert!(!legacy_logs.exists());
    }

    #[test]
    fn migration_merges_into_preexisting_empty_or_partial_target_dirs() {
        let root = tempfile::tempdir().unwrap();
        let legacy_data = root.path().join("local_share").join(TEST_ID);
        let config_dir = root.path().join("config").join(TEST_ID);

        std::fs::create_dir_all(legacy_data.join("icons")).unwrap();
        std::fs::write(legacy_data.join("icons").join("old.png"), b"old").unwrap();
        std::fs::write(legacy_data.join("icons").join("keep.png"), b"stale").unwrap();
        std::fs::create_dir_all(legacy_data.join("cache").join("assets")).unwrap();
        std::fs::write(
            legacy_data.join("cache").join("assets").join("a.png"),
            b"asset",
        )
        .unwrap();

        std::fs::create_dir_all(config_dir.join("icons")).unwrap();
        std::fs::write(config_dir.join("icons").join("keep.png"), b"fresh").unwrap();
        std::fs::create_dir_all(config_dir.join("cache")).unwrap();

        migrate_legacy_dirs_with(Some(&legacy_data), None, &config_dir);

        assert_eq!(
            std::fs::read(config_dir.join("icons").join("old.png")).unwrap(),
            b"old"
        );
        assert_eq!(
            std::fs::read(config_dir.join("icons").join("keep.png")).unwrap(),
            b"fresh"
        );
        assert_eq!(
            std::fs::read(config_dir.join("cache").join("assets").join("a.png")).unwrap(),
            b"asset"
        );
        assert!(!legacy_data.join("icons").join("old.png").exists());
        assert!(!legacy_data.join("cache").exists());
    }

    #[test]
    fn atomic_bundle_move_rolls_back_all_files_on_partial_failure() {
        let root = tempfile::tempdir().unwrap();
        let src_dir = root.path().join("src");
        let dst_dir = root.path().join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let src_db = src_dir.join("yezi.db");
        let dst_db = dst_dir.join("yezi.db");
        let src_wal = src_dir.join("yezi.db-wal");
        let dst_wal = dst_dir.join("yezi.db-wal");
        std::fs::write(&src_db, b"main").unwrap();
        std::fs::write(&src_wal, b"wal").unwrap();

        let ok = move_files_atomically_with(
            &[(src_db.clone(), dst_db.clone()), (src_wal.clone(), dst_wal)],
            |src, dst| {
                if src.ends_with("yezi.db") {
                    std::fs::rename(src, dst)
                } else {
                    Err(std::io::Error::other(
                        "simulated cross-device rename failure",
                    ))
                }
            },
            |_, _| Err(std::io::Error::other("simulated cross-device copy failure")),
        );

        assert!(!ok);
        assert_eq!(std::fs::read(&src_db).unwrap(), b"main");
        assert_eq!(std::fs::read(&src_wal).unwrap(), b"wal");
        assert!(!dst_db.exists());
    }

    #[test]
    fn migration_does_not_overwrite_existing_config_dir_files() {
        let root = tempfile::tempdir().unwrap();
        let legacy_logs = root.path().join("local_app_data").join("logs");
        let config_dir = root.path().join("roaming_config");

        std::fs::create_dir_all(&legacy_logs).unwrap();
        std::fs::create_dir_all(config_dir.join("logs")).unwrap();
        std::fs::write(legacy_logs.join("yezi.log"), b"old-log").unwrap();
        std::fs::write(legacy_logs.join("yezi.log.1"), b"archived").unwrap();
        std::fs::write(config_dir.join("logs").join("yezi.log"), b"new-log").unwrap();

        migrate_legacy_dirs_with(None, Some(&legacy_logs), &config_dir);

        assert_eq!(
            std::fs::read(config_dir.join("logs").join("yezi.log")).unwrap(),
            b"new-log"
        );
        assert_eq!(
            std::fs::read(config_dir.join("logs").join("yezi.log.1")).unwrap(),
            b"archived"
        );
        assert!(legacy_logs.join("yezi.log").is_file());
    }

    #[test]
    fn resolves_legacy_data_and_log_dirs_per_os() {
        let win_env = PlatformEnv {
            app_data: Some(OsStr::new(r"C:\Users\alice\AppData\Roaming")),
            local_app_data: Some(OsStr::new(r"C:\Users\alice\AppData\Local")),
            ..Default::default()
        };
        assert_eq!(
            resolve_legacy_data_dir_for_os("windows", TEST_ID, win_env),
            None
        );
        assert_eq!(
            resolve_legacy_log_dir_for_os("windows", TEST_ID, win_env),
            Some(
                PathBuf::from(r"C:\Users\alice\AppData\Local")
                    .join(TEST_ID)
                    .join("logs")
            )
        );
        assert_eq!(
            resolve_platform_log_dir_for_os("windows", TEST_ID, win_env),
            PathBuf::from(r"C:\Users\alice\AppData\Roaming")
                .join(TEST_ID)
                .join("logs")
        );

        let mac_env = PlatformEnv {
            home: Some(OsStr::new("/Users/alice")),
            ..Default::default()
        };
        assert_eq!(
            resolve_legacy_data_dir_for_os("macos", TEST_ID, mac_env),
            None
        );
        assert_eq!(
            resolve_legacy_log_dir_for_os("macos", TEST_ID, mac_env),
            Some(PathBuf::from("/Users/alice/Library/Logs").join(TEST_ID))
        );
        assert_eq!(
            resolve_platform_log_dir_for_os("macos", TEST_ID, mac_env),
            PathBuf::from("/Users/alice/Library/Application Support")
                .join(TEST_ID)
                .join("logs")
        );

        let linux_env = PlatformEnv {
            xdg_config_home: Some(OsStr::new("/tmp/cfg")),
            xdg_data_home: Some(OsStr::new("/tmp/data")),
            home: Some(OsStr::new("/home/alice")),
            ..Default::default()
        };
        assert_eq!(
            resolve_legacy_data_dir_for_os("linux", TEST_ID, linux_env),
            Some(PathBuf::from("/tmp/data").join(TEST_ID))
        );
        assert_eq!(
            resolve_legacy_log_dir_for_os("linux", TEST_ID, linux_env),
            Some(PathBuf::from("/tmp/data").join(TEST_ID).join("logs"))
        );
        assert_eq!(
            resolve_platform_log_dir_for_os("linux", TEST_ID, linux_env),
            PathBuf::from("/tmp/cfg").join(TEST_ID).join("logs")
        );

        let relative_xdg_env = PlatformEnv {
            xdg_config_home: Some(OsStr::new("relative/cfg")),
            xdg_data_home: Some(OsStr::new("relative/data")),
            home: Some(OsStr::new("/home/alice")),
            ..Default::default()
        };
        assert_eq!(
            resolve_platform_config_dir_for_os("linux", TEST_ID, relative_xdg_env),
            PathBuf::from("/home/alice/.config").join(TEST_ID)
        );
        assert_eq!(
            resolve_legacy_data_dir_for_os("linux", TEST_ID, relative_xdg_env),
            Some(PathBuf::from("/home/alice/.local/share").join(TEST_ID))
        );

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let raw_cfg = OsStr::from_bytes(b"/tmp/\xffcfg");
            let non_utf8_env = PlatformEnv {
                xdg_config_home: Some(raw_cfg),
                home: Some(OsStr::new("/home/alice")),
                ..Default::default()
            };
            assert_eq!(
                resolve_platform_config_dir_for_os("linux", TEST_ID, non_utf8_env),
                PathBuf::from(raw_cfg).join(TEST_ID)
            );
        }
    }
}
