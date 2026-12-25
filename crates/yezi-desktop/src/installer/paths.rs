use std::path::Path;
use std::path::PathBuf;

pub use yezi_model::path_utils::{is_windows_network_path, portable_dir_name};
pub use yezi_scanner::paths::{
    default_download_dir, default_portable_base_dir, expand_env_path, placement_dirs,
    portable_app_dir, portable_base_dir, shared_dir, user_home_dir, DEFAULT_SHARED_DIR,
};

/// `fs::canonicalize` in the plain form Windows registrations and scanners use
/// (`C:\...`, not `\\?\C:\...`), so a located program compares equal to them.
pub(crate) fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(yezi_model::path_utils::strip_verbatim_drive)
}

/// Where a fresh install of `app_id` goes: `<base>/<owner>-<repo>`, or the
/// first numbered name that is free when other files already sit there.
/// Publication never replaces a non-empty directory, so a race only fails
/// the install.
pub fn fresh_app_dir(app_id: &str, custom_base: Option<&str>) -> PathBuf {
    let base = portable_base_dir(custom_base);
    let mut dirs = yezi_model::path_utils::fresh_dir_names(app_id)
        .into_iter()
        .map(|name| base.join(name));
    let first = dirs.next().unwrap_or_else(|| base.clone());
    if vacant(&first) {
        return first;
    }
    dirs.find(|dir| vacant(dir)).unwrap_or(first)
}

/// 应用包直接放入所选父目录，默认位置独立于便携版设置。
pub(super) fn macos_parent(custom: Option<&str>, default: Option<&Path>) -> PathBuf {
    custom
        .map(expand_env_path)
        .or_else(|| default.map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("/Applications"))
}

/// 只读预览。应用包没有共享目录选项，返回 None；目录不可用则返回具体原因。
pub fn preview_install_dir(
    app_id: &str,
    placement: super::InstallPlacement,
    chosen: Option<&str>,
    configured: Option<&str>,
    asset: &yezi_model::models::InstallLocationAsset,
) -> Result<Option<PathBuf>, String> {
    let bundle = super::plan::is_explicit_mac_app_archive(&asset.name, &asset.kind, &asset.os);
    let base = chosen.or(configured);
    let dir = match (placement, bundle) {
        (super::InstallPlacement::Shared, true) => return Ok(None),
        (super::InstallPlacement::Shared, false) => {
            let dir = shared_dir(base);
            super::single_file::check_shared_dir(&dir)?;
            return Ok(Some(dir));
        }
        (super::InstallPlacement::Portable, true) => {
            #[cfg(target_os = "macos")]
            let default = chosen
                .is_none()
                .then(super::platform::macos::default_fresh_macos_apps_dir);
            #[cfg(not(target_os = "macos"))]
            let default: Option<PathBuf> = None;
            macos_parent(chosen, default.as_deref())
        }
        (super::InstallPlacement::Portable, false) => {
            let base_dir = portable_base_dir(base);
            super::single_file::check_install_parent(&base_dir)?;
            let dir = fresh_app_dir(app_id, base);
            if !vacant(&dir) {
                return Err(format!(
                    "{} 中的便携版目录名均已占用，请另选目录",
                    base_dir.display()
                ));
            }
            dir
        }
    };
    super::single_file::check_install_dir(&dir)?;
    Ok(Some(dir))
}

/// Missing, or a real empty directory (never a symlink or junction), such as
/// the one a deleted single-file program leaves behind.
pub(crate) fn vacant(dir: &Path) -> bool {
    match std::fs::symlink_metadata(dir) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(meta) => {
            #[cfg(windows)]
            if super::leftovers::is_name_surrogate_path(dir).unwrap_or(true) {
                return false;
            }
            meta.file_type().is_dir()
                && std::fs::read_dir(dir).is_ok_and(|mut e| e.next().is_none())
        }
    }
}

