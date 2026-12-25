//! 零子进程 Node 全局包管理器发现器（npm / pnpm / yarn / bun）与 `package.json` 解析器。
//! 全程仅通过环境变量、只读配置文件、PATH 前缀推导与文件系统枚举发现全局工具，
//! 绝不调用 `npm root -g` 等外部子进程，且绝不读取 `.npmrc` 中的 `_authToken` 等凭据。

use super::types::{NodePm, SourceKind};
use super::version::normalize_path;
use super::{AppScanner, ScannedRawApp};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 严格校验 npm 包名（支持 `@scope/name` 与 `name`，拒绝空白、控制字符、shell 元字符与 URL/路径穿越）。
pub fn validate_npm_package_name(pkg: &str) -> Result<&str, String> {
    if pkg != pkg.trim() || pkg.is_empty() || pkg.len() > 214 {
        return Err("npm 包名不能为空且长度不得超过 214 个字符".to_string());
    }
    if pkg.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(
                c,
                '&' | '|' | ';' | '<' | '>' | '^' | '$' | '(' | ')' | '`' | '\\' | '"' | '\''
            )
    }) {
        return Err(format!("npm 包名包含非法字符: {}", pkg));
    }
    if pkg.contains("..") || pkg.contains("://") || pkg.starts_with("git+") {
        return Err(format!("npm 包名格式非法: {}", pkg));
    }

    let valid_part = |s: &str| -> bool {
        !s.is_empty()
            && !s.starts_with('.')
            && !s.starts_with('_')
            && s.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'.' | b'_' | b'-' | b'~')
            })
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

/// 校验 CLI 命令名：仅允许安全的命令文件名（字母数字与 `-` `_` `.`，不以 `.` 开头），
/// 可直接作为终端命令词使用而不经任何 shell 引用。
pub fn is_safe_bin_name(cmd: &str) -> bool {
    let t = cmd.trim();
    !t.is_empty()
        && !t.starts_with('.')
        && t.len() <= 128
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeGlobalRoot {
    pub node_modules_dir: PathBuf,
    pub bin_dir: Option<PathBuf>,
    pub source_kind: SourceKind,
}

impl NodeGlobalRoot {
    pub fn new(
        node_modules_dir: PathBuf,
        bin_dir: Option<PathBuf>,
        source_kind: SourceKind,
    ) -> Self {
        Self {
            node_modules_dir,
            bin_dir,
            source_kind,
        }
    }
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
                return yezi_model::canonical_app_id(&url);
            }
        }
    }

    // ssh://git@host[:port]/owner/repo.git 或 git://host/owner/repo.git
    for scheme in ["ssh://", "git://"] {
        if let Some(rest) = s.strip_prefix(scheme) {
            let without_user = rest.split_once('@').map(|(_, after)| after).unwrap_or(rest);
            let url = format!("https://{without_user}");
            return yezi_model::canonical_app_id(&url);
        }
    }

    yezi_model::canonical_app_id(s)
}

/// `homepage` 仅在明确指向已知托管平台（GitHub / GitLab / Codeberg）时归一化为仓库坐标，
/// 防止普通官网链接（如 `https://opencode.ai/docs/en`）被误判为自建 Gitea 仓库。
pub fn normalize_homepage_repo_coord(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let coord = yezi_model::RepositoryUrlParser::parse(trimmed)?;
    if matches!(
        coord.forge,
        yezi_model::ForgeType::GitHub
            | yezi_model::ForgeType::GitLab
            | yezi_model::ForgeType::Codeberg
    ) && coord.forge.matches_host(&coord.host)
    {
        Some(coord.to_app_id().to_lowercase())
    } else {
        None
    }
}

/// 逐行读取 npm / pnpm 的 ini 风格 rc 内容，产出 `(键, 去引号与行尾注释后的值)`；
/// 跳过注释行、空值与含控制字符的值。调用方只按需挑选键，凭据键从不被读取。
pub fn rc_entries(content: &str) -> impl Iterator<Item = (&str, String)> {
    content.lines().filter_map(|raw_line| {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            return None;
        }
        let (key, raw_val) = trimmed.split_once('=')?;
        let val = strip_inline_comment_and_quotes(raw_val);
        (!val.is_empty() && !val.chars().any(char::is_control)).then(|| (key.trim(), val))
    })
}

