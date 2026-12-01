//! Node 全局包管理器纳管生命周期：公开 npm registry 检查更新、参数数组原地升级/卸载、
//! 本地 `package.json` 版本同步，以及用户主目录终端启动。
//! 严格安全护栏：绝不读取 `.npmrc` 凭据，绝不通过 shell 字符串拼接执行命令，绝不透传 GitHub Token。

pub use crate::scanner::node_pm::validate_npm_package_name;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_NPM_REGISTRY: &str = "https://registry.npmjs.org";
const NODE_PM_CMD_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_NPM_REGISTRY_BODY_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledNodePkgMeta {
    pub name: String,
    pub version: String,
    pub cli_command: Option<String>,
}

/// 安装方式是否为受支持的 Node 全局包管理器。
pub fn is_node_pm_method(method: &str) -> bool {
    matches!(method.trim(), "npm" | "pnpm" | "yarn" | "bun")
}

/// 校验 CLI 命令名（仅允许安全的命令文件名，禁止空白、分隔符与 shell 元字符）。
pub fn is_safe_cli_command(cmd: &str) -> bool {
    let t = cmd.trim();
    !t.is_empty()
        && !t.starts_with('.')
        && t.len() <= 128
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn default_cli_command_from_pkg_name(pkg: &str) -> Option<String> {
    let trimmed = pkg.trim();
    let base = trimmed.rsplit('/').next().unwrap_or(trimmed).trim();
    is_safe_cli_command(base).then(|| base.to_string())
}

/// 只读读取 `<pkg_dir>/package.json` 的包名、版本与首选 `bin` 命令名。
pub fn read_package_meta(pkg_dir: &Path) -> Option<InstalledNodePkgMeta> {
    let pkg_json = pkg_dir.join("package.json");
    if !pkg_json.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&pkg_json).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    let name = val.get("name").and_then(|v| v.as_str())?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let unscoped = name.rsplit('/').next().unwrap_or(&name).trim().to_string();
    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let cli_command = match val.get("bin") {
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => {
            is_safe_cli_command(&unscoped).then_some(unscoped)
        }
        Some(serde_json::Value::Object(map)) => map
            .keys()
            .find(|k| k.eq_ignore_ascii_case(&unscoped) && is_safe_cli_command(k))
            .or_else(|| map.keys().find(|k| is_safe_cli_command(k)))
            .cloned(),
        _ => None,
    };

    Some(InstalledNodePkgMeta {
        name,
        version,
        cli_command,
    })
}

/// 仅从 `.npmrc` 解析公开 `http(s)` `registry=`（忽略注释、`user:pass@` 与一切 `_authToken`/`_auth`/`_password` 凭据）。
pub fn parse_public_npm_registry_from_npmrc(content: &str) -> Option<String> {
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((key, raw_val)) = trimmed.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("registry") {
            continue;
        }
        let val = strip_quotes_and_comment(raw_val);
        if let Some(clean) = validate_public_registry_url(&val) {
            return Some(clean);
        }
    }
    None
}

fn strip_quotes_and_comment(raw: &str) -> String {
    let t = raw.trim();
    if let Some(quoted) = t
        .strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .or_else(|| t.strip_prefix('\'').and_then(|rest| rest.split('\'').next()))
    {
        return quoted.trim().to_string();
    }
    t.split(" #")
        .next()
        .unwrap_or(t)
        .split(" ;")
        .next()
        .unwrap_or(t)
        .trim()
        .to_string()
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
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    Some(trimmed.trim_end_matches('/').to_string())
}

/// 解析公开 npm registry（用户 `~/.npmrc` 优先，其次系统 npmrc，默认 `https://registry.npmjs.org`）。
pub fn resolve_public_npm_registry() -> String {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = super::paths::user_home_dir() {
        candidates.push(home.join(".npmrc"));
    }
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        candidates.push(PathBuf::from(appdata).join("npm").join("etc").join("npmrc"));
    }
    if let Ok(prefix) = std::env::var("PREFIX") {
        if !prefix.trim().is_empty() {
            candidates.push(PathBuf::from(prefix.trim()).join("etc").join("npmrc"));
        }
    }
    for path in candidates {
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Some(url) = parse_public_npm_registry_from_npmrc(&content) {
                return url;
            }
        }
    }
    DEFAULT_NPM_REGISTRY.to_string()
}

