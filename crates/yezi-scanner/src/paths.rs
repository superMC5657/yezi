//! 桌面端环境变量展开与用户/便携目录解析（`yezi-scanner` 桌面层）。

use std::path::{Path, PathBuf};

pub use yezi_model::path_utils::{clean_portable_binary_name, is_windows_network_path};
use yezi_model::path_utils::{
    fresh_dir_names, hashed_dir_name, placement_dir_names, portable_dir_name, PortableManifest,
    YEZI_MANIFEST_FILE,
};

/// 获取当前系统用户的主目录（跨平台：Windows: USERPROFILE / HOMEDRIVE+HOMEPATH；Unix: HOME）。
pub fn user_home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let p = PathBuf::from(profile);
            if p.exists() {
                return Some(p);
            }
        }
        if let (Ok(drive), Ok(path)) = (std::env::var("HOMEDRIVE"), std::env::var("HOMEPATH")) {
            let p = PathBuf::from(format!("{drive}{path}"));
            if p.exists() {
                return Some(p);
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// 默认下载安装包位置：统一为各操作系统的用户下载文件夹 `~/Downloads`。
pub fn default_download_dir() -> PathBuf {
    if let Some(home) = user_home_dir() {
        return home.join("Downloads");
    }
    std::env::temp_dir().join("Downloads")
}

pub fn expand_env_path(path_str: &str) -> PathBuf {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return default_download_dir();
    }

    if trimmed == "~" {
        return user_home_dir().unwrap_or_else(default_download_dir);
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(home) = user_home_dir() {
            let sub_path: PathBuf = rest.split(['/', '\\']).collect();
            return home.join(sub_path);
        }
    }

    let mut expanded = trimmed.to_string();
    #[cfg(target_os = "windows")]
    {
        if expanded.contains('%') {
            if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
                expanded = expanded.replace("%LOCALAPPDATA%", &local_app_data);
            }
            if let Ok(user_profile) = std::env::var("USERPROFILE") {
                expanded = expanded.replace("%USERPROFILE%", &user_profile);
            }
            if let Ok(temp) = std::env::var("TEMP") {
                expanded = expanded.replace("%TEMP%", &temp);
            }
            if let Ok(appdata) = std::env::var("APPDATA") {
                expanded = expanded.replace("%APPDATA%", &appdata);
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if expanded.starts_with("$HOME") {
            if let Ok(home) = std::env::var("HOME") {
                expanded = expanded.replacen("$HOME", &home, 1);
            }
        }
    }

    PathBuf::from(expanded)
}

/// 平台默认便携应用根目录（不含具体 `<owner>-<repo>` 子目录）。
pub fn default_portable_base_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(app_data) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(app_data).join("Programs").join("yezi-apps");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join("Applications").join("yezi-apps");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("bin")
                .join("yezi-apps");
        }
    }

    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        PathBuf::from(home).join(".yezi-apps")
    } else {
        std::env::temp_dir().join("yezi-apps")
    }
}

/// 便携版根目录：`custom_base` 为空时取平台默认目录。
pub fn portable_base_dir(custom_base: Option<&str>) -> PathBuf {
    match custom_base.map(str::trim).filter(|base| !base.is_empty()) {
        Some(base) => expand_env_path(base),
        None => default_portable_base_dir(),
    }
}

/// 共享目录的默认值：`uv`、`pipx` 等工具放置命令行程序的用户目录。
pub const DEFAULT_SHARED_DIR: &str = "~/.local/bin";

/// 共享目录：`custom` 为空时取 [`DEFAULT_SHARED_DIR`]。
pub fn shared_dir(custom: Option<&str>) -> PathBuf {
    expand_env_path(
        custom
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .unwrap_or(DEFAULT_SHARED_DIR),
    )
}

/// `app_id` 新装时首选的便携文件夹。
pub fn portable_app_dir(app_id: &str, custom_base: Option<&str>) -> PathBuf {
    portable_base_dir(custom_base).join(portable_dir_name(app_id))
}

/// 不跟随目录或清单本身的链接，大小限制与安装器一致。
pub fn portable_manifest(dir: &Path) -> Option<PortableManifest> {
    use std::io::Read;
    let path = dir.join(YEZI_MANIFEST_FILE);
    if !crate::scan_io::plain_dir(dir) || !crate::scan_io::plain_file(&path) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    const LIMIT: u64 = 64 * 1024 * 1024;
    if file.metadata().ok()?.len() > LIMIT {
        return None;
    }
    serde_json::from_reader(std::io::BufReader::new(file.take(LIMIT))).ok()
}

/// 短目录名会碰撞，只有清单中的完整 ID 可以证明它属于当前应用。
pub fn id_bound_dirs(app_id: &str, custom_base: Option<&str>) -> Vec<PathBuf> {
    let base = portable_base_dir(custom_base);
    let mut dirs: Vec<_> = fresh_dir_names(app_id)
        .into_iter()
        .map(|name| base.join(name))
        .filter(|dir| portable_manifest(dir).is_some_and(|m| m.identifies(app_id, dir)))
        .collect();
    if app_id.contains('/') {
        let legacy = base.join(hashed_dir_name(app_id));
        if !legacy.join(YEZI_MANIFEST_FILE).exists()
            || portable_manifest(&legacy).is_some_and(|m| m.identifies(app_id, &legacy))
        {
            dirs.push(legacy);
        }
    }
    dirs
}

/// `app_id` 的便携安装可能在用的全部文件夹（见 [`placement_dir_names`]）。
pub fn placement_dirs(app_id: &str, custom_base: Option<&str>) -> Vec<PathBuf> {
    let base = portable_base_dir(custom_base);
    placement_dir_names(app_id)
        .into_iter()
        .map(|name| base.join(name))
        .collect()
}
