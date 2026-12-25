//! 找出压缩包里能单独放进共享目录的程序，并决定落盘用的文件名。
//! 只读取解压后的文件，不运行其中任何内容。
use super::{check_name, reason, safe_component, validate_binary};
use crate::installer::portable::clean_portable_binary_name;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use yezi_assets::{DetectedOs, TargetHost};

/// 只放说明、补全脚本或图标的目录，里面的文件不影响程序运行。
const REFERENCE_DIRS: &[&str] = &[
    "__macosx",
    "applications",
    "autocomplete",
    "bash-completion",
    "complete",
    "completion",
    "completions",
    "doc",
    "docs",
    "example",
    "examples",
    "fish",
    "icons",
    "licence",
    "licences",
    "license",
    "licenses",
    "man",
    "zsh",
];
/// 说明、补全脚本、校验值与调试符号。
const REFERENCE_EXTENSIONS: &[&str] = &[
    "adoc",
    "asc",
    "bash",
    "desktop",
    "elv",
    "fish",
    "html",
    "ico",
    "markdown",
    "md",
    "md5",
    "minisig",
    "nu",
    "org",
    "pdb",
    "pdf",
    "ps1",
    "rst",
    "rtf",
    "service",
    "sha256",
    "sha256sum",
    "sha512",
    "sig",
    "txt",
    "zsh",
];
const REFERENCE_NAMES: &[&str] = &[
    "authors",
    "changelog",
    "changes",
    "contributors",
    "copying",
    "copyright",
    "credits",
    "history",
    "licence",
    "license",
    "news",
    "notice",
    "readme",
    "sha256sums",
    "third-party",
    "thirdparty",
    "unlicense",
    "version",
];
const LIBRARY_EXTENSIONS: &[&str] = &["dll", "drv", "dylib", "node", "ocx", "pyd", "so", "sys"];

#[derive(Default)]
struct Contents {
    programs: Vec<PathBuf>,
    /// 程序运行时可能要用的文件，按相对路径记录。
    needed: Vec<String>,
}