/// 经无认证代理感知连接池查询公开 npm registry 最新版本号（绝不携带 GitHub Token 或 `.npmrc` 凭据）。
pub async fn fetch_latest_npm_version(pkg: &str) -> Result<String, String> {
    fetch_latest_npm_version_from_registry(&resolve_public_npm_registry(), pkg).await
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

    let client = crate::forge::http::manifest_client();
    let latest_url = format!("{base}/{encoded_pkg}/latest");
    let resp = client
        .get(&latest_url)
        .header(reqwest::header::ACCEPT, crate::forge::http::JSON_ACCEPT_VALUE)
        .send()
        .await
        .map_err(|e| {
            crate::proxy::note_transport_error(&e);
            format!("请求 npm registry 失败: {e}")
        })?;

    let status = resp.status();
    if status.is_success() {
        let bytes = crate::forge::http::read_body_capped(resp, MAX_NPM_REGISTRY_BODY_BYTES)
            .await
            .map_err(|e| format!("读取 npm registry 响应失败: {e}"))?;
        let val: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("解析 npm 元数据失败: {e}"))?;
        let version = val
            .get("version")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("npm registry 响应缺少 version 字段 ({pkg})"))?;
        return Ok(version.to_string());
    }

    // 部分私有或镜像源对 scoped 包不支持 `/@scope%2Fname/latest`，尝试读缩写包文档 `dist-tags.latest`
    if pkg.starts_with('@') && matches!(status.as_u16(), 404 | 405) {
        let packument_url = format!("{base}/{encoded_pkg}");
        let resp2 = client
            .get(&packument_url)
            .header(
                reqwest::header::ACCEPT,
                "application/vnd.npm.install-v1+json, application/json",
            )
            .send()
            .await
            .map_err(|e| {
                crate::proxy::note_transport_error(&e);
                format!("请求 npm registry 失败: {e}")
            })?;
        if !resp2.status().is_success() {
            return Err(format!(
                "npm registry 返回错误状态码 {} ({pkg})",
                resp2.status()
            ));
        }
        let bytes = crate::forge::http::read_body_capped(resp2, MAX_NPM_REGISTRY_BODY_BYTES)
            .await
            .map_err(|e| format!("读取 npm registry 响应失败: {e}"))?;
        let val: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("解析 npm 元数据失败: {e}"))?;
        let version = val
            .get("dist-tags")
            .and_then(|dt| dt.get("latest"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("npm registry 响应缺少 dist-tags.latest ({pkg})"))?;
        return Ok(version.to_string());
    }

    Err(format!("npm registry 返回错误状态码 {status} ({pkg})"))
}

pub fn manual_upgrade_command(method: &str, pkg: &str) -> String {
    match method {
        "pnpm" => format!("pnpm add -g {pkg}@latest"),
        "yarn" => format!("yarn global add {pkg}@latest"),
        "bun" => format!("bun add -g {pkg}@latest"),
        _ => format!("npm install -g {pkg}@latest"),
    }
}

pub fn manual_uninstall_command(method: &str, pkg: &str) -> String {
    match method {
        "pnpm" => format!("pnpm remove -g {pkg}"),
        "yarn" => format!("yarn global remove {pkg}"),
        "bun" => format!("bun remove -g {pkg}"),
        _ => format!("npm uninstall -g {pkg}"),
    }
}

fn find_executable_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_os = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_os) {
        if !dir.is_dir() {
            continue;
        }
        for name in names {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn resolve_pm_binary(method: &str) -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    let candidates: Vec<String> = vec![format!("{method}.cmd"), format!("{method}.exe"), method.to_string()];
    #[cfg(not(target_os = "windows"))]
    let candidates: Vec<String> = vec![method.to_string()];

    let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
    find_executable_on_path(&refs).ok_or_else(|| {
        format!("未在 PATH 中找到 {method} 可执行程序，请确认已安装对应包管理器并配置环境变量")
    })
}

fn tail_output(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(8);
    let joined = lines[start..].join("\n");
    if joined.chars().count() > 500 {
        let skipped = joined.chars().count() - 500;
        joined.chars().skip(skipped).collect()
    } else {
        joined
    }
}

fn run_pm_command(bin: &Path, args: &[String], manual_cmd: &str) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| {
        format!("无法启动包管理器 ({}): {e}\n可手动运行: {manual_cmd}", bin.display())
    })?;

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output().map_err(|e| {
                    format!("读取包管理器输出失败: {e}\n可手动运行: {manual_cmd}")
                })?;
                if status.success() {
                    return Ok(());
                }
                let stderr_tail = tail_output(&output.stderr);
                let stdout_tail = tail_output(&output.stdout);
                let detail = if !stderr_tail.is_empty() {
                    stderr_tail
                } else {
                    stdout_tail
                };
                return Err(if detail.is_empty() {
                    format!("执行失败 (退出码 {:?})，可手动运行: {manual_cmd}", status.code())
                } else {
                    format!("执行失败，可手动运行: {manual_cmd}\n{detail}")
                });
            }
            Ok(None) => {
                if start.elapsed() >= NODE_PM_CMD_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "包管理器执行超时（>{}s），已中止进程；可手动运行: {manual_cmd}",
                        NODE_PM_CMD_TIMEOUT.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return Err(format!("等待包管理器进程失败: {e}\n可手动运行: {manual_cmd}"));
            }
        }
    }
}