fn strip_inline_comment_and_quotes(raw: &str) -> String {
    let t = raw.trim();
    if let Some(quoted) = t
        .strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .or_else(|| {
            t.strip_prefix('\'')
                .and_then(|rest| rest.split('\'').next())
        })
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

/// 只读解析 `.npmrc` 中的 `prefix=`。
pub fn parse_npmrc_prefix(content: &str) -> Option<String> {
    rc_entries(content)
        .find(|(k, _)| k.eq_ignore_ascii_case("prefix"))
        .map(|(_, v)| v)
}

/// 只读解析 pnpm rc（`global-dir=` / `pnpm-home=`）。
pub fn parse_pnpm_rc(content: &str) -> (Option<String>, Option<String>) {
    let mut global_dir = None;
    let mut pnpm_home = None;
    for (key, val) in rc_entries(content) {
        if key.eq_ignore_ascii_case("global-dir") && global_dir.is_none() {
            global_dir = Some(val);
        } else if key.eq_ignore_ascii_case("pnpm-home") && pnpm_home.is_none() {
            pnpm_home = Some(val);
        }
    }
    (global_dir, pnpm_home)
}

/// 用户与系统级 npmrc 的候选路径（用户 `~/.npmrc` 优先）。
pub fn npmrc_candidate_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Some(home) = crate::paths::user_home_dir() {
        files.push(home.join(".npmrc"));
    }
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        files.push(PathBuf::from(appdata).join("npm").join("etc").join("npmrc"));
    }
    if let Ok(prefix) = std::env::var("PREFIX") {
        if !prefix.trim().is_empty() {
            files.push(PathBuf::from(prefix.trim()).join("etc").join("npmrc"));
        }
    }
    files
}