/// 无安装凭据时由清单或完整 ID 哈希确认的目录，自定义根目录优先。
pub fn resolve_id_bound_portable_dirs(
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Vec<PathBuf> {
    both_bases(custom_portable_dir, |base| {
        yezi_scanner::paths::id_bound_dirs(app_id, base)
    })
}

/// 枚举当前应用可能拥有的便携隔离目录（自定义 `portable_dir` 优先，兼顾默认目录）。
pub fn resolve_owned_portable_dirs(
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Vec<PathBuf> {
    both_bases(custom_portable_dir, |base| placement_dirs(app_id, base))
}

fn both_bases(custom: Option<&str>, dirs: impl Fn(Option<&str>) -> Vec<PathBuf>) -> Vec<PathBuf> {
    let custom = custom.map(str::trim).filter(|base| !base.is_empty());
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in custom
        .map(|base| dirs(Some(base)))
        .into_iter()
        .flatten()
        .chain(dirs(None))
    {
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// 校验候选目录是否位于 YeZi 自建的隔离便携目录内（规范化后逐级路径比较）。
pub fn is_owned_portable_dir(candidate: &std::path::Path, owned_dir: &std::path::Path) -> bool {
    let Ok(canon_candidate) = std::fs::canonicalize(candidate) else {
        return false;
    };
    let Ok(canon_owned) = std::fs::canonicalize(owned_dir) else {
        return false;
    };
    if canon_candidate.starts_with(&canon_owned) {
        return true;
    }
    if cfg!(target_os = "windows") {
        let cand = canon_candidate.to_string_lossy().to_lowercase();
        let mut owned = canon_owned.to_string_lossy().to_lowercase();
        while owned.ends_with('\\') || owned.ends_with('/') {
            owned.pop();
        }
        if cand == owned {
            return true;
        }
        cand.starts_with(&owned) && cand[owned.len()..].starts_with(['\\', '/'])
    } else {
        false
    }
}

/// 当前用户桌面目录（`%USERPROFILE%\Desktop`，缺失时回退公共桌面）。
#[cfg(target_os = "windows")]
pub fn user_desktop_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Desktop"))
        .unwrap_or_else(|_| PathBuf::from(r"C:\Users\Public\Desktop"))
}

/// 在指定桌面目录内查找安全消毒后的同名快捷方式（按应用名、应用 id 依次匹配）。
/// 先经 `sanitize_shortcut_name` 剥离分隔符，再经 canonicalize 校验严格位于桌面目录内，
/// 杜绝 `..` 路径穿越或指向桌面外的符号链接。
#[cfg(target_os = "windows")]
pub(crate) fn find_desktop_shortcut_in(
    desktop: &Path,
    app_name: &str,
    app_id: &str,
) -> Option<PathBuf> {
    let canon_desktop = desktop.canonicalize().ok()?;
    let mut seen: Vec<String> = Vec::new();
    for raw in [app_name, app_id] {
        if raw.trim().is_empty() {
            continue;
        }
        let clean = sanitize_shortcut_name(raw);
        let key = clean.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let lnk = desktop.join(format!("{}.lnk", clean));
        if !lnk.is_file() {
            continue;
        }
        let Ok(canon_lnk) = lnk.canonicalize() else {
            continue;
        };
        if canon_lnk.starts_with(&canon_desktop)
            && canon_lnk.parent() == Some(canon_desktop.as_path())
        {
            return Some(canon_lnk);
        }
    }
    None
}

/// 启动兜底用的桌面同名快捷方式（按应用名、应用 id 依次匹配，仅返回桌面目录内的真实文件）。
#[cfg(target_os = "windows")]
pub fn find_desktop_shortcut(app_name: &str, app_id: &str) -> Option<PathBuf> {
    let desktop = user_desktop_dir();
    find_desktop_shortcut_in(&desktop, app_name, app_id)
}

/// Linux 主程序候选（按优先级）：`*.desktop` 的 Exec 解析结果在前，其后为 PATH/which 命中；
/// 含空格或路径分隔符的名称不参与 PATH 查找。
#[cfg(target_os = "linux")]
pub fn linux_binary_candidates(bare_names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(found) = yezi_scanner::AppScanner::resolve_linux_via_desktop(bare_names) {
        out.push(found);
    }
    for name in bare_names {
        if name.contains(' ') || name.contains('/') || name.contains('\\') {
            continue;
        }
        if let Some(found) = yezi_scanner::AppScanner::which_binary(name) {
            if !out.contains(&found) {
                out.push(found);
            }
        }
    }
    out
}

/// 快捷方式文件名消毒：过滤 Windows 非法文件名字符 `\ / : * ? " < > |`，去首尾空白，
/// 清洗后为空则回退 "App"。创建侧与卸载侧（desktop .lnk 清理）共用此唯一口径，
/// 保证「能创建的快捷方式名」与「会删除的名字」字符集一致，特殊名不会被删到 Desktop 之外。
pub fn sanitize_shortcut_name(app_name: &str) -> String {
    let clean_name: String = app_name
        .chars()
        .filter(|c| !['\\', '/', ':', '*', '?', '"', '<', '>', '|'].contains(c))
        .collect();
    let safe_name = clean_name.trim();
    if safe_name.is_empty() {
        "App".to_string()
    } else {
        safe_name.to_string()
    }
}

/// 创建桌面快捷方式的固定 PowerShell 脚本：名称、目标与工作目录只经进程环境变量读入，
/// 脚本文本永不拼接任何外部字符串（归档内 `.exe` 文件名可含 `'`、Unicode 智能引号 `‘’‚‛`
/// 等 PowerShell 字符串定界符，拼接即注入）。
#[cfg(any(target_os = "windows", test))]
const SHORTCUT_PS_SCRIPT: &str = "$ErrorActionPreference='Stop';\
$d=$env:YEZI_LNK_STAGE;\
$s=(New-Object -COM WScript.Shell).CreateShortcut([IO.Path]::Combine($d, $env:YEZI_LNK_NAME + '.lnk'));\
$s.TargetPath=$env:YEZI_LNK_TARGET;\
$s.WorkingDirectory=$env:YEZI_LNK_WORKDIR;\
$s.Save()";

/// 快捷方式 PowerShell 调用参数（纯函数）：固定 argv + 承载全部外部输入的环境变量。
#[cfg(any(target_os = "windows", test))]
fn shortcut_powershell_invocation(
    app_name: &str,
    exe_path: &Path,
) -> (Vec<&'static str>, Vec<(&'static str, std::ffi::OsString)>) {
    let working_dir = exe_path.parent().unwrap_or(exe_path);
    let argv = vec![
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        SHORTCUT_PS_SCRIPT,
    ];
    let envs = vec![
        ("YEZI_LNK_NAME", sanitize_shortcut_name(app_name).into()),
        ("YEZI_LNK_TARGET", exe_path.as_os_str().to_os_string()),
        ("YEZI_LNK_WORKDIR", working_dir.as_os_str().to_os_string()),
    ];
    (argv, envs)
}

pub(super) fn desktop_shortcut_path(
    desktop: &Path,
    app_name: &str,
    exe_path: &Path,
) -> Option<PathBuf> {
    if !exe_path.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    let name = format!("{}.lnk", sanitize_shortcut_name(app_name));
    super::single_file::safe_component(&name).then(|| desktop.join(name))
}

#[cfg(windows)]
pub(super) struct PreparedShortcut {
    _stage: tempfile::TempDir,
    staged: PathBuf,
    link: PathBuf,
    pub proof: String,
}

#[cfg(windows)]
impl PreparedShortcut {
    pub(super) fn publish(self) -> crate::AppResult<()> {
        super::leftovers::quarantine_file(&self.staged, &self.link, &self.proof)?;
        Ok(())
    }
}

#[cfg(windows)]
pub(super) fn prepare_desktop_shortcut(
    link: &Path,
    app_name: &str,
    exe_path: &Path,
) -> Option<PreparedShortcut> {
    use std::os::windows::process::CommandExt;
    let desktop = link.parent()?;
    if desktop_shortcut_path(desktop, app_name, exe_path)?.as_path() != link
        || !std::fs::symlink_metadata(link).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return None;
    }
    let name = link.file_name()?;
    let stage = tempfile::tempdir_in(desktop).ok()?;
    let (argv, envs) = shortcut_powershell_invocation(app_name, exe_path);
    let shell = super::platform::windows::system_dir()
        .ok()?
        .join(r"WindowsPowerShell\v1.0\powershell.exe");
    let output = std::process::Command::new(shell)
        .args(argv)
        .envs(envs)
        .env("YEZI_LNK_STAGE", stage.path())
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let generated = stage.path().join(name);
    let proof = super::single_file::proof(&generated).ok()?;
    if yezi_scanner::AppScanner::resolve_lnk_target(&generated)?
        .canonicalize()
        .ok()?
        != exe_path.canonicalize().ok()?
    {
        return None;
    }
    Some(PreparedShortcut {
        _stage: stage,
        staged: generated,
        link: link.to_owned(),
        proof,
    })
}

#[cfg(all(windows, test))]
pub(super) fn create_desktop_shortcut(
    desktop: &Path,
    app_name: &str,
    exe_path: &Path,
) -> Option<(PathBuf, String)> {
    let link = desktop_shortcut_path(desktop, app_name, exe_path)?;
    let staged = prepare_desktop_shortcut(&link, app_name, exe_path)?;
    let proof = staged.proof.clone();
    staged.publish().ok()?;
    Some((link, proof))
}

/// UTF-8 安全的整词边界匹配：`needle` 在 `haystack` 中出现时，前后不能紧邻字母或数字。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn contains_word_boundary(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let mut start = 0;
    while start <= haystack.len() - needle.len() {
        let Some(pos) = haystack[start..].find(needle) else {
            break;
        };
        let s = start + pos;
        let e = s + needle.len();
        let before_ok = s == 0
            || !haystack[..s]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
        let after_ok = e == haystack.len()
            || !haystack[e..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        if before_ok && after_ok {
            return true;
        }
        let step = haystack[s..].chars().next().map_or(1, char::len_utf8);
        start = s + step;
    }
    false
}

/// 去除 `-` / `_` / `.` / 空格后的紧凑形式（调用方需先转为小写），用于 `my-tool.app` 与 `mytoolapp` 的全等校验。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn normalize_compact(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '-' | '_' | '.' | ' '))
        .collect()
}