/// 通过参数数组调用对应包管理器全局升级至 `@latest`（绝不拼接 shell 字符串）。
pub fn upgrade_package(method: &str, pkg: &str) -> Result<(), String> {
    if !is_node_pm_method(method) {
        return Err(format!("不支持的包管理器类型: {method}"));
    }
    let pkg = validate_npm_package_name(pkg)?;
    let manual = manual_upgrade_command(method, pkg);
    let bin = resolve_pm_binary(method).map_err(|e| format!("{e}\n可手动运行: {manual}"))?;
    let target = format!("{pkg}@latest");
    let args: Vec<String> = match method {
        "pnpm" => vec!["add".into(), "-g".into(), target],
        "yarn" => vec!["global".into(), "add".into(), target],
        "bun" => vec!["add".into(), "-g".into(), target],
        _ => vec!["install".into(), "-g".into(), target],
    };
    run_pm_command(&bin, &args, &manual)
}

/// 通过参数数组调用对应包管理器全局卸载（绝不拼接 shell 字符串）。
pub fn uninstall_package(method: &str, pkg: &str) -> Result<(), String> {
    if !is_node_pm_method(method) {
        return Err(format!("不支持的包管理器类型: {method}"));
    }
    let pkg = validate_npm_package_name(pkg)?;
    let manual = manual_uninstall_command(method, pkg);
    let bin = resolve_pm_binary(method).map_err(|e| format!("{e}\n可手动运行: {manual}"))?;
    let args: Vec<String> = match method {
        "pnpm" => vec!["remove".into(), "-g".into(), pkg.to_string()],
        "yarn" => vec!["global".into(), "remove".into(), pkg.to_string()],
        "bun" => vec!["remove".into(), "-g".into(), pkg.to_string()],
        _ => vec!["uninstall".into(), "-g".into(), pkg.to_string()],
    };
    run_pm_command(&bin, &args, &manual)
}

#[cfg(target_os = "macos")]
fn posix_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 在用户主目录（`%USERPROFILE%` / `$HOME`）拉起系统默认终端运行 CLI 命令并保持交互窗口。
pub fn launch_cli_in_terminal(cli_cmd: &str, _pkg_dir: &Path) -> Result<(), String> {
    let cmd_clean = cli_cmd.trim();
    if !is_safe_cli_command(cmd_clean) {
        return Err(format!("非法的 CLI 启动命令名: {cli_cmd}"));
    }
    let home = super::paths::user_home_dir().unwrap_or_else(std::env::temp_dir);

    #[cfg(target_os = "windows")]
    {
        if let Some(wt) = find_executable_on_path(&["wt.exe"]) {
            Command::new(wt)
                .args(["-d"])
                .arg(&home)
                .args(["cmd", "/k", cmd_clean])
                .spawn()
                .map_err(|e| format!("通过 Windows Terminal 启动 CLI 失败: {e}"))?;
            return Ok(());
        }
        Command::new("cmd.exe")
            .args(["/c", "start", "", "/D"])
            .arg(&home)
            .args(["cmd", "/k", cmd_clean])
            .spawn()
            .map_err(|e| format!("启动终端运行 CLI 失败: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"Terminal\" to do script \"cd {} && {}\"",
            posix_single_quote(&home.to_string_lossy()),
            cmd_clean
        );
        Command::new("osascript")
            .arg("-e")
            .arg(script)
            .spawn()
            .map_err(|e| format!("启动 macOS Terminal 失败: {e}"))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let shell_cmd = format!("{cmd_clean}; exec ${{SHELL:-sh}}");
        let terminals: &[(&str, &[&str])] = &[
            ("x-terminal-emulator", &["-e", "sh", "-c"]),
            ("gnome-terminal", &["--", "sh", "-c"]),
            ("konsole", &["-e", "sh", "-c"]),
            ("xfce4-terminal", &["-e", "sh", "-c"]),
            ("alacritty", &["-e", "sh", "-c"]),
            ("kitty", &["sh", "-c"]),
            ("wezterm", &["start", "--", "sh", "-c"]),
            ("xterm", &["-e", "sh", "-c"]),
        ];
        for (term, args) in terminals {
            if let Some(bin) = find_executable_on_path(&[term]) {
                let mut p = Command::new(bin);
                p.current_dir(&home);
                if *term == "xfce4-terminal" {
                    p.arg("-x").args(["sh", "-c", &shell_cmd]);
                } else {
                    p.args(*args).arg(&shell_cmd);
                }
                p.spawn()
                    .map_err(|e| format!("启动终端 {term} 失败: {e}"))?;
                return Ok(());
            }
        }
        return Err("未检测到可用的 Linux 终端模拟器（gnome-terminal / konsole / xterm 等）".to_string());
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = home;
        Err("当前操作系统不支持拉起终端".to_string())
    }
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
}
