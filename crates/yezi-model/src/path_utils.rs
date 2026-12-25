//! 跨模块纯路径与便携文件名清洗工具（零 IO、零环境变量、无数据库、无网络、无 OS 原生 API）。

use std::path::Path;

pub const YEZI_MANIFEST_FILE: &str = ".yezi-manifest.json";

/// 共享目录只在 Windows 上折叠盘符路径的大小写和分隔符。
pub fn shared_dir_key(dir: &Path, windows: bool) -> std::path::PathBuf {
    if windows {
        if let Some(raw) = dir.to_str() {
            let path = raw.replace('/', "\\");
            return strip_verbatim_drive_str(&path)
                .trim_end_matches('\\')
                .to_lowercase()
                .into();
        }
    }
    dir.to_owned()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PortableManifest {
    pub schema: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    pub files: Vec<String>,
}

impl PortableManifest {
    /// 无安装凭据时，只有完整 ID 的旧哈希目录可以使用不含应用 ID 的清单。
    pub fn identifies(&self, app_id: &str, dir: &Path) -> bool {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let id = crate::canonical_lookup_id(app_id);
        if self.schema != 1 || !id.contains('/') {
            return false;
        }
        match &self.app_id {
            Some(owner) => {
                crate::canonical_lookup_id(owner) == id
                    && (fresh_dir_names(&id).iter().any(|n| n == name)
                        || name == hashed_dir_name(&id))
            }
            None => name == hashed_dir_name(&id),
        }
    }
}

/// 便携安装的文件夹名：小写的完整 ID，`/` 换成 `-`（`Godotengine/Godot` -> `godotengine-godot`）。
pub fn portable_dir_name(app_id: &str) -> String {
    let safe_id: String = crate::canonical_lookup_id(app_id)
        .chars()
        .map(|c| if matches!(c, '/' | ':') { '-' } else { c })
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let name = safe_id.trim_end_matches('.');
    if name.is_empty() || name.starts_with('.') {
        "app".to_string()
    } else {
        name.to_string()
    }
}

/// 新装时依次尝试的文件夹名：[`portable_dir_name`]，已有别的内容时换成 `-2` 到 `-9`。
/// 不同应用的名字可能相同（`foo/bar-baz` 与 `foo-bar/baz`），归属以安装凭据为准。
pub fn fresh_dir_names(app_id: &str) -> Vec<String> {
    let name = portable_dir_name(app_id);
    let numbered: Vec<String> = (2..=9).map(|n| format!("{name}-{n}")).collect();
    std::iter::once(name).chain(numbered).collect()
}

/// 带完整 ID 哈希的文件夹名，只用来识别以这个名字装好的应用。
pub fn hashed_dir_name(app_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let id = crate::canonical_lookup_id(app_id);
    if !id.contains('/') {
        return portable_dir_name(&id);
    }
    let label: String = id
        .chars()
        .map(|c| if c == '/' { '-' } else { c })
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(42)
        .collect();
    let label = if label.starts_with('.') {
        "app"
    } else {
        &label
    };
    format!("{label}-{}", hex::encode(Sha256::digest(id.as_bytes())))
}

/// 仓库名作为文件夹名（`herdrdev/herdr` -> `herdr`），只用来识别以这个名字装好的应用；
/// 不能安全用作文件夹名时为 `None`。
fn repo_dir_name(app_id: &str) -> Option<String> {
    let repo = app_id.trim().rsplit('/').next().unwrap_or_default();
    let name: String = repo
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect();
    (!name.is_empty() && !name.starts_with('.') && !name.ends_with('.')).then_some(name)
}

/// 这个应用的便携安装可能在用的全部文件夹名：新装用的在前，其余只供识别已装好的应用。
pub fn placement_dir_names(app_id: &str) -> Vec<String> {
    let mut names = fresh_dir_names(app_id);
    for name in repo_dir_name(app_id)
        .into_iter()
        .chain([hashed_dir_name(app_id)])
    {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    names
}

/// `name` 是否属于 [`placement_dir_names`]。名字可能与其他应用相同，
/// 调用方还须持有绑定该文件夹的安装凭据。
pub fn is_placement_dir_name(app_id: &str, name: Option<&std::ffi::OsStr>) -> bool {
    let Some(name) = name.and_then(|n| n.to_str()) else {
        return false;
    };
    placement_dir_names(app_id)
        .iter()
        .any(|n| n.eq_ignore_ascii_case(name))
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

    let has_exe_ext =
        base.len() > 4 && base.as_bytes()[base.len() - 4..].eq_ignore_ascii_case(b".exe");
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
                // `v4.8-stable`：发布渠道跟在版本号后面时一并去掉。
                let channel_of_version = matches!(tail, "stable" | "release" | "final")
                    && lower[..sep_idx]
                        .rfind(['-', '_'])
                        .is_some_and(|idx| is_version_suffix_token(&lower[idx + 1..sep_idx]));
                if is_version_suffix_token(tail) || channel_of_version {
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

/// 一行放得下的路径：主目录写成 `~`，中间层级多时只留开头和最后两级。
/// 只用来显示，不能再当路径使用。
pub fn short_path(path: &str, home: Option<&str>) -> String {
    let sep = if path.contains('\\') { '\\' } else { '/' };
    let in_home = home
        .map(|home| home.trim_end_matches(sep))
        .filter(|home| !home.is_empty())
        .and_then(|home| {
            let head = path.get(..home.len())?;
            let rest = &path[home.len()..];
            let same = if sep == '\\' {
                head.eq_ignore_ascii_case(home)
            } else {
                head == home
            };
            (same && (rest.is_empty() || rest.starts_with(sep))).then_some(rest)
        });
    let (root, rest) = in_home.map_or_else(
        || {
            let start = path.len() - path.trim_start_matches(sep).len();
            let end = path[start..].find(sep).map_or(path.len(), |ix| start + ix);
            path.split_at(end)
        },
        |rest| ("~", rest),
    );
    let parts: Vec<_> = rest.split(sep).filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        [_, .., parent, name] if parts.len() > 3 => {
            format!("{root}{sep}…{sep}{parent}{sep}{name}")
        }
        _ => format!("{root}{rest}"),
    }
}

#[test]
fn short_paths_keep_the_start_and_the_last_two_levels() {
    const WIN: Option<&str> = Some(r"C:\Users\me");
    const UNIX: Option<&str> = Some("/home/me/");
    for (path, home, shown) in [
        (
            r"c:\users\ME\AppData\Local\Programs\yezi-apps\foo-cli",
            WIN,
            r"~\…\yezi-apps\foo-cli",
        ),
        (r"C:\Users\me\.local\bin", WIN, r"~\.local\bin"),
        (r"C:\Users\me", WIN, "~"),
        (r"C:\Users\media\bin", WIN, r"C:\Users\media\bin"),
        (r"D:\Apps\foo-cli", WIN, r"D:\Apps\foo-cli"),
        (r"D:\a\b\工具\foo-cli", None, r"D:\…\工具\foo-cli"),
        (r"D:\", WIN, r"D:\"),
        (r"\\nas\share\a\b\foo-cli", WIN, r"\\nas\…\b\foo-cli"),
        (
            "/home/me/.local/bin/yezi-apps/foo-cli",
            UNIX,
            "~/…/yezi-apps/foo-cli",
        ),
        ("/home/me/bin", UNIX, "~/bin"),
        ("/opt/a/b/c/foo-cli", UNIX, "/opt/…/c/foo-cli"),
        ("", UNIX, ""),
    ] {
        assert_eq!(short_path(path, home), shown, "{path}");
    }
}

#[test]
fn portable_folders_are_the_lower_case_id_without_a_hash() {
    for (id, name) in [
        ("Godotengine/Godot", "godotengine-godot"),
        ("foo/bar-baz", "foo-bar-baz"),
        ("https://github.com/Foo/PowerToys", "foo-powertoys"),
        ("gitlab:Group/Tool", "gitlab-group-tool"),
        ("owner/con", "owner-con"),
        ("", "app"),
    ] {
        assert_eq!(portable_dir_name(id), name, "{id}");
    }
    let names = fresh_dir_names("Foo/CLI");
    assert_eq!(names[..2], ["foo-cli", "foo-cli-2"]);
    assert_eq!(names.last().unwrap(), "foo-cli-9");
    assert!(names.iter().all(|name| name.len() < 12));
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
fn folders_named_by_repository_or_hash_are_still_recognised() {
    let hashed = hashed_dir_name("herdrdev/herdr");
    let names = placement_dir_names("herdrdev/herdr");
    assert_eq!(names[0], "herdrdev-herdr");
    assert_eq!(names[names.len() - 2..], ["herdr".to_string(), hashed]);
    for (name, own) in [
        ("herdrdev-herdr", true),
        ("HerdrDev-Herdr-2", true),
        ("HERDR", true),
        ("herdr-cli", false),
        ("herdrdev-herdr-10", false),
    ] {
        assert_eq!(
            is_placement_dir_name("herdrdev/herdr", Some(name.as_ref())),
            own,
            "{name}"
        );
    }
    for repo in [".hidden", ""] {
        assert_eq!(repo_dir_name(&format!("owner/{repo}")), None, "{repo}");
    }
    assert_ne!(
        hashed_dir_name("foo/bar-baz"),
        hashed_dir_name("foo-bar/baz")
    );
}