/// 非全等词边界匹配时的最小安全长度（字符数），防止 `Go`/`Git`/`fd` 等短名误伤无关软件。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const UNINSTALL_WORD_MATCH_MIN_CHARS: usize = 4;

/// 禁止用于非全等回退匹配的泛用词（全等匹配不受此限）。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_generic_uninstall_word(lower: &str) -> bool {
    matches!(
        lower,
        "app"
            | "apps"
            | "code"
            | "client"
            | "server"
            | "service"
            | "tool"
            | "tools"
            | "studio"
            | "desktop"
            | "windows"
            | "installer"
            | "setup"
            | "helper"
            | "manager"
            | "launcher"
            | "editor"
            | "viewer"
            | "player"
            | "suite"
            | "system"
            | "microsoft"
            | "google"
            | "apple"
    )
}

/// 卸载注册表条目 DisplayName 与应用的匹配口径（纯函数）：
/// 仅允许全等、紧凑全等（长度 >= 4）或正向严格词边界匹配（长度 >= 4 且非泛用词）；
/// 禁用双向裸子串 `.contains()`，并剥离 `app_id` 的 `owner/` 前缀，避免短名或组织名误调无关卸载器。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn uninstall_display_name_matches(display_name: &str, app_name: &str, app_id: &str) -> bool {
    let disp_lower = display_name.trim().to_lowercase();
    if disp_lower.is_empty() {
        return false;
    }
    let name_lower = app_name.trim().to_lowercase();
    let id_lower = app_id.trim().to_lowercase();
    let repo_lower = id_lower
        .rsplit('/')
        .next()
        .unwrap_or(&id_lower)
        .trim()
        .to_string();

    // 1. 精确全等（支持任意长度，包括 "Go" / "Git" / "fd"）
    if (!name_lower.is_empty() && disp_lower == name_lower)
        || (!id_lower.is_empty() && disp_lower == id_lower)
        || (!repo_lower.is_empty() && disp_lower == repo_lower)
    {
        return true;
    }

    // 2. 去分隔符紧凑全等（长度 >= 4，不退化为子串包含）
    let disp_compact = normalize_compact(&disp_lower);
    if disp_compact.chars().count() >= UNINSTALL_WORD_MATCH_MIN_CHARS {
        for cand in [name_lower.as_str(), repo_lower.as_str()] {
            let cand_compact = normalize_compact(cand);
            if cand_compact.chars().count() >= UNINSTALL_WORD_MATCH_MIN_CHARS
                && disp_compact == cand_compact
            {
                return true;
            }
        }
    }

    // 3. 正向严格词边界匹配（仅 DisplayName 含应用名/仓库名，不反向包含）
    for cand in [name_lower.as_str(), repo_lower.as_str()] {
        if cand.chars().count() >= UNINSTALL_WORD_MATCH_MIN_CHARS
            && !is_generic_uninstall_word(cand)
            && contains_word_boundary(&disp_lower, cand)
        {
            return true;
        }
    }

    false
}

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct RegUninstallCandidate {
    display_name: String,
    install_location: Option<String>,
    display_icon: Option<String>,
    uninstall_string: String,
}

