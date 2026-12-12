//! 跨模块纯路径与便携文件名清洗工具（无数据库、无网络、无 OS 原生 API）。

use std::path::{Path, PathBuf};

/// 获取当前系统用户的主目录（跨平台：Windows: USERPROFILE / HOMEDRIVE+HOMEPATH；Unix: HOME）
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
            let p = PathBuf::from(format!("{}{}", drive, path));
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

/// 默认下载安装包位置：统一为各操作系统的用户下载文件夹 `~/Downloads`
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

/// 将 canonical id 中的 `/` 折叠为 `-` 并过滤危险字符，生成安全的安装目录名。
pub fn sanitize_dir_name(app_id: &str) -> String {
    let safe_id: String = app_id
        .chars()
        .map(|c| if c == '/' { '-' } else { c })
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect();
    if safe_id.is_empty() || safe_id.starts_with('.') {
        "app".to_string()
    } else {
        safe_id
    }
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

pub fn dirs_or_fallback(app_id: &str) -> PathBuf {
    default_portable_base_dir().join(sanitize_dir_name(app_id))
}

pub fn dirs_or_fallback_with_base(app_id: &str, custom_base: Option<&str>) -> PathBuf {
    let clean_id = sanitize_dir_name(app_id);

    if let Some(base) = custom_base {
        let trimmed = base.trim();
        if !trimmed.is_empty() {
            let expanded_base = expand_env_path(trimmed);
            return expanded_base.join(&clean_id);
        }
    }

    dirs_or_fallback(app_id)
}

/// 判断原始路径串是否为 Windows UNC / 扩展网络路径（`\\server\share`、`//server/share`、`\\?\UNC\...`）。
pub fn is_windows_network_path(raw: &str) -> bool {
    let s = raw.trim().replace('/', "\\");
    if !s.starts_with(r"\\") {
        return false;
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) => {
            let b = rest.as_bytes();
            !(b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        }
        None => true,
    }
}

const BINARY_PLATFORM_TOKENS: &[&str] = &[
    "x86_64",
    "x86-64",
    "gnueabihf",
    "musleabihf",
    "musleabi",
    "aarch64",
    "riscv64",
    "ppc64le",
    "darwin",
    "macos",
    "linux",
    "armv7l",
    "armv7",
    "armhf",
    "arm64",
    "amd64",
    "s390x",
    "i686",
    "i386",
    "ia32",
    "musl",
    "osx",
];

const BINARY_AMBIGUOUS_TOKENS: &[&str] = &[
    "universal",
    "unknown",
    "apple",
    "glibc",
    "static",
    "unix",
    "mac",
    "x86",
    "x64",
    "arm",
    "gnu",
    "pc",
];

const WINDOWS_BINARY_EXTRA_TOKENS: &[&str] = &[
    "windows", "win64", "win32", "win", "msvc", "mingw", "x64", "x86", "arm",
];

fn suffix_token_sep_idx(lower: &str, tok: &str) -> Option<usize> {
    if !lower.ends_with(tok) || lower.len() <= tok.len() {
        return None;
    }
    let sep_idx = lower.len() - tok.len() - 1;
    matches!(lower.as_bytes()[sep_idx], b'-' | b'_' | b'.').then_some(sep_idx)
}

fn is_version_suffix_token(tok_lower: &str) -> bool {
    let body = tok_lower.strip_prefix('v').unwrap_or(tok_lower);
    let parts: Vec<&str> = body.split('.').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// 剥离单文件二进制末尾的平台、架构、libc 与版本号后缀（如 `herdr-linux-aarch64` -> `herdr`、
/// `jbgit-v1.2.3-windows-amd64.exe` -> `jbgit.exe`），仅保留安全单段文件名；若剥离后为空则回退原文件名。
pub fn clean_portable_binary_name(raw_filename: &str) -> String {
    let base = Path::new(raw_filename.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .replace(['/', '\\'], "");
    if base.is_empty() || base == "." || base == ".." {
        return "app".to_string();
    }

    let has_exe_ext = base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".exe");
    let stem = if has_exe_ext {
        &base[..base.len() - 4]
    } else {
        base.as_str()
    };

    let mut cur = stem;
    let mut stripped_platform = false;
    loop {
        let lower = cur.to_ascii_lowercase();
        let mut stripped_len: Option<usize> = None;

        let platform_hit = BINARY_PLATFORM_TOKENS
            .iter()
            .find_map(|tok| suffix_token_sep_idx(&lower, tok))
            .or_else(|| {
                if has_exe_ext {
                    WINDOWS_BINARY_EXTRA_TOKENS
                        .iter()
                        .find_map(|tok| suffix_token_sep_idx(&lower, tok))
                } else {
                    None
                }
            });
        if platform_hit.is_some() {
            stripped_len = platform_hit;
            stripped_platform = true;
        } else if let Some(sep_idx) = BINARY_AMBIGUOUS_TOKENS
            .iter()
            .find_map(|tok| suffix_token_sep_idx(&lower, tok))
        {
            let prev_is_platform = lower[..sep_idx]
                .rsplit(['-', '_', '.'])
                .next()
                .is_some_and(|prev| BINARY_PLATFORM_TOKENS.contains(&prev));
            if stripped_platform || prev_is_platform {
                stripped_len = Some(sep_idx);
                stripped_platform = true;
            }
        }

        if stripped_len.is_none() {
            if let Some(sep_idx) = lower.rfind(['-', '_']) {
                let tail = &lower[sep_idx + 1..];
                if is_version_suffix_token(tail) {
                    stripped_len = Some(sep_idx);
                }
            }
        }

        match stripped_len {
            Some(idx) if !cur[..idx].is_empty() => cur = &cur[..idx],
            _ => break,
        }
    }

    if has_exe_ext {
        format!("{cur}.exe")
    } else {
        cur.to_string()
    }
}
