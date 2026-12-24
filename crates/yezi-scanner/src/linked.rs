//! 共享目录里的链接：程序本体在别处，由它自己的更新程序换版本（如 Codex CLI）。
//! 这里只解析链接、读版本，不运行也不改动链接与本体。

use super::AppScanner;
use std::path::{Component, Path, PathBuf};

/// 链接指向的程序。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedProgram {
    /// 程序本体；其中常带版本号，自更新后会变，不能当作安装路径保存
    pub target: PathBuf,
    /// 本体的版本；读不到时为空
    pub version: String,
}

/// 解析 `link` 指向的程序。不是链接、已失效、指向网络位置、系统目录或包管理器目录，
/// 以及指向的不是程序时返回 `None`。
pub fn resolve(link: &Path) -> Option<LinkedProgram> {
    if !is_link(link) {
        return None;
    }
    // 先看下一跳：对着断线的网络位置解析完整路径会等很久。
    let next = std::fs::read_link(link).ok()?;
    if is_network(&next) || !super::custom_paths::is_program_file(link) {
        return None;
    }
    let target = yezi_model::path_utils::strip_verbatim_drive(std::fs::canonicalize(link).ok()?);
    if is_network(&target)
        || is_managed_elsewhere(&target)
        || !super::custom_paths::is_program_file(&target)
    {
        return None;
    }
    let version = version_of(link, &target);
    Some(LinkedProgram { target, version })
}

pub(crate) fn is_link(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
}

fn is_network(path: &Path) -> bool {
    yezi_model::path_utils::is_windows_network_path(&path.to_string_lossy())
}

/// 系统目录与包管理器目录里的程序归系统或包管理器更新，不算自更新程序。
fn is_managed_elsewhere(target: &Path) -> bool {
    const ROOTS: &[&str] = &["/usr/", "/var/", "/library/", "/nix/", "/snap/"];
    const FOLDERS: &[&str] = &["node_modules", "cellar", "caskroom", "chocolatey"];
    if target.parent().is_none_or(|dir| {
        crate::scan_dirs::is_protected_system_scan_dir(&dir.to_string_lossy())
            || AppScanner::is_cache_or_temp_directory(dir)
    }) {
        return true;
    }
    let lower = target.to_string_lossy().to_lowercase();
    if ROOTS.iter().any(|root| lower.starts_with(root)) {
        return true;
    }
    let folders: Vec<_> = lower.split(['/', '\\']).collect();
    folders.iter().any(|name| FOLDERS.contains(name))
        || folders
            .windows(2)
            .any(|pair| matches!(pair, ["scoop", "apps"]))
}

/// 版本资源优先；没有时取路径里离程序最近的版本号，自更新程序多按版本分文件夹存放。
fn version_of(link: &Path, target: &Path) -> String {
    if let Some(version) =
        AppScanner::read_exe_version(&target.to_string_lossy()).filter(|v| !v.trim().is_empty())
    {
        return version;
    }
    let command = link
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    target
        .components()
        .rev()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .find_map(|name| version_in_name(name, &command))
        .unwrap_or_default()
}

/// 以版本号开头的名字，可带 `v` 或 `<命令名>-` 前缀：
/// `0.180.0-x86_64-pc-windows-msvc` → `0.180.0`，`codex-v1.2.0-beta.3` → `1.2.0-beta.3`。
fn version_in_name(name: &str, command: &str) -> Option<String> {
    const PRERELEASE: &[&str] = &[
        "alpha", "beta", "rc", "pre", "preview", "dev", "canary", "nightly",
    ];
    let lower = name.to_lowercase();
    let lower = lower
        .strip_prefix(command)
        .filter(|_| !command.is_empty())
        .and_then(|rest| rest.strip_prefix(['-', '_', '@']))
        .unwrap_or(&lower);
    let text = lower.strip_prefix('v').unwrap_or(lower);
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (core, rest) = text.split_at(end);
    let numbers: Vec<_> = core.split('.').collect();
    if !(2..=4).contains(&numbers.len())
        || numbers.iter().any(|n| n.is_empty())
        || !(rest.is_empty() || rest.starts_with(['-', '_', '+']))
    {
        return None;
    }
    let suffix = rest
        .strip_prefix('-')
        .and_then(|rest| rest.split(['-', '_', '+']).next())
        .filter(|label| {
            let word = label.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
            PRERELEASE.contains(&word)
        });
    Some(match suffix {
        Some(label) => format!("{core}-{label}"),
        None => core.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_release_folder_names() {
        for (name, expected) in [
            ("0.180.0-x86_64-pc-windows-msvc", Some("0.180.0")),
            (
                "0.181.0-alpha.3-x86_64-apple-darwin",
                Some("0.181.0-alpha.3"),
            ),
            ("codex-v1.2.0-beta.3", Some("1.2.0-beta.3")),
            ("v2.1.0", Some("2.1.0")),
            ("2.1.0", Some("2.1.0")),
            ("1.2.3+build7", Some("1.2.3")),
            ("codex.exe", None),
            ("codex", None),
            ("bin", None),
            ("7", None),
            ("1.2.3.4.5", None),
            ("1..2", None),
            ("3.12bin", None),
            ("other-1.2.3", None),
            ("x86_64", None),
        ] {
            assert_eq!(
                version_in_name(name, "codex").as_deref(),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn programs_kept_by_the_system_or_a_package_manager_are_left_out() {
        for path in [
            "/usr/bin/git",
            "/usr/local/Cellar/jq/1.7/bin/jq",
            "/opt/homebrew/Cellar/jq/1.7/bin/jq",
            "/nix/store/abc-jq/bin/jq",
            "/snap/jq/6/usr/bin/jq",
            "/home/me/.local/lib/node_modules/opencode-ai/bin/opencode",
            r"C:\Windows\System32\curl.exe",
            r"D:\Scoop\apps\jq\1.7\jq.exe",
            r"C:\ProgramData\chocolatey\lib\jq\tools\jq.exe",
        ] {
            assert!(is_managed_elsewhere(Path::new(path)), "{path}");
        }
        for path in [
            "/home/me/.local/share/claude/versions/2.1.0",
            "/home/me/scoop/jq",
        ] {
            assert!(!is_managed_elsewhere(Path::new(path)), "{path}");
        }
        #[cfg(windows)]
        assert!(!is_managed_elsewhere(Path::new(
            r"C:\Users\me\.codex\packages\standalone\releases\0.180.0\bin\codex.exe"
        )));
    }
}