/// 归一化 Windows 路径以便比较：去首尾引号与 `\\?\` 前缀、统一 `\`、小写、去尾部 `\`。
#[cfg(any(target_os = "windows", test))]
fn normalize_win_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed);
    let mut norm = stripped.replace('/', "\\").to_lowercase();
    while norm.ends_with('\\') && !norm.ends_with(":\\") {
        norm.pop();
    }
    if norm.is_empty() {
        None
    } else {
        Some(norm)
    }
}

/// 提取路径的父目录（纯字符串操作，兼容单元测试中未落盘的虚拟路径）。
#[cfg(any(target_os = "windows", test))]
fn parent_dir_of_norm(norm: &str) -> Option<String> {
    let idx = norm.rfind('\\')?;
    if idx == 0 {
        return None;
    }
    let parent = &norm[..idx];
    if parent.ends_with(':') {
        None
    } else {
        Some(parent.to_string())
    }
}

/// 剥离 `DisplayIcon` 末尾 `,N` 索引与外层引号。
#[cfg(any(target_os = "windows", test))]
fn display_icon_object(raw: &str) -> Option<&str> {
    let icon = match raw.trim().rsplit_once(',') {
        Some((path, index)) if index.trim().parse::<i32>().is_ok() => path.trim_end(),
        _ => raw.trim(),
    };
    let path = if let Some(quoted) = icon.strip_prefix('"') {
        quoted.strip_suffix('"')?
    } else {
        icon
    };
    (!path.is_empty() && !path.contains('"')).then_some(path)
}