/// 解压目录里唯一能独立运行的程序。带有运行依赖或有多个程序时说明原因，不去猜。
pub(super) fn find(root: &Path, host: TargetHost) -> Result<PathBuf, String> {
    let mut contents = Contents::default();
    collect(root, root, false, &mut contents)?;
    if !contents.needed.is_empty() {
        contents.needed.sort();
        return Err(format!(
            "压缩包里还有程序可能要用的文件（{}），无法仅替换单个程序文件，请将完整压缩包安装到独立目录",
            listed(&contents.needed)
        ));
    }
    // 被拒的程序可能正是主程序，不能把余下的辅助程序当作唯一入口。
    let mut usable = contents.programs;
    for path in &usable {
        validate_binary(path, host)?;
    }
    // 仅同目录下与主程序配对的 Godot_console.exe 这类窗口版本可省略。
    if let [a, b] = usable.as_slice() {
        if host.os == DetectedOs::Windows && a.parent() == b.parent() {
            let (a, b) = (stem(a), stem(b));
            let paired = |main: &str, console: &str| {
                console
                    .strip_prefix(main)
                    .is_some_and(|suffix| matches!(suffix, "_console" | "-console" | ".console"))
            };
            if paired(&a, &b) {
                return Ok(usable.remove(0));
            }
            if paired(&b, &a) {
                return Ok(usable.remove(1));
            }
        }
    }
    match usable.len() {
        1 => Ok(usable.remove(0)),
        0 => Err("压缩包里没有找到可以直接运行的程序".into()),
        _ => {
            let mut names: Vec<String> = usable
                .iter()
                .filter_map(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
            names.sort();
            Err(format!(
                "压缩包里有多个程序（{}），共享目录只放一个，请改用便携版",
                listed(&names)
            ))
        }
    }
}

/// 落盘用的文件名：去掉系统、架构与版本后缀；名字不能直接用时改用仓库名。
pub(super) fn file_name(image: &Path, app_id: &str, os: DetectedOs) -> Result<String, String> {
    let name = clean_portable_binary_name(
        image
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("无效文件名")?,
    );
    if name.is_ascii() && check_name(&name, os).is_ok() {
        return Ok(name);
    }
    let repo = app_id.rsplit('/').next().unwrap_or(app_id);
    let name = if os == DetectedOs::Windows {
        format!("{repo}.exe")
    } else {
        repo.to_string()
    };
    check_name(&name, os)?;
    Ok(name)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn listed(names: &[String]) -> String {
    let shown = names.iter().take(3).cloned().collect::<Vec<_>>().join("、");
    if names.len() > 3 {
        format!("{shown} 等")
    } else {
        shown
    }
}

fn collect(root: &Path, dir: &Path, reference_dir: bool, out: &mut Contents) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(reason)? {
        let entry = entry.map_err(reason)?;
        let path = entry.path();
        let kind = entry.file_type().map_err(reason)?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if kind.is_dir() {
            let reference =
                reference_dir || REFERENCE_DIRS.contains(&name.as_str()) || name.ends_with(".dsym");
            collect(root, &path, reference, out)?;
            continue;
        }
        if !kind.is_file() || !safe_component(&name) {
            return Err("压缩包里有链接或特殊文件，不能只把程序放进共享目录".into());
        }
        // 程序和运行库优先于文档命名规则，不能因 version- 前缀或所在目录而漏判。
        let library = is_library(&name);
        let program = !library && is_program(&path, &name)?;
        if program && !reference_dir {
            out.programs.push(path);
        } else if library || program || (!reference_dir && !is_reference(&name)) {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            out.needed
                .push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, ext)| ext)
}

/// `name` 为小写文件名。
fn is_reference(name: &str) -> bool {
    let man_page = |name: &str| {
        name.rsplit_once('.')
            .is_some_and(|(stem, ext)| !stem.is_empty() && matches!(ext.as_bytes(), [b'1'..=b'8']))
    };
    let ext = extension(name);
    name == ".ds_store"
        || REFERENCE_EXTENSIONS.contains(&ext)
        || man_page(name)
        || name.strip_suffix(".gz").is_some_and(man_page)
        // zsh 补全脚本，如 `_rg`
        || (name.starts_with('_') && ext.is_empty())
        || (name.contains(".example") || name.contains(".sample"))
        || (matches!(ext, "sh" | "bat" | "cmd")
            && (name.starts_with("install") || name.starts_with("uninstall")))
        || (ext.is_empty() && REFERENCE_NAMES.iter().any(|known| {
            name.strip_prefix(known)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_']))
        }))
}

fn is_library(name: &str) -> bool {
    LIBRARY_EXTENSIONS.contains(&extension(name)) || name.contains(".so.")
}

pub(super) fn is_program(path: &Path, name: &str) -> Result<bool, String> {
    if name.ends_with(".exe") {
        return Ok(true);
    }
    let mut head = Vec::with_capacity(4);
    File::open(path)
        .and_then(|file| file.take(4).read_to_end(&mut head))
        .map_err(reason)?;
    Ok(matches!(
        head.as_slice(),
        b"\x7fELF"
            | [b'M', b'Z', ..]
            | [0xfe, 0xed, 0xfa, 0xce | 0xcf]
            | [0xce | 0xcf, 0xfa, 0xed, 0xfe]
            | [0xca, 0xfe, 0xba, 0xbe | 0xbf]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documentation_and_completions_never_count_as_runtime_files() {
        for name in [
            "readme.md",
            "readme",
            "license-mit",
            "unlicense",
            "copying",
            "rg.1",
            "gh-pr.1.gz",
            "_rg",
            "rg.bash",
            "bat.ps1",
            "sha256sums",
            "tool.exe.sha256",
            "config.example.toml",
            "install.sh",
            "tool.pdb",
        ] {
            assert!(is_reference(name), "{name}");
        }
        for name in [
            "conpty.dll",
            "config.json",
            "data.pak",
            ".launch.json",
            "resources.asar",
            "run.sh",
            "tool.3dm",
            "licensed-data.bin",
            "version-data.pak",
            "license-helper.exe",
        ] {
            assert!(!is_reference(name), "{name}");
        }
    }

    #[test]
    fn placed_programs_drop_platform_and_version_or_take_the_repository_name() {
        for (image, id, os, name) in [
            (
                "Godot_v4.8-stable_win64.exe",
                "godotengine/godot",
                DetectedOs::Windows,
                "Godot.exe",
            ),
            (
                "rg.exe",
                "burntsushi/ripgrep",
                DetectedOs::Windows,
                "rg.exe",
            ),
            (
                "lazygit-linux-x86_64",
                "jesseduffield/lazygit",
                DetectedOs::Linux,
                "lazygit",
            ),
            ("工具", "acme/tool", DetectedOs::Linux, "tool"),
            ("工具.exe", "acme/tool", DetectedOs::Windows, "tool.exe"),
            ("CON.exe", "acme/tool", DetectedOs::Windows, "tool.exe"),
        ] {
            assert_eq!(file_name(Path::new(image), id, os).unwrap(), name);
        }
        assert!(file_name(Path::new("工具.exe"), "acme/con", DetectedOs::Windows).is_err());
    }
}
