//! Node 全局包管理器纳管生命周期：公开 npm registry 检查更新、绑定包自身全局目录的原地升级/卸载、
//! 本地 `package.json` 版本同步，以及用户主目录终端启动。
//! 严格安全护栏：绝不读取 `.npmrc` 凭据，绝不通过 shell 字符串拼接执行包管理器，绝不透传 GitHub Token。

use crate::models::InstalledApp;
use crate::scanner::node_pm as scan_pm;
pub use crate::scanner::node_pm::validate_npm_package_name;
use crate::scanner::NodePm;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

const DEFAULT_NPM_REGISTRY: &str = "https://registry.npmjs.org";
const NODE_PM_CMD_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_NPM_REGISTRY_BODY_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledNodePkgMeta {
    pub name: String,
    pub version: String,
    pub cli_command: Option<String>,
}

/// 只读读取 `<pkg_dir>/package.json` 的包名、版本与首选 `bin` 命令名。
pub fn read_package_meta(pkg_dir: &Path) -> Option<InstalledNodePkgMeta> {
    let val = scan_pm::read_package_json(pkg_dir)?;
    let (name, unscoped) = scan_pm::package_names(&val)?;
    Some(InstalledNodePkgMeta {
        version: scan_pm::package_version(&val),
        cli_command: scan_pm::extract_cli_command(&val, &unscoped),
        name,
    })
}

/// 包名去 scope 后的默认 CLI 命令名（`package.json` 缺失或未声明 `bin` 时的回退）。
pub fn default_cli_command_from_pkg_name(pkg: &str) -> Option<String> {
    let trimmed = pkg.trim();
    let base = trimmed.rsplit('/').next().unwrap_or(trimmed).trim();
    scan_pm::is_safe_bin_name(base).then(|| base.to_string())
}

/// 仅从 `.npmrc` 解析公开 `http(s)` `registry=`（忽略 `user:pass@` 与一切凭据字段）。
pub fn parse_public_npm_registry_from_npmrc(content: &str) -> Option<String> {
    scan_pm::rc_entries(content)
        .filter(|(k, _)| k.eq_ignore_ascii_case("registry"))
        .find_map(|(_, v)| validate_public_registry_url(&v))
}

fn validate_public_registry_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    parsed.host_str().filter(|h| !h.is_empty())?;
    Some(trimmed.trim_end_matches('/').to_string())
}

/// 解析公开 npm registry（用户 `~/.npmrc` 优先，其次系统 npmrc，默认 `https://registry.npmjs.org`）。
pub fn resolve_public_npm_registry() -> String {
    scan_pm::npmrc_candidate_files()
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .find_map(|content| parse_public_npm_registry_from_npmrc(&content))
        .unwrap_or_else(|| DEFAULT_NPM_REGISTRY.to_string())
}

/// 经无认证代理感知连接池查询公开 npm registry 最新版本号（绝不携带 GitHub Token 或 `.npmrc` 凭据）。
pub async fn fetch_latest_npm_version(pkg: &str) -> Result<String, String> {
    let registry = crate::installer::run_blocking(resolve_public_npm_registry)
        .await
        .map_err(|e| e.to_string())?;
    fetch_latest_npm_version_from_registry(&registry, pkg).await
}

/// GET 一个 registry JSON 文档：成功返回 `Ok(Ok(json))`，非 2xx 返回 `Ok(Err(status))`，传输/解析错误返回 `Err`。
async fn get_registry_json(
    url: &str,
    accept: &str,
) -> Result<Result<serde_json::Value, reqwest::StatusCode>, String> {
    let resp = crate::forge::http::manifest_client()
        .get(url)
        .header(reqwest::header::ACCEPT, accept)
        .send()
        .await
        .map_err(|e| {
            crate::proxy::note_transport_error(&e);
            format!("请求 npm registry 失败: {e}")
        })?;
    let status = resp.status();
    if !status.is_success() {
        return Ok(Err(status));
    }
    let bytes = crate::forge::http::read_body_capped(resp, MAX_NPM_REGISTRY_BODY_BYTES)
        .await
        .map_err(|e| format!("读取 npm registry 响应失败: {e}"))?;
    serde_json::from_slice(&bytes)
        .map(Ok)
        .map_err(|e| format!("解析 npm 元数据失败: {e}"))
}