#[cfg(any(target_os = "windows", test))]
fn normalize_display_icon_path(raw: &str) -> Option<String> {
    normalize_win_path(display_icon_object(raw)?)
}

/// 判断归一化后的目录是否为过宽的系统公共根目录（不可用于路径归属匹配）。
#[cfg(any(target_os = "windows", test))]
fn is_generic_root_dir(norm_dir: &str) -> bool {
    // 驱动器根（如 `c:` 或 `c:\`）或相对单段路径均过宽。
    let Some(rest) = norm_dir.get(2..).and_then(|s| s.strip_prefix('\\')) else {
        return true;
    };
    if rest.is_empty() {
        return true;
    }
    matches!(
        rest,
        "windows"
            | "windows\\system32"
            | "windows\\syswow64"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "users"
    ) || (rest.starts_with("users\\") && rest.matches('\\').count() <= 1)
        || rest.ends_with("\\appdata\\local")
        || rest.ends_with("\\appdata\\roaming")
        || rest.ends_with("\\appdata\\local\\programs")
}

#[cfg(any(target_os = "windows", test))]
fn is_descendant_or_equal(child: &str, parent: &str) -> bool {
    child == parent
        || child
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('\\'))
}

/// Authority uses unambiguous, local drive paths, never NT namespaces,
/// relative paths, short aliases, ADS, or parent traversal.
#[cfg(any(target_os = "windows", test))]
fn product_path(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = if let Some(quoted) = raw.strip_prefix('"') {
        quoted.strip_suffix('"')?
    } else {
        raw
    };
    // `\\?\C:\...` names the same local file; other `\\` forms stay rejected.
    let raw = yezi_model::path_utils::strip_verbatim_drive_str(raw);
    if raw.contains(['%', '~', '"', '\u{fffd}'])
        || raw.chars().any(char::is_control)
        || (raw.starts_with(r"\\") || raw.starts_with("//"))
    {
        return None;
    }
    let norm = normalize_win_path(raw)?;
    if !matches!(norm.as_bytes(),[drive,b':',b'\\',..] if drive.is_ascii_alphabetic())
        || norm[3..].split('\\').any(|part| {
            part.is_empty()
                || part.ends_with(['.', ' '])
                || part.chars().any(|ch| ":*?<>|\"".contains(ch))
        })
    {
        return None;
    }
    Some(norm)
}

/// Only exact executable evidence can authorize the entry. Even an exact
/// name or broad InstallLocation and a sibling executable cannot.
#[cfg(any(target_os = "windows", test))]
fn candidate_matches_install_path(cand: &RegUninstallCandidate, install_path: &str) -> bool {
    let Some(main) = product_path(install_path).filter(|p| p.ends_with(".exe")) else {
        return false;
    };
    let Some(dir) = parent_dir_of_norm(&main).filter(|d| !is_generic_root_dir(d)) else {
        return false;
    };
    if cand
        .display_icon
        .as_deref()
        .and_then(display_icon_object)
        .and_then(product_path)
        .as_ref()
        != Some(&main)
    {
        return false;
    }
    if cand
        .install_location
        .as_deref()
        .is_some_and(|loc| product_path(loc).as_ref() != Some(&dir))
    {
        return false;
    }

    let (exe, _) = super::uninstall::parse_uninstaller_command(&cand.uninstall_string);
    if exe.eq_ignore_ascii_case("msiexec.exe") || exe.eq_ignore_ascii_case("msiexec") {
        // The native enumerator additionally binds this product code to the
        // original registration key. A command string alone is not authority.
        return cand.install_location.is_some();
    }
    product_path(&exe)
        .filter(|path| path.ends_with(".exe") && path != &main)
        .and_then(|path| parent_dir_of_norm(&path))
        .as_ref()
        == Some(&dir)
}

