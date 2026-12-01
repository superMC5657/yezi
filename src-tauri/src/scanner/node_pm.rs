//! 零子进程 Node 全局包管理器发现器（npm / pnpm / yarn / bun）与 `package.json` 解析器。
//! 全程仅通过环境变量、只读配置文件、PATH 前缀推导与文件系统枚举发现全局工具，
//! 绝不调用 `npm root -g` 等外部子进程，且绝不读取 `.npmrc` 中的 `_authToken` 等凭据。

use super::types::SourceKind;
use super::version::normalize_path;
use super::{AppScanner, ScannedRawApp};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 严格校验 npm 包名（支持 `@scope/name` 与 `name`，拒绝空白、控制字符、shell 元字符与 URL/路径穿越）。
pub fn validate_npm_package_name(pkg: &str) -> Result<&str, String> {
    if pkg != pkg.trim() || pkg.is_empty() || pkg.len() > 214 {
        return Err("npm 包名不能为空且长度不得超过 214 个字符".to_string());
    }
    if pkg
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '&' | '|' | ';' | '<' | '>' | '^' | '$' | '(' | ')' | '`' | '\\' | '"' | '\''))
    {
        return Err(format!("npm 包名包含非法字符: {}", pkg));
    }
    if pkg.contains("..") || pkg.contains("://") || pkg.starts_with("git+") {
        return Err(format!("npm 包名格式非法: {}", pkg));
    }

    let valid_part = |s: &str| -> bool {
        !s.is_empty()
            && !s.starts_with('.')
            && !s.starts_with('_')
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-' | b'~'))
    };

    if let Some(rest) = pkg.strip_prefix('@') {
        let Some((scope, name)) = rest.split_once('/') else {
            return Err(format!("scoped npm 包名缺少 `/`: {}", pkg));
        };
        if name.contains('/') || !valid_part(scope) || !valid_part(name) {
            return Err(format!("npm 包名格式非法: {}", pkg));
        }
    } else if pkg.contains('/') || !valid_part(pkg) {
        return Err(format!("npm 包名格式非法: {}", pkg));
    }

    Ok(pkg)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeGlobalRoot {
    pub node_modules_dir: PathBuf,
    pub bin_dir: Option<PathBuf>,
    pub source_kind: SourceKind,
}

/// 将 `package.json` 中的 `repository` 字符串归一化为 canonical 仓库坐标（如 `owner/repo`）。
pub fn normalize_repo_coord(raw: &str) -> Option<String> {
    let mut s = raw.trim().trim_matches('"').trim_matches('\'').trim();
    if s.is_empty() || s.chars().any(char::is_control) {
        return None;
    }
    if let Some(rest) = s.strip_prefix("git+") {
        s = rest.trim();
    }

    // SCP 形态：git@github.com:owner/repo.git
    if let Some(after_at) = s.strip_prefix("git@") {
        if let Some((host, path)) = after_at.split_once(':') {
            if !host.is_empty() && !path.is_empty() && !host.contains('/') {
                let path = path.trim_start_matches('/');
                let url = format!("https://{host}/{path}");
                return crate::forge::canonical_app_id(&url);
            }
        }
    }

    // ssh://git@host[:port]/owner/repo.git 或 git://host/owner/repo.git
    for scheme in ["ssh://", "git://"] {
        if let Some(rest) = s.strip_prefix(scheme) {
            let without_user = rest
                .split_once('@')
                .map(|(_, after)| after)
                .unwrap_or(rest);
            let url = format!("https://{without_user}");
            return crate::forge::canonical_app_id(&url);
        }
    }

    crate::forge::canonical_app_id(s)
}

/// `homepage` 仅在明确指向已知托管平台（GitHub / GitLab / Codeberg）时归一化为仓库坐标，
/// 防止普通官网链接（如 `https://opencode.ai/docs/en`）被误判为自建 Gitea 仓库。
pub fn normalize_homepage_repo_coord(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let coord = crate::forge::RepositoryUrlParser::parse(trimmed)?;
    if matches!(
        coord.forge,
        crate::forge::ForgeType::GitHub
            | crate::forge::ForgeType::GitLab
            | crate::forge::ForgeType::Codeberg
    ) && coord.forge.matches_host(&coord.host)
    {
        Some(coord.to_app_id().to_lowercase())
    } else {
        None
    }
}