fn json_version_at(val: &serde_json::Value, path: &[&str]) -> Option<String> {
    path.iter()
        .try_fold(val, |v, key| v.get(key))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

pub(crate) async fn fetch_latest_npm_version_from_registry(
    registry_base: &str,
    pkg: &str,
) -> Result<String, String> {
    let pkg = validate_npm_package_name(pkg)?;
    let base = registry_base.trim_end_matches('/');
    let encoded_pkg = if let Some((scope, name)) = pkg.split_once('/') {
        format!("{}%2F{}", scope, urlencoding::encode(name))
    } else {
        urlencoding::encode(pkg).into_owned()
    };

    let latest_url = format!("{base}/{encoded_pkg}/latest");
    match get_registry_json(&latest_url, crate::forge::http::JSON_ACCEPT_VALUE).await? {
        Ok(val) => {
            return json_version_at(&val, &["version"])
                .ok_or_else(|| format!("npm registry 响应缺少 version 字段 ({pkg})"));
        }
        // 部分私有或镜像源对 scoped 包不支持 `/@scope%2Fname/latest`，改读缩写包文档 `dist-tags.latest`
        Err(status) if pkg.starts_with('@') && matches!(status.as_u16(), 404 | 405) => {}
        Err(status) => return Err(format!("npm registry 返回错误状态码 {status} ({pkg})")),
    }

    let packument_url = format!("{base}/{encoded_pkg}");
    match get_registry_json(
        &packument_url,
        "application/vnd.npm.install-v1+json, application/json",
    )
    .await?
    {
        Ok(val) => json_version_at(&val, &["dist-tags", "latest"])
            .ok_or_else(|| format!("npm registry 响应缺少 dist-tags.latest ({pkg})")),
        Err(status) => Err(format!("npm registry 返回错误状态码 {status} ({pkg})")),
    }
}

fn find_executable_in_dirs<'a>(
    dirs: impl IntoIterator<Item = &'a Path>,
    names: &[String],
) -> Option<PathBuf> {
    dirs.into_iter()
        .filter(|d| d.is_dir())
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

fn find_executable_on_path(names: &[String]) -> Option<PathBuf> {
    let path_os = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path_os).collect();
    find_executable_in_dirs(dirs.iter().map(PathBuf::as_path), names)
}

fn pm_binary_names(pm: NodePm) -> Vec<String> {
    let base = pm.as_method();
    if cfg!(target_os = "windows") {
        vec![
            format!("{base}.cmd"),
            format!("{base}.exe"),
            base.to_string(),
        ]
    } else {
        vec![base.to_string()]
    }
}

/// 一次包管理器调用：可执行文件、完整参数、额外环境变量与展示给用户的可复制命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PmInvocation {
    pub bin: PathBuf,
    pub args: Vec<OsString>,
    pub envs: Vec<(&'static str, OsString)>,
    pub manual: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PmOp {
    Upgrade,
    Uninstall,
}

/// 包所在的全局安装位置：决定附加的定位参数/环境变量与优先使用的包管理器可执行文件目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GlobalTarget {
    extra_args: Vec<OsString>,
    envs: Vec<(&'static str, OsString)>,
    bin_dirs: Vec<PathBuf>,
}

/// 包目录所属的全局 `node_modules`（`<nm>/<name>` 或 `<nm>/@scope/<name>`）。
fn owning_node_modules(pkg_dir: &Path, pkg: &str) -> Option<PathBuf> {
    let depth = if pkg.starts_with('@') { 2 } else { 1 };
    let nm = pkg_dir.ancestors().nth(depth)?;
    nm.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("node_modules"))
        .then(|| nm.to_path_buf())
}

fn name_is(p: &Path, expected: &str) -> bool {
    p.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(expected))
}