/// Ownership is intentionally broader than execution authority: any
/// plausible association is enough to block standalone-file removal.
#[cfg(any(target_os = "windows", test))]
fn candidate_may_own_path(cand: &RegUninstallCandidate, install_path: &str) -> bool {
    let Some(main) = normalize_win_path(install_path) else {
        return true;
    };
    let (program, _) = super::uninstall::parse_uninstaller_command(&cand.uninstall_string);
    let command_dir = normalize_win_path(&program).and_then(|p| parent_dir_of_norm(&p));
    let install = cand
        .install_location
        .as_deref()
        .and_then(normalize_win_path);
    let icon = cand
        .display_icon
        .as_deref()
        .and_then(normalize_display_icon_path);
    if icon.as_ref() == Some(&main) {
        return true;
    }
    let icon_dir = icon.and_then(|s| parent_dir_of_norm(&s));
    install
        .as_deref()
        .is_some_and(|dir| is_descendant_or_equal(&main, dir))
        || [icon_dir, command_dir]
            .into_iter()
            .flatten()
            .any(|dir| !is_generic_root_dir(&dir) && is_descendant_or_equal(&main, &dir))
}

#[cfg(any(target_os = "windows", test))]
fn windows_ownership(
    registrations: std::io::Result<Vec<RegUninstallCandidate>>,
    install_path: &str,
) -> Option<Option<super::AssetKind>> {
    let Ok(rows) = registrations else {
        return Some(None);
    };
    let mut plausible = rows
        .iter()
        .filter(|c| candidate_may_own_path(c, install_path));
    let hit = plausible.next()?;
    if plausible.next().is_some() || !candidate_matches_install_path(hit, install_path) {
        return Some(None);
    }
    let (program, _) = super::uninstall::parse_uninstaller_command(&hit.uninstall_string);
    Some(Some(
        if program.eq_ignore_ascii_case("msiexec.exe") || program.eq_ignore_ascii_case("msiexec") {
            super::AssetKind::Msi
        } else {
            super::AssetKind::SetupExe
        },
    ))
}

/// Names corroborate a unique path match; neither name nor cache authorizes execution.
#[cfg(any(target_os = "windows", test))]
fn select_uninstaller_from_candidates(
    candidates: &[RegUninstallCandidate],
    app_name: &str,
    app_id: &str,
    install_path: &str,
) -> Option<String> {
    let names = |c: &RegUninstallCandidate| {
        uninstall_display_name_matches(&c.display_name, app_name, app_id)
            || (!app_name.is_empty()
                && c.display_name
                    .to_lowercase()
                    .starts_with(&format!("{} ", app_name.to_lowercase())))
    };
    let mut hits = candidates
        .iter()
        .filter(|c| names(c) && candidate_matches_install_path(c, install_path));
    let hit = hits.next()?;
    // The same command registered in several views or hives is one uninstaller.
    let same_command = |c: &RegUninstallCandidate| {
        c.uninstall_string
            .trim()
            .eq_ignore_ascii_case(hit.uninstall_string.trim())
    };
    if hits.any(|c| !same_command(c)) {
        return None;
    }
    let main = product_path(install_path)?;
    let dir = parent_dir_of_norm(&main)?;
    let conflicting = candidates.iter().any(|c| {
        !std::ptr::eq(c, hit)
            && !same_command(c)
            && (c
                .display_icon
                .as_deref()
                .and_then(normalize_display_icon_path)
                .as_ref()
                == Some(&main)
                || (names(c)
                    && c.install_location
                        .as_deref()
                        .and_then(normalize_win_path)
                        .as_ref()
                        == Some(&dir)))
    });
    (!conflicting).then(|| hit.uninstall_string.trim().to_owned())
}

#[cfg(any(windows, test))]
#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Registration {
    machine: bool,
    view: u32,
    executable_binding_ok: bool,
    key: String,
    candidate: RegUninstallCandidate,
}

/// `KEY_WOW64_64KEY`.
#[cfg(any(windows, test))]
const NATIVE_VIEW: u32 = 0x0100;

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RegistrationError {
    NotFound(String),
    Contradictory(String),
}

