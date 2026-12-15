#[cfg(any(target_os = "windows", test))]
use std::path::Path;
use std::path::PathBuf;

pub use yezi_model::path_utils::{is_windows_network_path, sanitize_dir_name};
pub use yezi_scanner::paths::{
    default_download_dir, default_portable_base_dir, dirs_or_fallback, dirs_or_fallback_with_base,
    expand_env_path, user_home_dir,
};

/// 枚举当前应用可能拥有的便携隔离目录（自定义 `portable_dir` 优先，兼顾默认目录）。
pub fn resolve_owned_portable_dirs(
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = custom_portable_dir {
        let trimmed = base.trim();
        if !trimmed.is_empty() {
            dirs.push(dirs_or_fallback_with_base(app_id, Some(trimmed)));
        }
    }
    let default_dir = dirs_or_fallback(app_id);
    if !dirs.contains(&default_dir) {
        dirs.push(default_dir);
    }
    let legacy = yezi_model::path_utils::legacy_dir_name(app_id);
    let old = dirs
        .iter()
        .map(|d| d.with_file_name(&legacy))
        .collect::<Vec<_>>();
    for dir in old {
        if !dirs.contains(&dir) {
            dirs.push(dir)
        }
    }
    dirs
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

#[cfg(target_os = "windows")]
pub(super) fn create_desktop_shortcut(
    desktop: &Path,
    app_name: &str,
    exe_path: &Path,
) -> Option<(PathBuf, String)> {
    use std::os::windows::process::CommandExt;
    if !exe_path.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    let name = format!("{}.lnk", sanitize_shortcut_name(app_name));
    if !super::single_file::safe_component(&name) {
        return None;
    }
    let link = desktop.join(&name);
    if !std::fs::symlink_metadata(&link).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return None;
    }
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
    super::leftovers::quarantine_file(&generated, &link, &proof).ok()?;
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

/// 去除 `-` / `_` / `.` / 空白后的紧凑小写形式，用于 `my-tool.app` 与 `mytoolapp` 的全等校验。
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

/// 判断路径是否像文件（实盘为文件，或以常见可执行/图标扩展名结尾）。
#[cfg(any(target_os = "windows", test))]
fn looks_like_file_path(norm: &str) -> bool {
    if Path::new(norm).is_file() {
        return true;
    }
    const FILE_EXTS: &[&str] = &[
        ".exe", ".ico", ".lnk", ".bat", ".cmd", ".com", ".msi", ".dll",
    ];
    FILE_EXTS.iter().any(|ext| norm.ends_with(ext))
}

/// 剥离 `DisplayIcon` 末尾 `,N` 索引并归一化路径。
#[cfg(any(target_os = "windows", test))]
fn normalize_display_icon_path(raw: &str) -> Option<String> {
    fn strip_idx(s: &str) -> &str {
        match s.rsplit_once(',') {
            Some((pre, suf))
                if !suf.trim().is_empty()
                    && suf.trim().chars().all(|c| c.is_ascii_digit() || c == '-') =>
            {
                pre.trim_end()
            }
            _ => s,
        }
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let outer = strip_idx(trimmed);
    let unquoted = match outer.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => outer,
    };
    normalize_win_path(strip_idx(unquoted.trim()))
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

/// 两个具体目录相同或互为直接/嵌套子目录（严格按 `\` 路径段边界判定）。
#[cfg(any(target_os = "windows", test))]
fn dirs_overlap_strictly(a: &str, b: &str) -> bool {
    if is_generic_root_dir(a) || is_generic_root_dir(b) {
        return false;
    }
    if a == b {
        return true;
    }
    let is_child = |child: &str, parent: &str| {
        child.len() > parent.len()
            && child.starts_with(parent)
            && child.as_bytes().get(parent.len()) == Some(&b'\\')
    };
    is_child(a, b) || is_child(b, a)
}

/// 判断注册表候选条目是否与已知 `install_path` 匹配：依次核对 `InstallLocation`、
/// `DisplayIcon`（文件或其父目录）与 `UninstallString` 可执行程序父目录。
#[cfg(any(target_os = "windows", test))]
fn candidate_matches_install_path(cand: &RegUninstallCandidate, install_path: &str) -> bool {
    let Some(norm_install) = normalize_win_path(install_path) else {
        return false;
    };
    let install_dir = if looks_like_file_path(&norm_install) {
        parent_dir_of_norm(&norm_install)
    } else {
        Some(norm_install.clone())
    };
    let Some(install_dir) = install_dir else {
        return false;
    };
    if is_generic_root_dir(&install_dir) {
        return false;
    }

    if is_windows_network_path(cand.uninstall_string.trim().trim_start_matches('"')) {
        return false;
    }
    let (exe, _) = super::uninstall::parse_uninstaller_command(&cand.uninstall_string);
    let msi = exe.eq_ignore_ascii_case("msiexec.exe") || exe.eq_ignore_ascii_case("msiexec");
    let command_dir = normalize_win_path(&exe).and_then(|s| parent_dir_of_norm(&s));
    let root = match cand.install_location.as_deref() {
        Some(s) => normalize_win_path(s),
        None if !msi && cand.display_icon.is_some() => command_dir.clone(),
        None => None,
    };
    let Some(root) = root else { return false };
    let belongs = |dir: &str| dirs_overlap_strictly(dir, &root) && dir.starts_with(&root);
    if !belongs(&install_dir) || (!msi && !command_dir.as_deref().is_some_and(belongs)) {
        return false;
    }
    if let Some(raw) = &cand.display_icon {
        let Some(icon) = normalize_display_icon_path(raw) else {
            return false;
        };
        if icon.ends_with(".exe") && looks_like_file_path(&norm_install) && icon != norm_install {
            return false;
        }
        if !parent_dir_of_norm(&icon).as_deref().is_some_and(belongs) {
            return false;
        }
    }
    true
}

/// Names corroborate a unique path match; neither name nor cache authorizes execution.
#[cfg(any(target_os = "windows", test))]
fn select_uninstaller_from_candidates(
    candidates: &[RegUninstallCandidate],
    app_name: &str,
    app_id: &str,
    install_path: &str,
) -> Option<String> {
    let mut hits = candidates.iter().filter(|c| {
        !c.uninstall_string.trim().is_empty()
            && candidate_matches_install_path(c, install_path)
            && (uninstall_display_name_matches(&c.display_name, app_name, app_id)
                || (!app_name.is_empty()
                    && c.display_name
                        .to_lowercase()
                        .starts_with(&format!("{} ", app_name.to_lowercase()))))
    });
    let hit = hits.next()?;
    hits.next()
        .is_none()
        .then(|| hit.uninstall_string.trim().to_string())
}

#[cfg(windows)]
#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Registration {
    machine: bool,
    key: String,
    candidate: RegUninstallCandidate,
}

#[cfg(windows)]
impl Registration {
    pub(super) fn current(app: &yezi_model::models::InstalledApp) -> Result<Self, String> {
        let entries = registrations().map_err(|e| format!("无法核实官方卸载注册信息：{e}"))?;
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
        .ok_or("未找到唯一匹配的官方卸载程序，请手动卸载或选择「从列表移除」")?;
        let mut matches = entries.into_iter().filter(|r| r.command() == cmd);
        let hit = matches.next().ok_or("未找到当前注册项")?;
        if matches.next().is_some() {
            return Err("多个注册项指向相同命令，请手动卸载或选择「从列表移除」".into());
        }
        Ok(hit)
    }

    pub(super) fn command(&self) -> &str {
        &self.candidate.uninstall_string
    }

    pub(super) fn confirm_absent(&self) -> Result<(), String> {
        use winreg::{enums::*, RegKey};
        let root = if self.machine {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        match RegKey::predef(root).open_subkey(&self.key) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("无法核对卸载注册项：{e}")),
            Ok(_) => Err("原卸载注册项仍存在，请核对卸载结果".into()),
        }
    }
}