/// 由纳管记录的包目录推导其全局安装位置，使升级/卸载落到同一份安装上，而不是 PATH 上首个包管理器的默认全局目录。
/// 布局无法识别（或由 Volta 等版本管理器托管）时返回错误，由用户按提示手动处理。
pub(crate) fn resolve_global_target(
    pm: NodePm,
    pkg: &str,
    pkg_dir: &Path,
) -> Result<GlobalTarget, String> {
    let unknown = || {
        format!(
            "无法从安装路径 {} 推导 {} 的全局目录",
            pkg_dir.display(),
            pm.as_method()
        )
    };
    let nm = owning_node_modules(pkg_dir, pkg).ok_or_else(unknown)?;
    let root = nm.parent().ok_or_else(unknown)?;
    let lower = nm.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    if lower.contains("/tools/image/packages/") {
        return Err(format!(
            "{} 由 Volta 托管，请在终端运行: volta install {pkg}",
            pkg_dir.display()
        ));
    }

    let os = |p: &Path| p.as_os_str().to_os_string();
    match pm {
        NodePm::Npm => {
            // npm `--prefix P -g`：Windows 落在 P/node_modules，Unix 落在 P/lib/node_modules
            let prefix = if cfg!(target_os = "windows") {
                root
            } else if name_is(root, "lib") {
                root.parent().ok_or_else(unknown)?
            } else {
                return Err(unknown());
            };
            Ok(GlobalTarget {
                extra_args: vec!["--prefix".into(), os(prefix)],
                envs: Vec::new(),
                bin_dirs: vec![prefix.to_path_buf(), prefix.join("bin")],
            })
        }
        NodePm::Pnpm => {
            // <global-dir>/<布局版本>/node_modules；global-dir 默认位于 PNPM_HOME/global
            let global_dir = root.parent().ok_or_else(unknown)?;
            let mut extra_args = vec![OsString::from("--global-dir"), os(global_dir)];
            let mut bin_dirs = Vec::new();
            if let Some(home) = global_dir
                .parent()
                .filter(|_| name_is(global_dir, "global"))
            {
                extra_args.push("--global-bin-dir".into());
                extra_args.push(os(home));
                bin_dirs.push(home.to_path_buf());
            }
            Ok(GlobalTarget {
                extra_args,
                envs: Vec::new(),
                bin_dirs,
            })
        }
        NodePm::Yarn => Ok(GlobalTarget {
            extra_args: vec!["--global-folder".into(), os(root)],
            envs: Vec::new(),
            bin_dirs: Vec::new(),
        }),
        NodePm::Bun => {
            // <BUN_INSTALL>/install/global/node_modules
            let install = root.parent().filter(|_| name_is(root, "global"));
            let base = install
                .filter(|p| name_is(p, "install"))
                .and_then(Path::parent)
                .ok_or_else(unknown)?;
            Ok(GlobalTarget {
                extra_args: Vec::new(),
                envs: vec![("BUN_INSTALL", os(base))],
                bin_dirs: vec![base.join("bin")],
            })
        }
    }
}

fn display_arg(arg: &OsString) -> String {
    let s = arg.to_string_lossy();
    if s.contains(' ') {
        format!("\"{s}\"")
    } else {
        s.into_owned()
    }
}

/// 组装一次升级或卸载调用（含可复制命令）；只读文件系统，不启动进程。
pub(crate) fn plan_pm_invocation(
    pm: NodePm,
    op: PmOp,
    pkg: &str,
    pkg_dir: &Path,
) -> Result<PmInvocation, String> {
    let pkg = validate_npm_package_name(pkg)?;
    let base_args = match op {
        PmOp::Upgrade => pm.upgrade_args(pkg),
        PmOp::Uninstall => pm.uninstall_args(pkg),
    };
    let generic_manual = match op {
        PmOp::Upgrade => pm.manual_upgrade_command(pkg),
        PmOp::Uninstall => pm.manual_uninstall_command(pkg),
    };
    let target = resolve_global_target(pm, pkg, pkg_dir)
        .map_err(|e| format!("{e}\n可手动运行: {generic_manual}"))?;

    let args: Vec<OsString> = base_args
        .into_iter()
        .map(OsString::from)
        .chain(target.extra_args)
        .collect();
    let env_prefix: String = target
        .envs
        .iter()
        .map(|(k, v)| format!("{k}={} ", display_arg(v)))
        .collect();
    let manual = format!(
        "{env_prefix}{} {}",
        pm.as_method(),
        args.iter().map(display_arg).collect::<Vec<_>>().join(" ")
    );

    let names = pm_binary_names(pm);
    let bin = find_executable_in_dirs(target.bin_dirs.iter().map(PathBuf::as_path), &names)
        .or_else(|| find_executable_on_path(&names))
        .ok_or_else(|| {
            format!(
                "未找到 {} 可执行程序，请确认已安装对应包管理器并配置环境变量\n可手动运行: {manual}",
                pm.as_method()
            )
        })?;

    Ok(PmInvocation {
        bin,
        args,
        envs: target.envs,
        manual,
    })
}