#[cfg(any(windows, test))]
impl Registration {
    #[cfg(windows)]
    pub(super) fn current(
        app: &yezi_model::models::InstalledApp,
    ) -> Result<Self, RegistrationError> {
        let entries = registrations()
            .map_err(|e| RegistrationError::NotFound(format!("无法核实官方卸载注册信息：{e}")))?;
        Self::for_app(entries, app)
    }

    /// An `msiexec /x` command must name a valid ProductCode. When the
    /// registration key is itself a ProductCode it must be the same one;
    /// free-form key names (common for InstallShield) are not a contradiction.
    fn command_is_bound(key_name: &str, command: &str) -> bool {
        let (program, args) = super::uninstall::parse_uninstaller_command(command);
        if !matches!(
            program.to_ascii_lowercase().as_str(),
            "msiexec" | "msiexec.exe"
        ) {
            return true;
        }
        let Some(product) = super::platform::windows::msi_product(&args) else {
            return false;
        };
        let key_is_product =
            super::platform::windows::msi_product(&[format!("/x{key_name}")]).is_some();
        !key_is_product || product.eq_ignore_ascii_case(key_name)
    }

    fn for_app(
        entries: Vec<Self>,
        app: &yezi_model::models::InstalledApp,
    ) -> Result<Self, RegistrationError> {
        let candidates = entries
            .iter()
            .map(|r| r.candidate.clone())
            .collect::<Vec<_>>();
        let cmd = select_uninstaller_from_candidates(
            &candidates,
            &app.app_name,
            &app.app_id,
            &app.install_path,
        )
        .ok_or_else(|| {
            RegistrationError::NotFound(
                "未找到唯一匹配的官方卸载程序，请手动卸载或选择「从列表移除」".into(),
            )
        })?;
        // Duplicates of the chosen command: prefer the registration that
        // points at this installation, then the native 64-bit view.
        let index = entries
            .iter()
            .enumerate()
            .filter(|(_, r)| r.command().eq_ignore_ascii_case(&cmd))
            .max_by_key(|(i, r)| {
                (
                    candidate_matches_install_path(&r.candidate, &app.install_path),
                    r.view == NATIVE_VIEW,
                    std::cmp::Reverse(*i),
                )
            })
            .map(|(i, _)| i)
            .ok_or_else(|| RegistrationError::NotFound("未找到当前注册项".into()))?;
        if !entries[index].executable_binding_ok {
            return Err(RegistrationError::Contradictory(
                "官方卸载命令指向的 MSI 产品与注册项不一致".into(),
            ));
        }
        entries
            .into_iter()
            .nth(index)
            .ok_or_else(|| RegistrationError::NotFound("未找到当前注册项".into()))
    }

    #[cfg(windows)]
    pub(super) fn resource(&self) -> String {
        format!(
            "{}\\{}",
            if self.machine { "HKLM" } else { "HKCU" },
            self.key
        )
    }

    pub(super) fn command(&self) -> &str {
        &self.candidate.uninstall_string
    }

    #[cfg(windows)]
    pub(super) fn confirm_absent(&self) -> Result<(), String> {
        use winreg::{enums::*, RegKey};
        let root = if self.machine {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        match RegKey::predef(root).open_subkey_with_options_flags(
            &self.key,
            REG_OPTION_OPEN_LINK,
            KEY_READ | self.view,
        ) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("无法核对卸载注册项：{e}")),
            Ok(_) => Err("原卸载注册项仍存在，请核对卸载结果".into()),
        }
    }
}