#[cfg(windows)]
fn registrations() -> std::io::Result<Vec<Registration>> {
    use winreg::{enums::*, RegKey};
    let targets = [
        (true, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
        (
            true,
            r"Software\Wow6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            false,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let mut collected = Vec::new();
    for (machine, subpath) in targets {
        let hive = if machine {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        let uninstall_key = match RegKey::predef(hive).open_subkey(subpath) {
            Ok(key) => key,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for key_name in uninstall_key.enum_keys() {
            let key_name = key_name?;
            let app_key = uninstall_key.open_subkey(&key_name)?;
            let Ok(uninst) = app_key.get_value::<String, _>("UninstallString") else {
                continue;
            };
            let uninst = uninst.trim().to_string();
            if uninst.is_empty() || is_windows_network_path(uninst.trim_start_matches('"')) {
                continue;
            }
            let (program, args) = super::uninstall::parse_uninstaller_command(&uninst);
            if matches!(
                program.to_ascii_lowercase().as_str(),
                "msiexec" | "msiexec.exe"
            ) && super::platform::windows::msi_product(&args)
                .is_none_or(|product| !product.eq_ignore_ascii_case(&key_name))
            {
                continue;
            }
            collected.push(Registration {
                machine,
                key: format!(r"{subpath}\{key_name}"),
                candidate: RegUninstallCandidate {
                    display_name: app_key
                        .get_value::<String, _>("DisplayName")
                        .unwrap_or_default(),
                    install_location: app_key.get_value::<String, _>("InstallLocation").ok(),
                    display_icon: app_key.get_value::<String, _>("DisplayIcon").ok(),
                    uninstall_string: uninst,
                },
            });
        }
    }
    Ok(collected)
}

#[cfg(windows)]
fn collect_windows_uninstall_candidates() -> Option<Vec<RegUninstallCandidate>> {
    Some(
        registrations()
            .ok()?
            .into_iter()
            .map(|r| r.candidate)
            .collect(),
    )
}

/// 探测 `system_import` 路径是否由系统安装包托管（Windows 卸载注册表路径锚定 / Linux `dpkg -S` 或 `rpm -qf`）。
pub fn probe_system_package_ownership(install_path: &str) -> Option<Option<super::AssetKind>> {
    let clean = install_path.trim().trim_matches('"');
    if clean.is_empty() {
        return None;
    }

    #[cfg(target_os = "windows")]
    {
        let candidates = collect_windows_uninstall_candidates()?;
        if let Some(hit) = candidates
            .into_iter()
            .find(|c| candidate_matches_install_path(c, clean))
        {
            let lower = hit.uninstall_string.to_ascii_lowercase();
            let kind_hint = if lower.contains("msiexec") {
                Some(super::AssetKind::Msi)
            } else {
                Some(super::AssetKind::SetupExe)
            };
            return Some(kind_hint);
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some((kind, _)) = super::platform::linux::resolve_package_owner_by_path(clean) {
            return Some(Some(kind));
        }
    }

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
                .filter_map(|e| {
                    let uninst = e.uninstall_string.as_deref()?.trim();
                    if uninst.is_empty() {
                        return None;
                    }
                    Some(RegUninstallCandidate {
                        display_name: e.display_name.clone(),
                        install_location: e.install_location.clone(),
                        display_icon: e.display_icon.clone(),
                        uninstall_string: uninst.to_string(),
                    })
                })
                .collect(),
            None => collect_windows_uninstall_candidates()?,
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