fn tail_output(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let joined = lines[lines.len().saturating_sub(8)..].join("\n");
    let count = joined.chars().count();
    if count > 500 {
        joined.chars().skip(count - 500).collect()
    } else {
        joined
    }
}

/// 以参数数组运行包管理器并持续读取输出（避免管道写满阻塞子进程），超时即终止进程。
pub(crate) async fn run_pm_command(inv: &PmInvocation, timeout: Duration) -> Result<(), String> {
    let manual = &inv.manual;
    let mut cmd = tokio::process::Command::new(&inv.bin);
    cmd.args(&inv.args)
        .envs(inv.envs.iter().map(|(k, v)| (*k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let child = cmd.spawn().map_err(|e| {
        format!(
            "无法启动包管理器 ({}): {e}\n可手动运行: {manual}",
            inv.bin.display()
        )
    })?;
    // 超时后 `wait_with_output` 的 future 被丢弃，`kill_on_drop` 随之终止子进程
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| {
            format!(
                "包管理器执行超时（>{}s），已中止进程；可手动运行: {manual}",
                timeout.as_secs()
            )
        })?
        .map_err(|e| format!("等待包管理器进程失败: {e}\n可手动运行: {manual}"))?;

    if output.status.success() {
        return Ok(());
    }
    let detail = Some(tail_output(&output.stderr))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| tail_output(&output.stdout));
    Err(if detail.is_empty() {
        format!(
            "执行失败 (退出码 {:?})，可手动运行: {manual}",
            output.status.code()
        )
    } else {
        format!("执行失败，可手动运行: {manual}\n{detail}")
    })
}

fn managed_pm_and_pkg(app: &InstalledApp) -> Result<(NodePm, String, PathBuf), String> {
    let pm = NodePm::from_method(&app.install_method)
        .ok_or_else(|| format!("不支持的包管理器类型: {}", app.install_method))?;
    let pkg = validate_npm_package_name(&app.asset_name)
        .map_err(|e| format!("{}（包名无效）: {e}", app.app_name))?
        .to_string();
    let pkg_dir = PathBuf::from(app.install_path.trim().trim_matches('"'));
    Ok((pm, pkg, pkg_dir))
}

async fn plan_blocking(
    pm: NodePm,
    op: PmOp,
    pkg: String,
    pkg_dir: PathBuf,
) -> Result<PmInvocation, String> {
    crate::installer::run_blocking(move || plan_pm_invocation(pm, op, &pkg, &pkg_dir))
        .await
        .map_err(|e| e.to_string())?
}

/// 原地升级纳管的 Node 全局包，并以升级后包目录内 `package.json` 的真实版本与路径更新记录。
pub async fn upgrade_managed(app: &InstalledApp) -> Result<InstalledApp, String> {
    let (pm, pkg, pkg_dir) = managed_pm_and_pkg(app)?;
    let inv = plan_blocking(pm, PmOp::Upgrade, pkg.clone(), pkg_dir.clone()).await?;
    run_pm_command(&inv, NODE_PM_CMD_TIMEOUT).await?;

    let dir = pkg_dir.clone();
    let (meta, installed_at) = crate::installer::run_blocking(move || {
        let installed_at =
            crate::scanner::AppScanner::detect_path_installed_at(&dir.to_string_lossy());
        (read_package_meta(&dir), installed_at)
    })
    .await
    .map_err(|e| e.to_string())?;
    let meta = meta
        .filter(|m| m.name == pkg && !m.version.trim().is_empty())
        .ok_or_else(|| {
            format!(
                "升级命令已完成，但未能在 {} 读取到 {pkg} 的版本；可手动运行: {}",
                pkg_dir.display(),
                inv.manual
            )
        })?;

    let mut updated = app.clone();
    updated.version = meta.version;
    updated.version_source = crate::models::VersionSource::Auto;
    updated.install_path = pkg_dir.to_string_lossy().into_owned();
    updated.installed_at = installed_at.unwrap_or_else(crate::now_secs);
    Ok(updated)
}

/// 经包管理器卸载纳管的 Node 全局包，并确认包目录确已移除。
pub async fn uninstall_managed(app: &InstalledApp) -> Result<(), String> {
    let (pm, pkg, pkg_dir) = managed_pm_and_pkg(app)?;
    let inv = plan_blocking(pm, PmOp::Uninstall, pkg, pkg_dir.clone()).await?;
    run_pm_command(&inv, NODE_PM_CMD_TIMEOUT).await?;

    let manifest = pkg_dir.join("package.json");
    let still_there = crate::installer::run_blocking(move || manifest.is_file())
        .await
        .map_err(|e| e.to_string())?;
    if still_there {
        return Err(format!(
            "包管理器已退出，但 {} 仍然存在；可手动运行: {}",
            pkg_dir.display(),
            inv.manual
        ));
    }
    Ok(())
}

/// 终端里要运行的 CLI：PATH 上的命令名，或磁盘上的 shim/可执行文件绝对路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliLaunch {
    Command(String),
    Script(PathBuf),
}