#[cfg(windows)]
fn registrations() -> std::io::Result<Vec<Registration>> {
    use winreg::{enums::*, RegKey};
    const SUBPATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    fn field(key: &RegKey, name: &str) -> std::io::Result<Option<String>> {
        match key.get_value::<String, _>(name) {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn reject_link(key: &RegKey) -> std::io::Result<()> {
        match key.get_raw_value("SymbolicLinkValue") {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
            Ok(_) => Err(std::io::Error::other("卸载注册项是链接")),
        }
    }
    let targets = [
        (true, KEY_WOW64_64KEY),
        (true, KEY_WOW64_32KEY),
        // This per-user Software subtree is shared, not redirected.
        (false, KEY_WOW64_64KEY),
    ];
    let mut collected = Vec::new();
    for (machine, view) in targets {
        let hive = if machine {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        let flags = KEY_READ | view;
        let uninstall_key = match RegKey::predef(hive).open_subkey_with_options_flags(
            SUBPATH,
            REG_OPTION_OPEN_LINK,
            flags,
        ) {
            Ok(key) => key,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        reject_link(&uninstall_key)?;
        for key_name in uninstall_key.enum_keys() {
            let key_name = key_name?;
            // One unreadable or linked entry says nothing about the others.
            let read = || -> std::io::Result<_> {
                let app_key = uninstall_key.open_subkey_with_options_flags(
                    &key_name,
                    REG_OPTION_OPEN_LINK,
                    flags,
                )?;
                reject_link(&app_key)?;
                Ok((
                    field(&app_key, "UninstallString")?.unwrap_or_default(),
                    field(&app_key, "DisplayName")?.unwrap_or_default(),
                    field(&app_key, "InstallLocation")?.filter(|v| !v.trim().is_empty()),
                    field(&app_key, "DisplayIcon")?.filter(|v| !v.trim().is_empty()),
                ))
            };
            let Ok((command, display_name, install_location, display_icon)) = read() else {
                continue;
            };
            let uninst = command.trim();
            let executable_binding_ok = Registration::command_is_bound(&key_name, uninst);
            let key = format!(r"{SUBPATH}\{key_name}");
            collected.push(Registration {
                machine,
                view,
                key,
                executable_binding_ok,
                candidate: RegUninstallCandidate {
                    display_name,
                    install_location,
                    display_icon,
                    uninstall_string: uninst.into(),
                },
            });
        }
    }
    Ok(collected)
}

#[cfg(windows)]
fn collect_windows_uninstall_candidates() -> std::io::Result<Vec<RegUninstallCandidate>> {
    Ok(registrations()?
        .into_iter()
        .map(|r| {
            let mut candidate = r.candidate;
            if !r.executable_binding_ok {
                candidate.uninstall_string.clear();
            }
            candidate
        })
        .collect())
}

/// Probe system package ownership. On Windows, `Some(None)` means ownership
/// is plausible or could not be excluded. Only a completed probe with no
/// association returns `None`; callers must not delete a file on uncertainty.
pub fn probe_system_package_ownership(install_path: &str) -> Option<Option<super::AssetKind>> {
    let clean = install_path.trim().trim_matches('"');
    if clean.is_empty() {
        return None;
    }

    #[cfg(target_os = "windows")]
    {
        windows_ownership(collect_windows_uninstall_candidates(), clean)
    }

    #[cfg(target_os = "linux")]
    {
        super::platform::linux::probe_package_owner_by_path(clean)
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// 自动嗅探或构造已安装应用的系统卸载命令行
pub fn resolve_uninstaller_command(
    app_name: &str,
    app_id: &str,
    install_path: &str,
    existing_command: Option<&str>,
) -> Option<String> {
    resolve_uninstaller_command_in(app_name, app_id, install_path, existing_command, None)
}

/// 同 [`resolve_uninstaller_command`]；`registry` 为调用方已枚举的系统应用条目
/// （`AppScanner::scan_system_apps` 结果），批量场景传入以复用，免去逐个应用重复遍历
/// 三棵卸载注册表根；`None` 时现场枚举注册表。
pub fn resolve_uninstaller_command_in(
    app_name: &str,
    app_id: &str,
    install_path: &str,
    existing_command: Option<&str>,
    registry: Option<&[yezi_scanner::ScannedRawApp]>,
) -> Option<String> {
    #[cfg(not(target_os = "windows"))]
    let _ = (app_name, app_id, install_path, registry);
    #[cfg(not(windows))]
    let _ = existing_command;
    #[cfg(target_os = "windows")]
    {
        let candidates: Vec<RegUninstallCandidate> = match registry {
            Some(entries) => entries
                .iter()
                .map(|e| RegUninstallCandidate {
                    display_name: e.display_name.clone(),
                    install_location: e.install_location.clone().filter(|s| !s.trim().is_empty()),
                    display_icon: e.display_icon.clone(),
                    uninstall_string: e
                        .uninstall_string
                        .as_deref()
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                })
                .collect(),
            None => collect_windows_uninstall_candidates().ok()?,
        };

        let hit = select_uninstaller_from_candidates(&candidates, app_name, app_id, install_path)?;
        if existing_command
            .map(str::trim)
            .is_some_and(|cmd| !cmd.is_empty() && cmd != hit)
        {
            return None;
        }
        Some(hit)
    }
    #[cfg(not(windows))]
    None
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod shortcut_name_tests;