/// 只读解析 `.npmrc` 中的 `prefix=`，忽略注释与所有凭据字段（`_authToken`、`_auth`、`_password` 等）。
pub fn parse_npmrc_prefix(content: &str) -> Option<String> {
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let key_clean = key.trim();
        if !key_clean.eq_ignore_ascii_case("prefix") {
            continue;
        }
        let val_clean = strip_inline_comment_and_quotes(val);
        if !val_clean.is_empty() && !val_clean.chars().any(char::is_control) {
            return Some(val_clean);
        }
    }
    None
}

/// 只读解析 pnpm rc（`global-dir=` / `pnpm-home=`），忽略注释与凭据字段。
pub fn parse_pnpm_rc(content: &str) -> (Option<String>, Option<String>) {
    let mut global_dir = None;
    let mut pnpm_home = None;
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let key_clean = key.trim();
        let val_clean = strip_inline_comment_and_quotes(val);
        if val_clean.is_empty() || val_clean.chars().any(char::is_control) {
            continue;
        }
        if key_clean.eq_ignore_ascii_case("global-dir") && global_dir.is_none() {
            global_dir = Some(val_clean);
        } else if key_clean.eq_ignore_ascii_case("pnpm-home") && pnpm_home.is_none() {
            pnpm_home = Some(val_clean);
        }
    }
    (global_dir, pnpm_home)
}

fn strip_inline_comment_and_quotes(raw: &str) -> String {
    let t = raw.trim();
    if let Some(quoted) = t
        .strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .or_else(|| t.strip_prefix('\'').and_then(|rest| rest.split('\'').next()))
    {
        return quoted.trim().to_string();
    }
    let without_comment = t
        .split(" #")
        .next()
        .unwrap_or(t)
        .split(" ;")
        .next()
        .unwrap_or(t);
    without_comment.trim().to_string()
}

/// 从目录路径特征推断自定义 Node 全局目录所属包管理器（默认 Npm）。
pub fn infer_pm_kind_from_path(dir: &Path) -> SourceKind {
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    if lower.contains("pnpm") {
        SourceKind::Pnpm
    } else if lower.contains("yarn") {
        SourceKind::Yarn
    } else if lower.contains(".bun") || lower.contains("\\bun\\") || lower.contains("/bun/") {
        SourceKind::Bun
    } else {
        SourceKind::Npm
    }
}