impl CliLaunch {
    fn text(&self) -> String {
        match self {
            Self::Command(name) => name.clone(),
            Self::Script(path) => path.to_string_lossy().into_owned(),
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Command(name) if scan_pm::is_safe_bin_name(name) => Ok(()),
            Self::Command(name) => Err(format!("非法的 CLI 启动命令名: {name}")),
            Self::Script(path) => {
                // 终端命令行会经 cmd / wt 词法解析：拒绝这些元字符（空格由参数引用处理）
                let s = path.to_string_lossy();
                if !path.is_absolute()
                    || !path.is_file()
                    || s.contains(['&', '|', '<', '>', '^', '%', '!', '"', ';', '`', '$'])
                    || s.chars().any(char::is_control)
                {
                    return Err(format!("非法的 CLI 启动路径: {s}"));
                }
                Ok(())
            }
        }
    }
}

/// 在包所属全局目录附近定位 CLI 的 shim（npm prefix / prefix/bin、pnpm home、bun bin、yarn bin、`node_modules/.bin`）。
pub fn locate_cli_shim(pkg_dir: &Path, pkg: &str, cli: &str) -> Option<PathBuf> {
    let nm = owning_node_modules(pkg_dir, pkg)?;
    let mut dirs = vec![nm.join(".bin")];
    for ancestor in nm.ancestors().skip(1).take(3) {
        dirs.push(ancestor.to_path_buf());
        dirs.push(ancestor.join("bin"));
    }
    dirs.iter()
        .find_map(|d| scan_pm::resolve_shim_in_bin_dir(d, cli))
}

/// 在终端里启动纳管 Node 包的 CLI：优先运行包所属全局目录中的 shim 绝对路径，找不到时交给 PATH 解析命令名。
pub fn launch_managed_cli(app: &InstalledApp) -> Result<(), String> {
    let pkg_dir = PathBuf::from(app.install_path.trim().trim_matches('"'));
    let meta = read_package_meta(&pkg_dir);
    if meta.is_none() && !pkg_dir.exists() {
        return Err(format!(
            "未能定位到该 Node CLI 包目录：{}。可能已被外部卸载。",
            pkg_dir.display()
        ));
    }
    let cli = meta
        .and_then(|m| m.cli_command)
        .or_else(|| default_cli_command_from_pkg_name(&app.asset_name))
        .ok_or_else(|| format!("未能从 {} 解析可执行 CLI 命令", app.app_name))?;
    let target = locate_cli_shim(&pkg_dir, &app.asset_name, &cli)
        .map(CliLaunch::Script)
        .unwrap_or(CliLaunch::Command(cli));
    launch_cli_in_terminal(&target)
}

#[cfg(any(not(target_os = "windows"), test))]
fn posix_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(any(target_os = "macos", test))]
fn applescript_string_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(any(target_os = "windows", test))]
fn powershell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// 在用户主目录（`%USERPROFILE%` / `$HOME`）拉起系统默认终端运行 CLI 并保持交互窗口。
pub fn launch_cli_in_terminal(target: &CliLaunch) -> Result<(), String> {
    target.validate()?;
    let home = super::paths::user_home_dir().unwrap_or_else(std::env::temp_dir);
    spawn_terminal(&home, target)
}

