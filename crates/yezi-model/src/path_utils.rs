//! 跨模块纯路径与便携文件名清洗工具（零 IO、零环境变量、无数据库、无网络、无 OS 原生 API）。

use std::path::Path;

/// The directory name bound to the whole canonical ID, used when the
/// repository-named directory is already taken. Legacy names are discovery hints only.
pub fn sanitize_dir_name(app_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let id = crate::canonical_lookup_id(app_id);
    let label = legacy_dir_name(&id);
    if !id.contains('/') {
        return label;
    }
    let short: String = label.chars().take(42).collect();
    format!("{}-{}", short, hex::encode(Sha256::digest(id.as_bytes())))
}

/// The repository name as a directory name (`herdrdev/herdr` -> `herdr`), or
/// `None` when it cannot name a directory safely on every platform.
pub fn repo_dir_name(app_id: &str) -> Option<String> {
    let repo = app_id.trim().rsplit('/').next().unwrap_or_default();
    let name: String = repo
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect();
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    (!name.is_empty() && !name.starts_with('.') && !name.ends_with('.') && !reserved)
        .then_some(name)
}

/// Directory names a YeZi placement of `app_id` may use, preferred first: the
/// repository name, then the ID-bound name for when the first is taken.
pub fn placement_dir_names(app_id: &str) -> Vec<String> {
    let unique = sanitize_dir_name(app_id);
    match repo_dir_name(app_id) {
        Some(short) if !short.eq_ignore_ascii_case(&unique) => vec![short, unique],
        _ => vec![unique],
    }
}

/// Whether `name` is one of [`placement_dir_names`]. The repository name is
/// shared across owners, so callers must also hold a receipt binding the directory.
pub fn is_placement_dir_name(app_id: &str, name: Option<&std::ffi::OsStr>) -> bool {
    let Some(name) = name.and_then(|n| n.to_str()) else {
        return false;
    };
    placement_dir_names(app_id)
        .iter()
        .any(|n| n.eq_ignore_ascii_case(name))
}

pub fn legacy_dir_name(app_id: &str) -> String {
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

/// `\\?\C:\...` -> `C:\...` on a borrowed string slice. Other `\\` forms
/// (UNC/device paths) are returned unchanged.
pub fn strip_verbatim_drive_str(raw: &str) -> &str {
    raw.strip_prefix(r"\\?\")
        .filter(|rest| {
            matches!(rest.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
        })
        .unwrap_or(raw)
}

/// `\\?\C:\...` -> `C:\...`. Windows `canonicalize` returns that extended
/// form; a local drive path names the same file without it, and the plain form
/// is what the registry, scanners and the user see. Network paths are kept.
pub fn strip_verbatim_drive(path: std::path::PathBuf) -> std::path::PathBuf {
    match path.to_str() {
        Some(raw) => {
            let stripped = strip_verbatim_drive_str(raw);
            if stripped.len() != raw.len() {
                std::path::PathBuf::from(stripped)
            } else {
                path
            }
        }
        None => path,
    }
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

#[test]
fn portable_ids_do_not_collapse_distinct_owners() {
    assert_ne!(
        sanitize_dir_name("foo/bar-baz"),
        sanitize_dir_name("foo-bar/baz")
    );
    assert_eq!(sanitize_dir_name("FOO/CLI"), sanitize_dir_name("foo/cli"));
}

#[test]
fn only_local_drive_paths_lose_the_extended_length_prefix() {
    use std::path::PathBuf;
    let strip = |s: &str| strip_verbatim_drive(PathBuf::from(s));
    assert_eq!(
        strip(r"\\?\C:\Apps\Orca.exe"),
        PathBuf::from(r"C:\Apps\Orca.exe")
    );
    for kept in [
        r"\\?\UNC\server\share\a.exe",
        r"C:\Apps\a.exe",
        "/usr/bin/a",
        r"\\?\Volume{x}\a",
    ] {
        assert_eq!(strip(kept), PathBuf::from(kept));
    }
}

#[test]
fn placements_prefer_the_repository_name() {
    let unique = sanitize_dir_name("herdrdev/herdr");
    assert_eq!(
        placement_dir_names("herdrdev/herdr"),
        ["herdr".to_string(), unique]
    );
    assert_eq!(placement_dir_names("Foo/PowerToys")[0], "PowerToys");
    assert!(is_placement_dir_name(
        "herdrdev/herdr",
        Some("HERDR".as_ref())
    ));
    assert!(!is_placement_dir_name(
        "herdrdev/herdr",
        Some("herdr-cli".as_ref())
    ));
    for repo in ["con", "Nul.txt", "com1", ".hidden", "trailing.", ""] {
        assert_eq!(repo_dir_name(&format!("owner/{repo}")), None, "{repo}");
        assert_eq!(placement_dir_names(&format!("owner/{repo}")).len(), 1);
    }
    assert_eq!(repo_dir_name("owner/com"), Some("com".into()));
}