/// 推断包含 `node_modules/` 的全局目录所属包管理器：
/// 先看各包管理器在该目录留下的布局标记（pnpm 的 `.pnpm` 虚拟仓库与锁文件、yarn / bun 的锁文件），
/// 再看路径特征，最后看 bin 目录里只出现某一种包管理器自身的 shim；均不命中时归为 npm。
pub fn infer_pm_kind(root: &Path, bin_dir: Option<&Path>) -> SourceKind {
    let nm = root.join("node_modules");
    if nm.join(".pnpm").is_dir() || root.join("pnpm-lock.yaml").is_file() {
        return SourceKind::Pnpm;
    }
    if root.join("yarn.lock").is_file() {
        return SourceKind::Yarn;
    }
    if root.join("bun.lockb").is_file() || root.join("bun.lock").is_file() {
        return SourceKind::Bun;
    }

    let lower = root
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    if lower.contains("pnpm") {
        return SourceKind::Pnpm;
    }
    if lower.contains("yarn") {
        return SourceKind::Yarn;
    }
    if lower.contains("/.bun/") || lower.contains("/bun/") || lower.ends_with("/bun") {
        return SourceKind::Bun;
    }

    if let Some(bin) = bin_dir {
        let has_shim = |pm: NodePm| resolve_shim_in_bin_dir(bin, pm.as_method()).is_some();
        if !has_shim(NodePm::Npm) {
            let owners: Vec<NodePm> = [NodePm::Pnpm, NodePm::Yarn, NodePm::Bun]
                .into_iter()
                .filter(|pm| has_shim(*pm))
                .collect();
            if let [only] = owners.as_slice() {
                return only.source_kind();
            }
        }
    }
    SourceKind::Npm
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

/// `package.json` 的首选 `bin` 命令名：字符串形态取去 scope 的包名；映射形态优先取与包名同名的键。
pub fn extract_cli_command(val: &serde_json::Value, unscoped_name: &str) -> Option<String> {
    match val.get("bin") {
        Some(serde_json::Value::String(s)) => (!s.trim().is_empty()
            && is_safe_bin_name(unscoped_name))
        .then(|| unscoped_name.to_string()),
        Some(serde_json::Value::Object(map)) => map
            .keys()
            .find(|k| k.eq_ignore_ascii_case(unscoped_name) && is_safe_bin_name(k))
            .or_else(|| map.keys().find(|k| is_safe_bin_name(k)))
            .cloned(),
        _ => None,
    }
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

/// 在 bin 目录中定位命令的 shim（Windows 依次 `.cmd` / `.ps1` / `.exe` / 无扩展名）。
pub fn resolve_shim_in_bin_dir(bin_dir: &Path, cli_cmd: &str) -> Option<PathBuf> {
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

    candidates
        .into_iter()
        .map(|name| bin_dir.join(name))
        .find(|p| p.is_file())
}

/// 只读加载 `<dir>/package.json`。
pub fn read_package_json(dir: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// `package.json` 的完整包名与去 scope 包名。
pub fn package_names(val: &serde_json::Value) -> Option<(String, String)> {
    let full = val.get("name").and_then(|v| v.as_str())?.trim().to_string();
    let unscoped = full.rsplit('/').next().unwrap_or(&full).trim().to_string();
    (!full.is_empty() && !unscoped.is_empty()).then_some((full, unscoped))
}

pub fn package_version(val: &serde_json::Value) -> String {
    val.get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// 解析单个已解包 Node 包的 `package.json`（只取 CLI 工具或带仓库坐标的包，过滤纯内部库）。
pub fn parse_package_json_value(
    val: &serde_json::Value,
    pkg_dir: &Path,
    bin_dir: Option<&Path>,
    source_kind: SourceKind,
) -> Option<ScannedRawApp> {
    let (full_name, unscoped) = package_names(val)?;
    let cli_command = extract_cli_command(val, &unscoped);
    let repository_url = extract_repo_coord(val);
    if cli_command.is_none() && repository_url.is_none() {
        return None;
    }

    let pkg_dir_str = pkg_dir.to_string_lossy().to_string();
    let shim_path = cli_command.as_deref().and_then(|cmd| {
        bin_dir
            .and_then(|b| resolve_shim_in_bin_dir(b, cmd))
            .or_else(|| {
                // 某些版本管理器将 shim 直接放在 `node_modules/.bin`
                pkg_dir
                    .ancestors()
                    .find(|a| {
                        a.file_name()
                            .is_some_and(|n| n.eq_ignore_ascii_case("node_modules"))
                    })
                    .and_then(|nm| resolve_shim_in_bin_dir(&nm.join(".bin"), cmd))
            })
            .map(|p| p.to_string_lossy().to_string())
    });

    Some(ScannedRawApp {
        display_name: unscoped,
        display_version: package_version(val),
        publisher: extract_author(val),
        install_location: Some(pkg_dir_str.clone()),
        display_icon: shim_path,
        uninstall_string: None,
        installed_at: AppScanner::detect_path_installed_at(&pkg_dir_str),
        registry_key: Some(full_name.clone()),
        source_kind: Some(source_kind),
        repository_url,
        package_name: Some(full_name),
        cli_command,
        link_target: None,
        portable_owner: None,
    })
}

pub fn parse_package_json_file(
    pkg_dir: &Path,
    bin_dir: Option<&Path>,
    source_kind: SourceKind,
) -> Option<ScannedRawApp> {
    let val = read_package_json(pkg_dir)?;
    parse_package_json_value(&val, pkg_dir, bin_dir, source_kind)
}

/// 全局 `node_modules` 中不作为候选的条目：隐藏目录与包管理器自身。
fn is_ignored_node_pkg_entry(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with('.')
        || lower == "node_modules"
        || lower == "corepack"
        || NodePm::from_method(&lower).is_some()
}

fn sorted_subdirs(dir: &Path) -> Vec<PathBuf> {
    sorted_subdirs_with(dir, false)
}

fn sorted_subdirs_with(dir: &Path, strict: bool) -> Vec<PathBuf> {
    let Ok(entries) = crate::scan_io::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            if strict {
                crate::scan_io::plain_dir(p)
            } else {
                p.is_dir()
            }
        })
        .collect();
    dirs.sort();
    dirs
}

/// 扫描单个全局 `node_modules` 目录（仅顶层 `<pkg>` 与 `@scope/<pkg>`，绝不递归包内部 `node_modules`）。
pub fn scan_node_modules_dir(root: &NodeGlobalRoot) -> Vec<ScannedRawApp> {
    scan_node_dir(root, false)
}

pub(super) fn scan_node_dir(root: &NodeGlobalRoot, strict: bool) -> Vec<ScannedRawApp> {
    if strict && !crate::scan_io::plain_dir(&root.node_modules_dir) {
        return Vec::new();
    }
    let bin_dir = root.bin_dir.as_deref();
    let mut out = Vec::new();
    let mut push = |dir: &Path| {
        let ignored = dir
            .file_name()
            .and_then(|s| s.to_str())
            .is_none_or(is_ignored_node_pkg_entry);
        if !ignored && (!strict || crate::scan_io::plain_file(&dir.join("package.json"))) {
            if let Some(app) = parse_package_json_file(dir, bin_dir, root.source_kind) {
                out.push(app);
            }
        }
    };
    for entry in sorted_subdirs_with(&root.node_modules_dir, strict) {
        let is_scope = entry
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.starts_with('@'));
        if is_scope {
            for sub in sorted_subdirs_with(&entry, strict) {
                push(&sub);
            }
        } else {
            push(&entry);
        }
    }
    out
}

/// 给定全局自定义目录（`node_modules` 本身或其父级）推导出对应的全局根。
pub fn resolve_custom_node_root(dir: &Path) -> Option<NodeGlobalRoot> {
    if !dir.is_dir() {
        return None;
    }
    let is_nm = dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("node_modules"));
    let (node_modules_dir, root) = if is_nm {
        (dir.to_path_buf(), dir.parent()?.to_path_buf())
    } else if dir.join("node_modules").is_dir() {
        (dir.join("node_modules"), dir.to_path_buf())
    } else {
        return None;
    };
    let bin = root.join("bin");
    let bin_dir = if bin.is_dir() { bin } else { root.clone() };
    let kind = infer_pm_kind(&root, Some(&bin_dir));
    Some(NodeGlobalRoot::new(node_modules_dir, Some(bin_dir), kind))
}