#[cfg(target_os = "windows")]
fn spawn_terminal(home: &Path, target: &CliLaunch) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

    let text = target.text();
    let is_ps1 = matches!(target, CliLaunch::Script(p) if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ps1")));
    let names = |n: &str| vec![n.to_string()];

    if let Some(wt) = find_executable_on_path(&names("wt.exe")) {
        let mut c = Command::new(wt);
        c.arg("-d").arg(home);
        if is_ps1 {
            c.args(["powershell.exe", "-NoExit", "-File"]).arg(&text);
        } else {
            c.args(["cmd", "/k"]).arg(&text);
        }
        c.spawn()
            .map_err(|e| format!("通过 Windows Terminal 启动 CLI 失败: {e}"))?;
        return Ok(());
    }

    for shell in ["pwsh.exe", "powershell.exe"] {
        if let Some(bin) = find_executable_on_path(&names(shell)) {
            let mut c = Command::new(bin);
            c.current_dir(home).arg("-NoExit");
            if is_ps1 {
                c.arg("-File").arg(&text);
            } else {
                c.arg("-Command")
                    .arg(format!("& {}", powershell_single_quote(&text)));
            }
            c.creation_flags(CREATE_NEW_CONSOLE)
                .spawn()
                .map_err(|e| format!("通过 PowerShell 启动 CLI 失败: {e}"))?;
            return Ok(());
        }
    }

    Command::new("cmd.exe")
        .args(["/c", "start", "", "/D"])
        .arg(home)
        .args(["cmd", "/k"])
        .arg(&text)
        .spawn()
        .map_err(|e| format!("启动终端运行 CLI 失败: {e}"))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn spawn_terminal(home: &Path, target: &CliLaunch) -> Result<(), String> {
    let shell_cmd = format!(
        "cd {} && {}",
        posix_single_quote(&home.to_string_lossy()),
        posix_single_quote(&target.text())
    );
    let script = format!(
        "tell application \"Terminal\" to do script \"{}\"",
        applescript_string_escape(&shell_cmd)
    );
    std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .spawn()
        .map_err(|e| format!("启动 macOS Terminal 失败: {e}"))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn spawn_terminal(home: &Path, target: &CliLaunch) -> Result<(), String> {
    let shell_cmd = format!(
        "{}; exec \"${{SHELL:-sh}}\"",
        posix_single_quote(&target.text())
    );
    let terminals: &[(&str, &[&str])] = &[
        ("x-terminal-emulator", &["-e", "sh", "-c"]),
        ("gnome-terminal", &["--", "sh", "-c"]),
        ("konsole", &["-e", "sh", "-c"]),
        ("xfce4-terminal", &["-x", "sh", "-c"]),
        ("alacritty", &["-e", "sh", "-c"]),
        ("kitty", &["sh", "-c"]),
        ("wezterm", &["start", "--", "sh", "-c"]),
        ("xterm", &["-e", "sh", "-c"]),
    ];
    for (term, args) in terminals {
        if let Some(bin) = find_executable_on_path(&[term.to_string()]) {
            std::process::Command::new(bin)
                .current_dir(home)
                .args(*args)
                .arg(&shell_cmd)
                .spawn()
                .map_err(|e| format!("启动终端 {term} 失败: {e}"))?;
            return Ok(());
        }
    }
    Err("未检测到可用的 Linux 终端模拟器（gnome-terminal / konsole / xterm 等）".to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn spawn_terminal(_home: &Path, _target: &CliLaunch) -> Result<(), String> {
    Err("当前操作系统不支持拉起终端".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_npm_package_name_strictly_filters_unsafe_inputs() {
        for ok in ["@openai/codex", "opencode-ai", "foo.bar", "my_tool-1"] {
            assert_eq!(validate_npm_package_name(ok).unwrap(), ok);
        }
        for bad in [
            "",
            "   ",
            "opencode-ai ",
            "@openai/codex; rm -rf /",
            "../evil",
            "@scope/../evil",
            "git+https://github.com/a/b",
            "https://registry.npmjs.org/foo",
            "foo bar",
            ".hidden",
            "_internal",
            "pkg&&calc",
        ] {
            assert!(
                validate_npm_package_name(bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn parse_public_npm_registry_ignores_auth_tokens_and_credentials() {
        let npmrc = r#"
//registry.npmjs.org/:_authToken=npm_secret_token
_authToken="top-secret"
_password=secret
username=alice
registry = "https://registry.npmmirror.com/" # mirror
"#;
        assert_eq!(
            parse_public_npm_registry_from_npmrc(npmrc).as_deref(),
            Some("https://registry.npmmirror.com")
        );

        let cred_url = "registry=https://user:pass@registry.example.com/\n";
        assert!(parse_public_npm_registry_from_npmrc(cred_url).is_none());

        let token_only = "//registry.npmjs.org/:_authToken=npm_secret_token\n";
        assert!(parse_public_npm_registry_from_npmrc(token_only).is_none());
    }

    #[tokio::test]
    async fn fetch_latest_npm_version_queries_registry_without_github_token() {
        let srv = crate::test_support::serve(|req| {
            assert!(
                !req.to_ascii_lowercase().contains("authorization"),
                "npm registry request must never carry Authorization header: {req}"
            );
            if req.starts_with("GET /@openai%2Fcodex/latest ") {
                crate::test_support::Reply::ok(r#"{"name":"@openai/codex","version":"0.9.1"}"#)
            } else {
                crate::test_support::Reply::status("404 Not Found")
            }
        })
        .await;

        let ver = fetch_latest_npm_version_from_registry(&srv.base, "@openai/codex")
            .await
            .expect("should parse version");
        assert_eq!(ver, "0.9.1");
    }

    #[tokio::test]
    async fn fetch_latest_npm_version_falls_back_to_packument_for_scoped_packages() {
        let srv = crate::test_support::serve(|req| {
            if req.starts_with("GET /@openai%2Fcodex/latest ") {
                crate::test_support::Reply::status("405 Method Not Allowed")
            } else if req.starts_with("GET /@openai%2Fcodex ") {
                crate::test_support::Reply::ok(r#"{"dist-tags":{"latest":"0.9.2"}}"#)
            } else {
                crate::test_support::Reply::status("404 Not Found")
            }
        })
        .await;
        let ver = fetch_latest_npm_version_from_registry(&srv.base, "@openai/codex")
            .await
            .expect("packument fallback");
        assert_eq!(ver, "0.9.2");
    }

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }

    #[test]
    fn global_target_binds_each_package_manager_to_the_packages_own_location() {
        let base = Path::new(if cfg!(target_os = "windows") {
            r"D:\node"
        } else {
            "/opt/node"
        });

        // npm：Windows 平铺 prefix / Unix lib 布局
        let npm_pkg = if cfg!(target_os = "windows") {
            base.join("node_modules").join("@openai").join("codex")
        } else {
            base.join("lib")
                .join("node_modules")
                .join("@openai")
                .join("codex")
        };
        let t = resolve_global_target(NodePm::Npm, "@openai/codex", &npm_pkg).unwrap();
        assert_eq!(
            t.extra_args,
            vec![os("--prefix"), base.as_os_str().to_os_string()]
        );

        // pnpm：<PNPM_HOME>/global/5/node_modules/<pkg>
        let pnpm_home = base.join("pnpm");
        let pnpm_pkg = pnpm_home
            .join("global")
            .join("5")
            .join("node_modules")
            .join("opencode-ai");
        let t = resolve_global_target(NodePm::Pnpm, "opencode-ai", &pnpm_pkg).unwrap();
        assert_eq!(
            t.extra_args,
            vec![
                os("--global-dir"),
                pnpm_home.join("global").into_os_string(),
                os("--global-bin-dir"),
                pnpm_home.clone().into_os_string(),
            ]
        );

        // yarn：<global-folder>/node_modules/<pkg>
        let yarn_folder = base.join("yarn").join("global");
        let t = resolve_global_target(
            NodePm::Yarn,
            "opencode-ai",
            &yarn_folder.join("node_modules").join("opencode-ai"),
        )
        .unwrap();
        assert_eq!(
            t.extra_args,
            vec![os("--global-folder"), yarn_folder.into_os_string()]
        );

        // bun：<BUN_INSTALL>/install/global/node_modules/<pkg>
        let bun_base = base.join(".bun");
        let t = resolve_global_target(
            NodePm::Bun,
            "opencode-ai",
            &bun_base
                .join("install")
                .join("global")
                .join("node_modules")
                .join("opencode-ai"),
        )
        .unwrap();
        assert!(t.extra_args.is_empty());
        assert_eq!(t.envs, vec![("BUN_INSTALL", bun_base.into_os_string())]);

        // 路径与包名不对应、Volta 托管：拒绝自动执行
        assert!(resolve_global_target(NodePm::Npm, "@openai/codex", &base.join("codex")).is_err());
        let volta_pkg = base
            .join("tools")
            .join("image")
            .join("packages")
            .join("opencode-ai")
            .join("lib")
            .join("node_modules")
            .join("opencode-ai");
        let err = resolve_global_target(NodePm::Npm, "opencode-ai", &volta_pkg).unwrap_err();
        assert!(err.contains("volta install opencode-ai"));
    }

    #[tokio::test]
    async fn run_pm_command_drains_large_output_and_enforces_timeout() {
        // 输出远超管道缓冲（~64KB+）也必须正常结束，而不是阻塞到超时
        let (bin, noisy_args, slow_args): (PathBuf, Vec<OsString>, Vec<OsString>) = if cfg!(
            target_os = "windows"
        ) {
            (
                    PathBuf::from("powershell.exe"),
                    vec![
                        os("-NoProfile"),
                        os("-Command"),
                        os("1..20000 | % { [Console]::Error.WriteLine('npm warn deprecated line ' + $_) }"),
                    ],
                    vec![os("-NoProfile"), os("-Command"), os("Start-Sleep -Seconds 30")],
                )
        } else {
            (
                    PathBuf::from("sh"),
                    vec![
                        os("-c"),
                        os("i=0; while [ $i -lt 20000 ]; do echo \"npm warn deprecated line $i\" >&2; i=$((i+1)); done"),
                    ],
                    vec![os("-c"), os("sleep 30")],
                )
        };
        let noisy = PmInvocation {
            bin: bin.clone(),
            args: noisy_args,
            envs: Vec::new(),
            manual: "npm install -g x@latest".into(),
        };
        run_pm_command(&noisy, Duration::from_secs(60))
            .await
            .expect("noisy command must complete");

        let slow = PmInvocation {
            bin,
            args: slow_args,
            envs: Vec::new(),
            manual: "npm install -g x@latest".into(),
        };
        let started = std::time::Instant::now();
        let err = run_pm_command(&slow, Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(err.contains("超时"));
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn locate_cli_shim_finds_prefix_and_bin_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("prefix");
        let pkg_dir = if cfg!(target_os = "windows") {
            prefix.join("node_modules").join("opencode-ai")
        } else {
            prefix.join("lib").join("node_modules").join("opencode-ai")
        };
        std::fs::create_dir_all(&pkg_dir).unwrap();
        let shim = if cfg!(target_os = "windows") {
            prefix.join("opencode.cmd")
        } else {
            std::fs::create_dir_all(prefix.join("bin")).unwrap();
            prefix.join("bin").join("opencode")
        };
        std::fs::write(&shim, b"").unwrap();
        assert_eq!(
            locate_cli_shim(&pkg_dir, "opencode-ai", "opencode"),
            Some(shim)
        );
        assert_eq!(locate_cli_shim(&pkg_dir, "opencode-ai", "missing"), None);
    }

    #[test]
    fn cli_launch_rejects_unsafe_targets_and_quotes_for_each_shell() {
        assert!(CliLaunch::Command("codex".into()).validate().is_ok());
        assert!(CliLaunch::Command("codex & calc".into())
            .validate()
            .is_err());
        assert!(CliLaunch::Script(PathBuf::from("relative.cmd"))
            .validate()
            .is_err());

        let tmp = tempfile::tempdir().unwrap();
        let evil = tmp.path().join("a&calc.cmd");
        std::fs::write(&evil, b"").unwrap();
        assert!(CliLaunch::Script(evil).validate().is_err());
        let ok = tmp.path().join("with space").join("codex.cmd");
        std::fs::create_dir_all(ok.parent().unwrap()).unwrap();
        std::fs::write(&ok, b"").unwrap();
        assert!(CliLaunch::Script(ok).validate().is_ok());

        assert_eq!(posix_single_quote("/Users/o'neil"), r"'/Users/o'\''neil'");
        assert_eq!(
            applescript_string_escape(r#"cd '/a "b"' && 'c\d'"#),
            r#"cd '/a \"b\"' && 'c\\d'"#
        );
        assert_eq!(
            powershell_single_quote(r"C:\it's\x.cmd"),
            r"'C:\it''s\x.cmd'"
        );
    }
}