fn extract_author(val: &serde_json::Value) -> Option<String> {
    match val.get("author") {
        Some(serde_json::Value::String(s)) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        Some(serde_json::Value::Object(map)) => map
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn extract_cli_command(val: &serde_json::Value, unscoped_name: &str) -> Option<String> {
    match val.get("bin") {
        Some(serde_json::Value::String(s)) => {
            let t = s.trim();
            (!t.is_empty() && is_safe_bin_name(unscoped_name))
                .then(|| unscoped_name.to_string())
        }
        Some(serde_json::Value::Object(map)) => {
            if let Some(matching) = map
                .keys()
                .find(|k| k.eq_ignore_ascii_case(unscoped_name) && is_safe_bin_name(k))
            {
                return Some(matching.clone());
            }
            map.keys()
                .find(|k| is_safe_bin_name(k))
                .cloned()
        }
        _ => None,
    }
}

fn is_safe_bin_name(cmd: &str) -> bool {
    let t = cmd.trim();
    !t.is_empty()
        && !t.contains(['/', '\\', ' '])
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn extract_repo_coord(val: &serde_json::Value) -> Option<String> {
    let repo_raw = match val.get("repository") {
        Some(serde_json::Value::String(s)) => Some(s.trim().to_string()),
        Some(serde_json::Value::Object(map)) => map
            .get("url")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string()),
        _ => None,
    }
    .filter(|s| !s.is_empty());

    if let Some(raw) = repo_raw {
        if let Some(coord) = normalize_repo_coord(&raw) {
            return Some(coord);
        }
    }
    val.get("homepage")
        .and_then(|v| v.as_str())
        .and_then(normalize_homepage_repo_coord)
}

fn resolve_shim_in_bin_dir(bin_dir: &Path, cli_cmd: &str) -> Option<PathBuf> {
    if !bin_dir.is_dir() || !is_safe_bin_name(cli_cmd) {
        return None;
    }
    #[cfg(target_os = "windows")]
    let candidates = [
        format!("{cli_cmd}.cmd"),
        format!("{cli_cmd}.ps1"),
        format!("{cli_cmd}.exe"),
        cli_cmd.to_string(),
    ];
    #[cfg(not(target_os = "windows"))]
    let candidates = [cli_cmd.to_string()];

    for name in candidates {
        let p = bin_dir.join(&name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// 解析单个已解包 Node 包的 `package.json`（只取 CLI 工具或带仓库坐标的包，过滤纯内部库）。
pub fn parse_package_json_value(
    val: &serde_json::Value,
    pkg_dir: &Path,
    bin_dir: Option<&Path>,
    source_kind: SourceKind,
) -> Option<ScannedRawApp> {
    let full_name = val.get("name").and_then(|v| v.as_str())?.trim().to_string();
    if full_name.is_empty() {
        return None;
    }
    let unscoped = full_name
        .rsplit('/')
        .next()
        .unwrap_or(&full_name)
        .trim()
        .to_string();
    if unscoped.is_empty() {
        return None;
    }
    let cli_command = extract_cli_command(val, &unscoped);
    let repository_url = extract_repo_coord(val);
    if cli_command.is_none() && repository_url.is_none() {
        return None;
    }

    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let publisher = extract_author(val);
    let pkg_dir_str = pkg_dir.to_string_lossy().to_string();

    let shim_path = cli_command
        .as_deref()
        .and_then(|cmd| bin_dir.and_then(|b| resolve_shim_in_bin_dir(b, cmd)))
        .or_else(|| {
            // 某些版本管理器将 shim 直接放在 `node_modules/.bin`
            let dot_bin = pkg_dir
                .ancestors()
                .find(|a| {
                    a.file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("node_modules"))
                })
                .map(|nm| nm.join(".bin"));
            cli_command
                .as_deref()
                .and_then(|cmd| dot_bin.and_then(|b| resolve_shim_in_bin_dir(&b, cmd)))
        })
        .map(|p| p.to_string_lossy().to_string());

    Some(ScannedRawApp {
        display_name: unscoped,
        display_version: version,
        publisher,
        install_location: Some(pkg_dir_str.clone()),
        display_icon: shim_path,
        uninstall_string: None,
        installed_at: AppScanner::detect_path_installed_at(&pkg_dir_str),
        registry_key: Some(full_name.clone()),
        source_kind: Some(source_kind),
        repository_url,
        package_name: Some(full_name),
        cli_command,
    })
}

pub fn parse_package_json_file(
    pkg_dir: &Path,
    bin_dir: Option<&Path>,
    source_kind: SourceKind,
) -> Option<ScannedRawApp> {
    let pkg_json = pkg_dir.join("package.json");
    if !pkg_json.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&pkg_json).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    parse_package_json_value(&val, pkg_dir, bin_dir, source_kind)
}

fn is_ignored_node_pkg_entry(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with('.')
        || matches!(lower.as_str(), "npm" | "corepack" | "node_modules")
}

/// 扫描单个全局 `node_modules` 目录（仅顶层 `<pkg>` 与 `@scope/<pkg>`，绝不递归包内部 `node_modules`）。
pub fn scan_node_modules_dir(
    node_modules_dir: &Path,
    bin_dir: Option<&Path>,
    source_kind: SourceKind,
) -> Vec<ScannedRawApp> {
    if !node_modules_dir.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(node_modules_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    let mut out = Vec::new();
    for entry in dirs {
        let Some(name) = entry.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if is_ignored_node_pkg_entry(name) {
            continue;
        }
        if name.starts_with('@') {
            if let Ok(scoped_entries) = std::fs::read_dir(&entry) {
                let mut sub_dirs: Vec<PathBuf> = scoped_entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect();
                sub_dirs.sort();
                for sub in sub_dirs {
                    let Some(sub_name) = sub.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if is_ignored_node_pkg_entry(sub_name) {
                        continue;
                    }
                    if let Some(app) = parse_package_json_file(&sub, bin_dir, source_kind) {
                        out.push(app);
                    }
                }
            }
        } else if let Some(app) = parse_package_json_file(&entry, bin_dir, source_kind) {
            out.push(app);
        }
    }
    out
}

/// 给定全局自定义目录（`node_modules` 本身或其父级）推导出对应的 `(node_modules_dir, bin_dir)`。
pub fn resolve_custom_node_root(dir: &Path) -> Option<NodeGlobalRoot> {
    if !dir.is_dir() {
        return None;
    }
    let kind = infer_pm_kind_from_path(dir);
    let is_nm = dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("node_modules"));
    if is_nm {
        let bin_dir = dir
            .parent()
            .map(|p| {
                let b = p.join("bin");
                if b.is_dir() {
                    b
                } else {
                    p.to_path_buf()
                }
            });
        return Some(NodeGlobalRoot {
            node_modules_dir: dir.to_path_buf(),
            bin_dir,
            source_kind: kind,
        });
    }
    let direct_nm = dir.join("node_modules");
    if direct_nm.is_dir() {
        let bin_dir = {
            let b = dir.join("bin");
            if b.is_dir() {
                Some(b)
            } else {
                Some(dir.to_path_buf())
            }
        };
        return Some(NodeGlobalRoot {
            node_modules_dir: direct_nm,
            bin_dir,
            source_kind: kind,
        });
    }
    None
}

fn push_root_if_dir(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    node_modules_dir: PathBuf,
    bin_dir: Option<PathBuf>,
    source_kind: SourceKind,
) {
    if !node_modules_dir.is_dir() {
        return;
    }
    let canonical = std::fs::canonicalize(&node_modules_dir).unwrap_or(node_modules_dir);
    let key = normalize_path(&canonical.to_string_lossy());
    if seen.insert(key) {
        out.push(NodeGlobalRoot {
            node_modules_dir: canonical,
            bin_dir,
            source_kind,
        });
    }
}

fn add_npm_prefix_candidates(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    prefix: &Path,
    kind: SourceKind,
) {
    // Windows / 扁平 prefix：<prefix>/node_modules，bin 在 <prefix>
    push_root_if_dir(
        out,
        seen,
        prefix.join("node_modules"),
        Some(prefix.to_path_buf()),
        kind,
    );
    // Unix / FHS prefix：<prefix>/lib/node_modules，bin 在 <prefix>/bin
    push_root_if_dir(
        out,
        seen,
        prefix.join("lib").join("node_modules"),
        Some(prefix.join("bin")),
        kind,
    );
}

fn add_pnpm_home_candidates(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    pnpm_home: &Path,
) {
    let global_dir = pnpm_home.join("global");
    if let Ok(entries) = std::fs::read_dir(&global_dir) {
        let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        versions.sort();
        for v in versions {
            if v.is_dir() {
                push_root_if_dir(
                    out,
                    seen,
                    v.join("node_modules"),
                    Some(pnpm_home.to_path_buf()),
                    SourceKind::Pnpm,
                );
            }
        }
    }
    push_root_if_dir(
        out,
        seen,
        pnpm_home.join("node_modules"),
        Some(pnpm_home.to_path_buf()),
        SourceKind::Pnpm,
    );
}

fn add_volta_candidates(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    volta_home: &Path,
) {
    let packages_dir = volta_home.join("tools").join("image").join("packages");
    let volta_bin = volta_home.join("bin");
    if let Ok(entries) = std::fs::read_dir(&packages_dir) {
        let mut pkgs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        pkgs.sort();
        for pkg in pkgs {
            if pkg.is_dir() {
                push_root_if_dir(
                    out,
                    seen,
                    pkg.join("node_modules"),
                    Some(volta_bin.clone()),
                    SourceKind::Npm,
                );
                push_root_if_dir(
                    out,
                    seen,
                    pkg.join("lib").join("node_modules"),
                    Some(volta_bin.clone()),
                    SourceKind::Npm,
                );
            }
        }
    }
    let node_dir = volta_home.join("tools").join("image").join("node");
    if let Ok(entries) = std::fs::read_dir(&node_dir) {
        let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        versions.sort();
        for v in versions {
            if v.is_dir() {
                add_npm_prefix_candidates(out, seen, &v, SourceKind::Npm);
            }
        }
    }
}

fn add_nvm_home_candidates(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    nvm_home: &Path,
) {
    if let Ok(entries) = std::fs::read_dir(nvm_home) {
        let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        versions.sort();
        for v in versions {
            if v.is_dir() {
                add_npm_prefix_candidates(out, seen, &v, SourceKind::Npm);
            }
        }
    }
}

fn looks_like_pm_bin_dir(dir: &Path) -> bool {
    const MARKERS: &[&str] = &[
        "npm", "npm.cmd", "node", "node.exe", "pnpm", "pnpm.cmd", "yarn", "yarn.cmd", "bun",
        "bun.exe",
    ];
    MARKERS.iter().any(|m| dir.join(m).is_file())
}

/// 纯函数式（可测）全局 `node_modules` 根目录发现逻辑。
pub(crate) fn discover_roots_from_inputs(
    get_env: impl Fn(&str) -> Option<String>,
    path_os: Option<&std::ffi::OsStr>,
    npmrc_files: &[PathBuf],
    pnpm_rc_files: &[PathBuf],
    os_default_roots: &[(PathBuf, Option<PathBuf>, SourceKind)],
    pnpm_default_homes: &[PathBuf],
) -> Vec<NodeGlobalRoot> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // 1. 环境变量：npm / nvm / fnm / volta / nodist / pnpm / yarn / bun
    for var in [
        "npm_config_prefix",
        "NPM_CONFIG_PREFIX",
        "NVM_SYMLINK",
        "FNM_MULTISHELL_PATH",
        "NODIST_PREFIX",
    ] {
        if let Some(val) = get_env(var).filter(|s| !s.trim().is_empty()) {
            add_npm_prefix_candidates(&mut out, &mut seen, Path::new(val.trim()), SourceKind::Npm);
        }
    }
    if let Some(nvm_home) = get_env("NVM_HOME").filter(|s| !s.trim().is_empty()) {
        add_nvm_home_candidates(&mut out, &mut seen, Path::new(nvm_home.trim()));
    }
    if let Some(volta) = get_env("VOLTA_HOME").filter(|s| !s.trim().is_empty()) {
        add_volta_candidates(&mut out, &mut seen, Path::new(volta.trim()));
    }
    if let Some(pnpm_home) = get_env("PNPM_HOME").filter(|s| !s.trim().is_empty()) {
        add_pnpm_home_candidates(&mut out, &mut seen, Path::new(pnpm_home.trim()));
    }
    if let Some(xdg_data) = get_env("XDG_DATA_HOME").filter(|s| !s.trim().is_empty()) {
        add_pnpm_home_candidates(&mut out, &mut seen, &PathBuf::from(xdg_data.trim()).join("pnpm"));
    }
    if let Some(yarn_global) = get_env("YARN_GLOBAL_FOLDER").filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(yarn_global.trim());
        push_root_if_dir(
            &mut out,
            &mut seen,
            p.join("node_modules"),
            Some(p.join("bin")),
            SourceKind::Yarn,
        );
    }
    if let Some(bun_install) = get_env("BUN_INSTALL").filter(|s| !s.trim().is_empty()) {
        let base = PathBuf::from(bun_install.trim());
        push_root_if_dir(
            &mut out,
            &mut seen,
            base.join("install").join("global").join("node_modules"),
            Some(base.join("bin")),
            SourceKind::Bun,
        );
    }

    // 2. 只读配置文件：.npmrc (仅 prefix=) 与 pnpm rc (仅 global-dir= / pnpm-home=)
    for npmrc in npmrc_files {
        if let Ok(content) = std::fs::read_to_string(npmrc) {
            if let Some(prefix) = parse_npmrc_prefix(&content) {
                add_npm_prefix_candidates(&mut out, &mut seen, Path::new(&prefix), SourceKind::Npm);
            }
        }
    }
    for rc in pnpm_rc_files {
        if let Ok(content) = std::fs::read_to_string(rc) {
            let (global_dir, pnpm_home) = parse_pnpm_rc(&content);
            if let Some(gd) = global_dir {
                let p = PathBuf::from(gd);
                add_pnpm_home_candidates(&mut out, &mut seen, &p);
                push_root_if_dir(
                    &mut out,
                    &mut seen,
                    p.join("node_modules"),
                    p.parent().map(Path::to_path_buf),
                    SourceKind::Pnpm,
                );
            }
            if let Some(ph) = pnpm_home {
                add_pnpm_home_candidates(&mut out, &mut seen, Path::new(&ph));
            }
        }
    }

    // 3. PATH 二进制目录及上级推导
    if let Some(paths) = path_os {
        for entry in std::env::split_paths(paths) {
            if !entry.is_dir() || !looks_like_pm_bin_dir(&entry) {
                continue;
            }
            let kind = infer_pm_kind_from_path(&entry);
            push_root_if_dir(
                &mut out,
                &mut seen,
                entry.join("node_modules"),
                Some(entry.clone()),
                kind,
            );
            if let Some(parent) = entry.parent() {
                push_root_if_dir(
                    &mut out,
                    &mut seen,
                    parent.join("lib").join("node_modules"),
                    Some(entry.clone()),
                    kind,
                );
            }
            add_pnpm_home_candidates(&mut out, &mut seen, &entry);
        }
    }

    // 4. OS 默认路径
    for (nm, bin, kind) in os_default_roots {
        push_root_if_dir(&mut out, &mut seen, nm.clone(), bin.clone(), *kind);
    }
    for ph in pnpm_default_homes {
        add_pnpm_home_candidates(&mut out, &mut seen, ph);
    }

    out
}

/// 零子进程发现宿主机全部 Node 全局包管理器根目录。
pub fn discover_global_node_roots() -> Vec<NodeGlobalRoot> {
    let home = crate::installer::paths::user_home_dir();
    let mut npmrc_files = Vec::new();
    let mut pnpm_rc_files = Vec::new();
    let mut os_defaults: Vec<(PathBuf, Option<PathBuf>, SourceKind)> = Vec::new();
    let mut pnpm_homes: Vec<PathBuf> = Vec::new();

    if let Some(ref h) = home {
        npmrc_files.push(h.join(".npmrc"));
        pnpm_rc_files.push(h.join(".config").join("pnpm").join("rc"));
        os_defaults.push((
            h.join(".bun").join("install").join("global").join("node_modules"),
            Some(h.join(".bun").join("bin")),
            SourceKind::Bun,
        ));
    }
    if let Ok(xdg_cfg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg_cfg.trim().is_empty() {
            pnpm_rc_files.push(PathBuf::from(xdg_cfg.trim()).join("pnpm").join("rc"));
        }
    }
    if let Ok(prefix) = std::env::var("PREFIX") {
        if !prefix.trim().is_empty() {
            npmrc_files.push(PathBuf::from(prefix.trim()).join("etc").join("npmrc"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let ap = PathBuf::from(appdata);
            npmrc_files.push(ap.join("npm").join("etc").join("npmrc"));
            os_defaults.push((
                ap.join("npm").join("node_modules"),
                Some(ap.join("npm")),
                SourceKind::Npm,
            ));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            let nodejs = PathBuf::from(pf).join("nodejs");
            os_defaults.push((nodejs.join("node_modules"), Some(nodejs), SourceKind::Npm));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let lp = PathBuf::from(local);
            pnpm_rc_files.push(lp.join("pnpm").join("config").join("rc"));
            pnpm_homes.push(lp.join("pnpm"));
            os_defaults.push((
                lp.join("Yarn").join("Data").join("global").join("node_modules"),
                Some(lp.join("Yarn").join("Data").join("global").join("node_modules").join(".bin")),
                SourceKind::Yarn,
            ));
        }
        if let Some(ref h) = home {
            let volta = h.join(".volta");
            if volta.is_dir() {
                // Volta 默认路径
                let pkgs = volta.join("tools").join("image").join("packages");
                if let Ok(entries) = std::fs::read_dir(pkgs) {
                    for e in entries.flatten() {
                        if e.path().is_dir() {
                            os_defaults.push((
                                e.path().join("node_modules"),
                                Some(volta.join("bin")),
                                SourceKind::Npm,
                            ));
                        }
                    }
                }
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        for base in ["/usr/local", "/opt/homebrew"] {
            let b = PathBuf::from(base);
            os_defaults.push((
                b.join("lib").join("node_modules"),
                Some(b.join("bin")),
                SourceKind::Npm,
            ));
        }
        if let Some(ref h) = home {
            os_defaults.push((
                h.join(".npm-global").join("lib").join("node_modules"),
                Some(h.join(".npm-global").join("bin")),
                SourceKind::Npm,
            ));
            pnpm_homes.push(h.join(".local").join("share").join("pnpm"));
            #[cfg(target_os = "macos")]
            {
                pnpm_rc_files.push(h.join("Library").join("Preferences").join("pnpm").join("rc"));
                pnpm_homes.push(h.join("Library").join("pnpm"));
            }
            os_defaults.push((
                h.join(".config").join("yarn").join("global").join("node_modules"),
                Some(h.join(".yarn").join("bin")),
                SourceKind::Yarn,
            ));
            os_defaults.push((
                h.join(".yarn").join("global").join("node_modules"),
                Some(h.join(".yarn").join("bin")),
                SourceKind::Yarn,
            ));
        }
    }

    let path_os = std::env::var_os("PATH");
    discover_roots_from_inputs(
        |k| std::env::var(k).ok(),
        path_os.as_deref(),
        &npmrc_files,
        &pnpm_rc_files,
        &os_defaults,
        &pnpm_homes,
    )
}

/// 扫描全部自动发现的全局 Node 包管理器目录并去重同路径包。
pub fn scan_global_node_packages() -> Vec<ScannedRawApp> {
    let mut out = Vec::new();
    let mut seen_pkg_dirs: HashSet<String> = HashSet::new();

    for root in discover_global_node_roots() {
        for app in scan_node_modules_dir(
            &root.node_modules_dir,
            root.bin_dir.as_deref(),
            root.source_kind,
        ) {
            let key = app
                .install_location
                .as_deref()
                .map(normalize_path)
                .unwrap_or_default();
            if !key.is_empty() && seen_pkg_dirs.insert(key) {
                out.push(app);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;

    #[test]
    fn normalize_repo_coord_handles_all_package_json_formats() {
        assert_eq!(
            normalize_repo_coord("owner/repo").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(
            normalize_repo_coord("github:anomalyco/opencode").as_deref(),
            Some("anomalyco/opencode")
        );
        assert_eq!(
            normalize_repo_coord("https://github.com/openai/codex.git").as_deref(),
            Some("openai/codex")
        );
        assert_eq!(
            normalize_repo_coord("git+https://github.com/anomalyco/opencode.git").as_deref(),
            Some("anomalyco/opencode")
        );
        assert_eq!(
            normalize_repo_coord("git@github.com:openai/codex.git").as_deref(),
            Some("openai/codex")
        );
        assert_eq!(
            normalize_repo_coord("ssh://git@github.com/openai/codex.git").as_deref(),
            Some("openai/codex")
        );
        assert_eq!(
            normalize_repo_coord("git://github.com/anomalyco/opencode.git").as_deref(),
            Some("anomalyco/opencode")
        );
        assert!(normalize_repo_coord("not a url").is_none());
        assert!(normalize_repo_coord("").is_none());
        assert!(normalize_homepage_repo_coord("https://opencode.ai/docs/en").is_none());
    }

    #[test]
    fn parse_npmrc_reads_prefix_and_ignores_auth_tokens() {
        let npmrc = r#"
; user auth must never be parsed
//registry.npmjs.org/:_authToken=npm_secret_12345
_authToken="secret"
# custom prefix
prefix = "D:\nodejs\node_global" # trailing comment
"#;
        assert_eq!(
            parse_npmrc_prefix(npmrc).as_deref(),
            Some(r"D:\nodejs\node_global")
        );

        let token_only = "//registry.npmjs.org/:_authToken=npm_secret_12345\n";
        assert!(parse_npmrc_prefix(token_only).is_none());
    }

    #[test]
    fn scans_opencode_and_codex_across_npm_pnpm_yarn_bun_without_nested_recursion() {
        let tmp = tempfile::Builder::new()
            .prefix(".test_node_pm_")
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap();

        // npm tree with opencode-ai and nested node_modules inside it
        let npm_prefix = tmp.path().join("npm");
        let opencode_dir = npm_prefix.join("node_modules").join("opencode-ai");
        let nested_dep = opencode_dir.join("node_modules").join("nested-cli");
        fs::create_dir_all(&nested_dep).unwrap();
        fs::write(npm_prefix.join("opencode.cmd"), b"@echo off").unwrap();
        fs::write(
            opencode_dir.join("package.json"),
            r#"{
                "name": "opencode-ai",
                "version": "1.2.3",
                "author": "Anomaly",
                "repository": "git+https://github.com/anomalyco/opencode.git",
                "bin": { "opencode": "./bin/opencode.js" }
            }"#,
        )
        .unwrap();
        fs::write(
            nested_dep.join("package.json"),
            r#"{"name":"nested-cli","version":"0.0.1","bin":{"nested":"./n.js"}}"#,
        )
        .unwrap();

        let npm_apps = scan_node_modules_dir(
            &npm_prefix.join("node_modules"),
            Some(&npm_prefix),
            SourceKind::Npm,
        );
        assert_eq!(npm_apps.len(), 1, "nested node_modules must be ignored");
        assert_eq!(npm_apps[0].package_name.as_deref(), Some("opencode-ai"));
        assert_eq!(npm_apps[0].cli_command.as_deref(), Some("opencode"));
        assert_eq!(
            npm_apps[0].repository_url.as_deref(),
            Some("anomalyco/opencode")
        );
        assert_eq!(npm_apps[0].source_kind, Some(SourceKind::Npm));

        // pnpm, yarn, bun trees with @openai/codex
        let pnpm_home = tmp.path().join("pnpm");
        let pnpm_nm = pnpm_home.join("global").join("5").join("node_modules");
        let yarn_nm = tmp.path().join("yarn").join("node_modules");
        let bun_base = tmp.path().join("bun");
        let bun_nm = bun_base.join("install").join("global").join("node_modules");

        for (nm, kind) in [
            (&pnpm_nm, SourceKind::Pnpm),
            (&yarn_nm, SourceKind::Yarn),
            (&bun_nm, SourceKind::Bun),
        ] {
            let codex_dir = nm.join("@openai").join("codex");
            fs::create_dir_all(&codex_dir).unwrap();
            fs::write(
                codex_dir.join("package.json"),
                r#"{
                    "name": "@openai/codex",
                    "version": "0.9.0",
                    "repository": { "type": "git", "url": "https://github.com/openai/codex.git" },
                    "bin": { "codex": "bin/codex.js" }
                }"#,
            )
            .unwrap();
            let found = scan_node_modules_dir(nm, None, kind);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].package_name.as_deref(), Some("@openai/codex"));
            assert_eq!(found[0].repository_url.as_deref(), Some("openai/codex"));
            assert_eq!(found[0].source_kind, Some(kind));
        }

        // env + PATH + npmrc discovery
        let nvm_dir = tmp.path().join("nvm_current");
        fs::create_dir_all(nvm_dir.join("node_modules")).unwrap();
        let path_bin = tmp.path().join("path_node");
        fs::create_dir_all(path_bin.join("node_modules")).unwrap();
        fs::write(path_bin.join("npm"), b"").unwrap();
        let npmrc_file = tmp.path().join(".npmrc");
        fs::write(
            &npmrc_file,
            format!("prefix=\"{}\"\n", npm_prefix.to_string_lossy()),
        )
        .unwrap();

        let mut env_map = HashMap::new();
        env_map.insert("PNPM_HOME", pnpm_home.to_string_lossy().to_string());
        env_map.insert("BUN_INSTALL", bun_base.to_string_lossy().to_string());
        env_map.insert("NVM_SYMLINK", nvm_dir.to_string_lossy().to_string());
        let path_os = std::env::join_paths([&path_bin]).unwrap();

        let roots = discover_roots_from_inputs(
            |k| env_map.get(k).cloned(),
            Some(path_os.as_os_str()),
            &[npmrc_file],
            &[],
            &[],
            &[],
        );
        assert!(roots.iter().any(|r| r.source_kind == SourceKind::Pnpm));
        assert!(roots.iter().any(|r| r.source_kind == SourceKind::Bun));
        assert!(roots.iter().filter(|r| r.source_kind == SourceKind::Npm).count() >= 3);

        // Layout 4 via scan_custom_dir
        let layout4 = crate::scanner::custom_paths::scan_custom_dir(&npm_prefix);
        assert_eq!(layout4.len(), 1);
        assert_eq!(layout4[0].package_name.as_deref(), Some("opencode-ai"));
        let layout4_direct =
            crate::scanner::custom_paths::scan_custom_dir(&npm_prefix.join("node_modules"));
        assert_eq!(layout4_direct.len(), 1);
    }
}