/// Windows 上 `canonicalize` 返回 `\\?\C:\...` 形态，去掉本地盘符路径的扩展前缀以便展示与传给包管理器。
fn strip_verbatim_prefix(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p,
    }
}

fn push_root_if_dir(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    root: NodeGlobalRoot,
) {
    if !root.node_modules_dir.is_dir() {
        return;
    }
    let canonical = std::fs::canonicalize(&root.node_modules_dir)
        .map(strip_verbatim_prefix)
        .unwrap_or(root.node_modules_dir);
    let key = normalize_path(&canonical.to_string_lossy());
    if seen.insert(key) {
        out.push(NodeGlobalRoot {
            node_modules_dir: canonical,
            ..root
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
        NodeGlobalRoot::new(
            prefix.join("node_modules"),
            Some(prefix.to_path_buf()),
            kind,
        ),
    );
    // Unix / FHS prefix：<prefix>/lib/node_modules，bin 在 <prefix>/bin
    push_root_if_dir(
        out,
        seen,
        NodeGlobalRoot::new(
            prefix.join("lib").join("node_modules"),
            Some(prefix.join("bin")),
            kind,
        ),
    );
}

fn add_pnpm_home_candidates(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    pnpm_home: &Path,
) {
    for v in sorted_subdirs(&pnpm_home.join("global")) {
        push_root_if_dir(
            out,
            seen,
            NodeGlobalRoot::new(
                v.join("node_modules"),
                Some(pnpm_home.to_path_buf()),
                SourceKind::Pnpm,
            ),
        );
    }
    push_root_if_dir(
        out,
        seen,
        NodeGlobalRoot::new(
            pnpm_home.join("node_modules"),
            Some(pnpm_home.to_path_buf()),
            SourceKind::Pnpm,
        ),
    );
}

fn add_volta_candidates(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    volta_home: &Path,
) {
    let volta_bin = volta_home.join("bin");
    for pkg in sorted_subdirs(&volta_home.join("tools").join("image").join("packages")) {
        for nm in [
            pkg.join("node_modules"),
            pkg.join("lib").join("node_modules"),
        ] {
            push_root_if_dir(
                out,
                seen,
                NodeGlobalRoot::new(nm, Some(volta_bin.clone()), SourceKind::Npm),
            );
        }
    }
    for v in sorted_subdirs(&volta_home.join("tools").join("image").join("node")) {
        add_npm_prefix_candidates(out, seen, &v, SourceKind::Npm);
    }
}

fn add_nvm_home_candidates(
    out: &mut Vec<NodeGlobalRoot>,
    seen: &mut HashSet<String>,
    nvm_home: &Path,
) {
    for v in sorted_subdirs(nvm_home) {
        add_npm_prefix_candidates(out, seen, &v, SourceKind::Npm);
    }
}

fn looks_like_pm_bin_dir(dir: &Path) -> bool {
    const MARKERS: &[&str] = &[
        "npm", "npm.cmd", "node", "node.exe", "pnpm", "pnpm.cmd", "pnpm.exe", "yarn", "yarn.cmd",
        "bun", "bun.exe",
    ];
    MARKERS.iter().any(|m| dir.join(m).is_file())
}

/// 根目录发现的全部非环境变量输入（便于测试注入）。
#[derive(Debug, Default)]
pub(crate) struct DiscoveryInputs {
    pub npmrc_files: Vec<PathBuf>,
    pub pnpm_rc_files: Vec<PathBuf>,
    pub os_default_roots: Vec<NodeGlobalRoot>,
    pub pnpm_default_homes: Vec<PathBuf>,
    pub volta_default_homes: Vec<PathBuf>,
}

/// 纯函数式（可测）全局 `node_modules` 根目录发现逻辑。
pub(crate) fn discover_roots_from_inputs(
    get_env: impl Fn(&str) -> Option<String>,
    path_os: Option<&std::ffi::OsStr>,
    inputs: &DiscoveryInputs,
) -> Vec<NodeGlobalRoot> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let env_path = |var: &str| {
        get_env(var)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };

    // 1. 环境变量：npm / nvm / fnm / volta / nodist / pnpm / yarn / bun
    for var in [
        "npm_config_prefix",
        "NPM_CONFIG_PREFIX",
        "NVM_SYMLINK",
        "FNM_MULTISHELL_PATH",
        "NODIST_PREFIX",
    ] {
        if let Some(p) = env_path(var) {
            add_npm_prefix_candidates(&mut out, &mut seen, &p, SourceKind::Npm);
        }
    }
    if let Some(p) = env_path("NVM_HOME") {
        add_nvm_home_candidates(&mut out, &mut seen, &p);
    }
    if let Some(p) = env_path("VOLTA_HOME") {
        add_volta_candidates(&mut out, &mut seen, &p);
    }
    if let Some(p) = env_path("PNPM_HOME") {
        add_pnpm_home_candidates(&mut out, &mut seen, &p);
    }
    if let Some(p) = env_path("XDG_DATA_HOME") {
        add_pnpm_home_candidates(&mut out, &mut seen, &p.join("pnpm"));
    }
    if let Some(p) = env_path("YARN_GLOBAL_FOLDER") {
        push_root_if_dir(
            &mut out,
            &mut seen,
            NodeGlobalRoot::new(
                p.join("node_modules"),
                Some(p.join("bin")),
                SourceKind::Yarn,
            ),
        );
    }
    if let Some(base) = env_path("BUN_INSTALL") {
        push_root_if_dir(
            &mut out,
            &mut seen,
            NodeGlobalRoot::new(
                base.join("install").join("global").join("node_modules"),
                Some(base.join("bin")),
                SourceKind::Bun,
            ),
        );
    }

    // 2. 只读配置文件：.npmrc (仅 prefix=) 与 pnpm rc (仅 global-dir= / pnpm-home=)
    for npmrc in &inputs.npmrc_files {
        if let Ok(content) = std::fs::read_to_string(npmrc) {
            if let Some(prefix) = parse_npmrc_prefix(&content) {
                add_npm_prefix_candidates(&mut out, &mut seen, Path::new(&prefix), SourceKind::Npm);
            }
        }
    }
    for rc in &inputs.pnpm_rc_files {
        if let Ok(content) = std::fs::read_to_string(rc) {
            let (global_dir, pnpm_home) = parse_pnpm_rc(&content);
            if let Some(gd) = global_dir {
                let p = PathBuf::from(gd);
                for v in sorted_subdirs(&p) {
                    push_root_if_dir(
                        &mut out,
                        &mut seen,
                        NodeGlobalRoot::new(
                            v.join("node_modules"),
                            p.parent().map(Path::to_path_buf),
                            SourceKind::Pnpm,
                        ),
                    );
                }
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
            let kind = infer_pm_kind(&entry, Some(&entry));
            push_root_if_dir(
                &mut out,
                &mut seen,
                NodeGlobalRoot::new(entry.join("node_modules"), Some(entry.clone()), kind),
            );
            if let Some(parent) = entry.parent() {
                push_root_if_dir(
                    &mut out,
                    &mut seen,
                    NodeGlobalRoot::new(
                        parent.join("lib").join("node_modules"),
                        Some(entry.clone()),
                        kind,
                    ),
                );
            }
            add_pnpm_home_candidates(&mut out, &mut seen, &entry);
        }
    }

    // 4. OS 默认路径
    for root in &inputs.os_default_roots {
        push_root_if_dir(&mut out, &mut seen, root.clone());
    }
    for ph in &inputs.pnpm_default_homes {
        add_pnpm_home_candidates(&mut out, &mut seen, ph);
    }
    for vh in &inputs.volta_default_homes {
        add_volta_candidates(&mut out, &mut seen, vh);
    }

    out
}

/// 宿主机各平台的默认发现输入。
fn host_discovery_inputs() -> DiscoveryInputs {
    let home = crate::paths::user_home_dir();
    let mut inputs = DiscoveryInputs {
        npmrc_files: npmrc_candidate_files(),
        ..Default::default()
    };

    if let Some(ref h) = home {
        inputs
            .pnpm_rc_files
            .push(h.join(".config").join("pnpm").join("rc"));
        inputs.os_default_roots.push(NodeGlobalRoot::new(
            h.join(".bun")
                .join("install")
                .join("global")
                .join("node_modules"),
            Some(h.join(".bun").join("bin")),
            SourceKind::Bun,
        ));
        inputs.volta_default_homes.push(h.join(".volta"));
    }
    if let Ok(xdg_cfg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg_cfg.trim().is_empty() {
            inputs
                .pnpm_rc_files
                .push(PathBuf::from(xdg_cfg.trim()).join("pnpm").join("rc"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let ap = PathBuf::from(appdata).join("npm");
            inputs.os_default_roots.push(NodeGlobalRoot::new(
                ap.join("node_modules"),
                Some(ap),
                SourceKind::Npm,
            ));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            let nodejs = PathBuf::from(pf).join("nodejs");
            inputs.os_default_roots.push(NodeGlobalRoot::new(
                nodejs.join("node_modules"),
                Some(nodejs),
                SourceKind::Npm,
            ));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let lp = PathBuf::from(local);
            inputs
                .pnpm_rc_files
                .push(lp.join("pnpm").join("config").join("rc"));
            inputs.pnpm_default_homes.push(lp.join("pnpm"));
            inputs.os_default_roots.push(NodeGlobalRoot::new(
                lp.join("Yarn")
                    .join("Data")
                    .join("global")
                    .join("node_modules"),
                Some(lp.join("Yarn").join("bin")),
                SourceKind::Yarn,
            ));
            inputs.volta_default_homes.push(lp.join("Volta"));
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        for base in ["/usr/local", "/opt/homebrew"] {
            let b = PathBuf::from(base);
            inputs.os_default_roots.push(NodeGlobalRoot::new(
                b.join("lib").join("node_modules"),
                Some(b.join("bin")),
                SourceKind::Npm,
            ));
        }
        if let Some(ref h) = home {
            inputs.os_default_roots.push(NodeGlobalRoot::new(
                h.join(".npm-global").join("lib").join("node_modules"),
                Some(h.join(".npm-global").join("bin")),
                SourceKind::Npm,
            ));
            inputs
                .pnpm_default_homes
                .push(h.join(".local").join("share").join("pnpm"));
            #[cfg(target_os = "macos")]
            {
                inputs.pnpm_rc_files.push(
                    h.join("Library")
                        .join("Preferences")
                        .join("pnpm")
                        .join("rc"),
                );
                inputs
                    .pnpm_default_homes
                    .push(h.join("Library").join("pnpm"));
            }
            for global in [
                h.join(".config").join("yarn").join("global"),
                h.join(".yarn").join("global"),
            ] {
                inputs.os_default_roots.push(NodeGlobalRoot::new(
                    global.join("node_modules"),
                    Some(h.join(".yarn").join("bin")),
                    SourceKind::Yarn,
                ));
            }
        }
    }

    inputs
}

/// 零子进程发现宿主机全部 Node 全局包管理器根目录。
pub fn discover_global_node_roots() -> Vec<NodeGlobalRoot> {
    let path_os = std::env::var_os("PATH");
    discover_roots_from_inputs(
        |k| std::env::var(k).ok(),
        path_os.as_deref(),
        &host_discovery_inputs(),
    )
}

/// 扫描全部自动发现的全局 Node 包管理器目录（同一包目录的去重由调用方统一处理）。
pub fn scan_global_node_packages() -> Vec<ScannedRawApp> {
    discover_global_node_roots()
        .iter()
        .flat_map(scan_node_modules_dir)
        .collect()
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
    fn package_manager_self_packages_are_not_candidates() {
        for name in ["npm", "pnpm", "yarn", "bun", "corepack", ".bin"] {
            assert!(is_ignored_node_pkg_entry(name), "{name} must be ignored");
        }
        assert!(!is_ignored_node_pkg_entry("opencode-ai"));
    }

    #[test]
    fn infer_pm_kind_prefers_layout_markers_then_path_then_sibling_shims() {
        let tmp = tempfile::tempdir().unwrap();

        let pnpm_like = tmp.path().join("tools_a");
        fs::create_dir_all(pnpm_like.join("node_modules").join(".pnpm")).unwrap();
        assert_eq!(infer_pm_kind(&pnpm_like, None), SourceKind::Pnpm);

        let yarn_like = tmp.path().join("tools_b");
        fs::create_dir_all(yarn_like.join("node_modules")).unwrap();
        fs::write(yarn_like.join("yarn.lock"), b"").unwrap();
        assert_eq!(infer_pm_kind(&yarn_like, None), SourceKind::Yarn);

        let bun_path = tmp.path().join("bun").join("global");
        fs::create_dir_all(&bun_path).unwrap();
        assert_eq!(infer_pm_kind(&bun_path, None), SourceKind::Bun);

        // 只有 bun 自身的 shim、没有 npm shim 的 bin 目录
        let shim_only = tmp.path().join("tools_c");
        fs::create_dir_all(&shim_only).unwrap();
        let bun_shim = if cfg!(target_os = "windows") {
            "bun.exe"
        } else {
            "bun"
        };
        fs::write(shim_only.join(bun_shim), b"").unwrap();
        assert_eq!(infer_pm_kind(&shim_only, Some(&shim_only)), SourceKind::Bun);

        // npm prefix 里也装了全局 pnpm：仍归 npm
        let npm_prefix = tmp.path().join("tools_d");
        fs::create_dir_all(&npm_prefix).unwrap();
        for f in if cfg!(target_os = "windows") {
            ["npm.cmd", "pnpm.cmd"]
        } else {
            ["npm", "pnpm"]
        } {
            fs::write(npm_prefix.join(f), b"").unwrap();
        }
        assert_eq!(
            infer_pm_kind(&npm_prefix, Some(&npm_prefix)),
            SourceKind::Npm
        );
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

        let npm_apps = scan_node_modules_dir(&NodeGlobalRoot::new(
            npm_prefix.join("node_modules"),
            Some(npm_prefix.clone()),
            SourceKind::Npm,
        ));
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
            let found = scan_node_modules_dir(&NodeGlobalRoot::new(nm.clone(), None, kind));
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
            &DiscoveryInputs {
                npmrc_files: vec![npmrc_file],
                ..Default::default()
            },
        );
        assert!(roots.iter().any(|r| r.source_kind == SourceKind::Pnpm));
        assert!(roots.iter().any(|r| r.source_kind == SourceKind::Bun));
        assert!(
            roots
                .iter()
                .filter(|r| r.source_kind == SourceKind::Npm)
                .count()
                >= 3
        );
        assert!(
            roots
                .iter()
                .all(|r| !r.node_modules_dir.to_string_lossy().starts_with(r"\\?\")),
            "canonicalized roots must not keep the verbatim prefix"
        );

        // Layout 4 via scan_custom_dir
        let layout4 = crate::custom_paths::scan_custom_dir(&npm_prefix);
        assert_eq!(layout4.len(), 1);
        assert_eq!(layout4[0].package_name.as_deref(), Some("opencode-ai"));
        let layout4_direct = crate::custom_paths::scan_custom_dir(&npm_prefix.join("node_modules"));
        assert_eq!(layout4_direct.len(), 1);
    }
}
