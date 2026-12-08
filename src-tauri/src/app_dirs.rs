//! 应用配置目录解析与旧目录迁移：
//! - 所有平台统一将配置、SQLite、图标/资源缓存与日志目录存放在配置目录（`app_config_dir`）；
//! - WebView 运行目录（Windows `%LOCALAPPDATA%/com.yezi.app`、Linux `$XDG_DATA_HOME/com.yezi.app`）仅保留 WebView 缓存。

use std::path::{Path, PathBuf};

pub const IDENTIFIER: &str = "com.yezi.app";

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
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

#[cfg(target_os = "linux")]
fn xdg_or_home(env_key: &str, home_sub: &[&str]) -> Option<PathBuf> {
    if let Some(p) = non_empty_env_path(env_key).filter(|p| p.is_absolute()) {
        return Some(p);
    }
    let mut base = non_empty_env_path("HOME")?;
    for seg in home_sub {
        base.push(seg);
    }
    Some(base)
}

/// 解析默认配置目录（与 `app.path().app_config_dir()` 使用一致的系统目录解析）：
/// - Windows: `FOLDERID_RoamingAppData\com.yezi.app`（`%APPDATA%` 作兜底）
/// - macOS: `~/Library/Application Support/com.yezi.app`
/// - Linux: `$XDG_CONFIG_HOME/com.yezi.app` 或 `~/.config/com.yezi.app`
pub fn resolve_default_config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(app_data) =
            windows_known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_RoamingAppData)
                .or_else(|| non_empty_env_path("APPDATA"))
        {
            return app_data.join(IDENTIFIER);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = non_empty_env_path("HOME") {
            return home
                .join("Library")
                .join("Application Support")
                .join(IDENTIFIER);
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(cfg) = xdg_or_home("XDG_CONFIG_HOME", &[".config"]) {
            return cfg.join(IDENTIFIER);
        }
    }

    if let Some(home) = non_empty_env_path("HOME").or_else(|| non_empty_env_path("USERPROFILE")) {
        home.join(format!(".{}", IDENTIFIER))
    } else {
        std::env::temp_dir().join(IDENTIFIER)
    }
}

/// 解析历史上可能混放应用数据的旧目录（仅 Linux 存在与配置目录分离的 `XDG_DATA_HOME`）。
fn resolve_legacy_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        xdg_or_home("XDG_DATA_HOME", &[".local", "share"]).map(|p| p.join(IDENTIFIER))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// 解析历史 `app_log_dir()` 路径，供首次启动静默迁出日志至 `<配置目录>/logs`。
fn resolve_legacy_log_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        windows_known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)
            .or_else(|| non_empty_env_path("LOCALAPPDATA"))
            .map(|p| p.join(IDENTIFIER).join("logs"))
    }
    #[cfg(target_os = "macos")]
    {
        non_empty_env_path("HOME").map(|p| p.join("Library").join("Logs").join(IDENTIFIER))
    }
    #[cfg(target_os = "linux")]
    {
        xdg_or_home("XDG_DATA_HOME", &[".local", "share"]).map(|p| p.join(IDENTIFIER).join("logs"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        None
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

/// 启动期幂等迁移：
/// 1. 若旧数据目录与配置目录不同（Linux），仅迁出 `config.toml`、`yezi.db*`、`icons/`、`cache/`，保留同目录下的 WebView 缓存；
/// 2. 将历史日志目录中的日志文件迁至 `<配置目录>/logs`，空目录随手清理。
pub fn migrate_legacy_dirs() {
    let config_dir = resolve_default_config_dir();
    migrate_legacy_dirs_with(
        resolve_legacy_data_dir().as_deref(),
        resolve_legacy_log_dir().as_deref(),
        &config_dir,
    );
}

fn migrate_legacy_dirs_with(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_config_dir_ending_with_identifier() {
        let dir = resolve_default_config_dir();
        let s = dir.to_string_lossy();
        assert!(s.ends_with(IDENTIFIER) || s.ends_with(&format!(".{IDENTIFIER}")));
    }

    #[test]
    fn migrates_yezi_data_and_logs_while_preserving_webview_cache() {
        let root = tempfile::tempdir().unwrap();
        let legacy_data = root.path().join("local_share").join(IDENTIFIER);
        let legacy_logs = legacy_data.join("logs");
        let config_dir = root.path().join("config").join(IDENTIFIER);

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
        std::fs::write(legacy_logs.join("YeZi.log"), b"log-line\n").unwrap();

        migrate_legacy_dirs_with(Some(&legacy_data), Some(&legacy_logs), &config_dir);

        // WebView 缓存留在原位
        assert!(legacy_data.join("EBWebView").join("Cache.bin").is_file());
        // 业务数据与日志已迁入配置目录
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
            std::fs::read(config_dir.join("logs").join("YeZi.log")).unwrap(),
            b"log-line\n"
        );
        // 旧路径已迁出并清理空 logs 目录
        assert!(!legacy_data.join("yezi.db").exists());
        assert!(!legacy_data.join("icons").exists());
        assert!(!legacy_data.join("cache").exists());
        assert!(!legacy_logs.exists());
    }

    #[test]
    fn migration_merges_into_preexisting_empty_or_partial_target_dirs() {
        let root = tempfile::tempdir().unwrap();
        let legacy_data = root.path().join("local_share").join(IDENTIFIER);
        let config_dir = root.path().join("config").join(IDENTIFIER);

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
        std::fs::write(legacy_logs.join("YeZi.log"), b"old-log").unwrap();
        std::fs::write(legacy_logs.join("YeZi_old.log"), b"archived").unwrap();
        std::fs::write(config_dir.join("logs").join("YeZi.log"), b"new-log").unwrap();

        migrate_legacy_dirs_with(None, Some(&legacy_logs), &config_dir);

        assert_eq!(
            std::fs::read(config_dir.join("logs").join("YeZi.log")).unwrap(),
            b"new-log"
        );
        assert_eq!(
            std::fs::read(config_dir.join("logs").join("YeZi_old.log")).unwrap(),
            b"archived"
        );
        assert!(legacy_logs.join("YeZi.log").is_file());
    }
}
