//! 手动「探测版本 / 重新探测版本」：用户对单个无静态版本源的应用（版本未知，或既往仅通过探测/手动设置版本）
//! 显式触发，运行其主程序的 `--version`，从输出中取出版本号并写回安装记录。扫描与刷新阶段从不调用本模块（ADR-0033）。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};

use super::InstallerHost;
use crate::AppResult;
use yezi_model::models::{InstalledApp, VersionSource};

/// 探测进程的最长运行时间；图形程序常忽略 `--version` 并弹出窗口，超时即终止。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// 单个输出流最多读取的字节数；版本号总在输出开头，其余内容不关心。
const MAX_OUTPUT_BYTES: u64 = 16 * 1024;

fn version_token_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // 版本号前不得紧跟字母数字或点（避免从 `abc1.2.3`、`x.1.2` 中间截取）；
        // 后缀只认明确的预发布标记，构建标记（`-full_build`）不并入版本。
        regex::Regex::new(
            r"(?:^|[^\w.])[vV]?(\d+(?:\.\d+){1,3}(?:-(?i:alpha|beta|rc|pre|preview|dev|canary|nightly)(?:\.?\d+)*)?)",
        )
        .expect("version token regex")
    })
}

fn starts_with_sep_digit(s: &str, sep: u8) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0] == sep && b[1].is_ascii_digit()
}

fn parse_ipv4_octets(s: &str) -> Option<[u8; 4]> {
    let mut parts = s.split('.');
    let a = parts.next()?.parse::<u8>().ok()?;
    let b = parts.next()?.parse::<u8>().ok()?;
    let c = parts.next()?.parse::<u8>().ok()?;
    let d = parts.next()?.parse::<u8>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some([a, b, c, d])
}

fn is_reserved_ipv4(octets: [u8; 4]) -> bool {
    matches!(
        octets,
        [0, 0, 0, 0]
            | [127, ..]
            | [192, 168, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [224..=255, ..]
    )
}

fn is_plausible_version_match(line: &str, cap: &regex::Captures<'_>) -> bool {
    let Some(m) = cap.get(1) else {
        return false;
    };
    let has_v_prefix = m.start() > 0 && matches!(line.as_bytes()[m.start() - 1], b'v' | b'V');
    let prefix_start = if has_v_prefix {
        m.start() - 1
    } else {
        m.start()
    };
    let before = &line[..prefix_start];
    let after = &line[m.end()..];

    // 排除尾随多余段（如 1.2.3.4.5 或紧接数字）
    if starts_with_sep_digit(after, b'.')
        || after.as_bytes().first().is_some_and(u8::is_ascii_digit)
    {
        return false;
    }
    // 排除 URL / 主机名 / IPv4:端口 / IPv4 CIDR / 保留 IPv4 上下文
    if before.ends_with("://") || before.ends_with('@') {
        return false;
    }
    let octets = if !has_v_prefix {
        parse_ipv4_octets(m.as_str())
    } else {
        None
    };
    if octets.is_some()
        && (starts_with_sep_digit(after, b':') || starts_with_sep_digit(after, b'/'))
    {
        return false;
    }
    if octets.is_some_and(is_reserved_ipv4) {
        return false;
    }
    true
}

/// 从 `--version` 输出取第一个形如 `1.2`、`1.2.3`、`1.2.3.4`、`1.2.3-beta.1` 的版本号（去前导 `v`），
/// 过滤 URL、端口、OID 与保留/内网 IPv4（如 `192.168.1.20`）。
pub(crate) fn parse_version_output(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        version_token_re()
            .captures_iter(line)
            .find(|cap| is_plausible_version_match(line, cap))
            .map(|cap| cap[1].to_string())
    })
}

/// 可作为探测目标的主程序：Windows 仅 `.exe`；其余平台排除桌面文件、脚本与应用包目录。
fn is_probeable_binary(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if cfg!(target_os = "windows") {
        ext == "exe"
    } else {
        !matches!(
            ext.as_str(),
            "desktop" | "app" | "lnk" | "cmd" | "ps1" | "dmg" | "deb" | "rpm"
        )
    }
}

/// 解析探测目标主程序（阻塞）：记录路径是文件则直用，是目录则仅在其中解析主程序。
fn resolve_probe_target(app: &InstalledApp) -> Result<PathBuf, String> {
    super::managed::ensure_version_editable(app, true)?;
    super::protected::check_entry_owner(app)?;
    let raw = yezi_scanner::version::unquote_path(&app.install_path);
    if raw.is_empty() {
        return Err("该应用没有记录安装路径".into());
    }
    let recorded = Path::new(raw);
    if !recorded.exists() {
        return Err("安装路径不存在".into());
    }
    if recorded.is_dir()
        && recorded
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        return Err("该应用的主程序类型不支持探测版本".into());
    }
    if super::managed::is_temp_installer_path(raw)
        || yezi_scanner::AppScanner::is_cache_or_temp_directory(recorded)
    {
        return Err("目标看起来是安装包而非已安装的主程序，已拒绝运行".into());
    }
    let exe = if recorded.is_file() {
        recorded.to_path_buf()
    } else {
        let config = yezi_scanner::ScanConfig::from(app.app_name.as_str());
        let found = yezi_scanner::AppScanner::find_exe_in_directory(recorded, &config)
            .ok_or_else(|| "找不到该应用的主程序".to_string())?;
        PathBuf::from(found)
    };
    if !exe.is_file() || !is_probeable_binary(&exe) {
        return Err("该应用的主程序类型不支持探测版本".into());
    }
    if super::managed::is_temp_installer_path(&exe.to_string_lossy()) {
        return Err("目标看起来是安装包而非已安装的主程序，已拒绝运行".into());
    }
    Ok(exe)
}

async fn read_capped<R: AsyncRead + Unpin>(stream: Option<R>, out: Arc<Mutex<Vec<u8>>>) {
    let Some(mut stream) = stream else { return };
    let cap = MAX_OUTPUT_BYTES as usize;
    let mut chunk = [0u8; 4096];
    let mut total = 0usize;
    while total < cap {
        let limit = chunk.len().min(cap - total);
        match stream.read(&mut chunk[..limit]).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Ok(mut guard) = out.lock() {
                    guard.extend_from_slice(&chunk[..n]);
                }
                total += n;
            }
        }
    }
}

/// 等待流读取结束；若子孙进程仍占着管道，超时后中止任务并返回已读到的前缀字节。
async fn finish_read(
    mut task: tokio::task::JoinHandle<()>,
    buf: Arc<Mutex<Vec<u8>>>,
    grace: Duration,
) -> Vec<u8> {
    if tokio::time::timeout(grace, &mut task).await.is_err() {
        task.abort();
    }
    buf.lock().map(|g| g.clone()).unwrap_or_default()
}

/// 一次运行的输出与是否超时。
struct Captured {
    text: String,
    timed_out: bool,
}

/// 以参数数组运行 `exe`（不经 shell），收集 stdout 与 stderr 的开头部分。
/// 进程退出或超时即停止等待并终止进程；输出按上限截断，退出码不参与判定
/// （部分程序以非零码响应 `--version`）。
async fn run_capture(exe: &Path, args: &[&str], timeout: Duration) -> Result<Captured, String> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(parent) = exe.parent().filter(|p| !p.as_os_str().is_empty()) {
        cmd.current_dir(parent);
    }
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法运行 {}: {e}", exe.display()))?;
    let out_buf = Arc::new(Mutex::new(Vec::new()));
    let err_buf = Arc::new(Mutex::new(Vec::new()));
    let out_task = tokio::spawn(read_capped(child.stdout.take(), Arc::clone(&out_buf)));
    let err_task = tokio::spawn(read_capped(child.stderr.take(), Arc::clone(&err_buf)));

    let timed_out = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(status) => {
            status.map_err(|e| e.to_string())?;
            false
        }
        Err(_) => {
            child.kill().await.map_err(|e| e.to_string())?;
            true
        }
    };

    let out = finish_read(out_task, out_buf, Duration::from_secs(1)).await;
    let err = finish_read(err_task, err_buf, Duration::from_secs(1)).await;

    let mut text = String::from_utf8_lossy(&out).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&err));
    Ok(Captured { text, timed_out })
}

/// 探测 `exe` 的版本：运行 `exe --version` 并解析输出。
/// 超时但已输出版本号时照常采用；超时且无版本号时提示程序可能不支持 `--version`。
async fn probe_exe_version(exe: &Path, timeout: Duration) -> Result<String, String> {
    let captured = run_capture(exe, &["--version"], timeout).await?;
    if let Some(version) = parse_version_output(&captured.text) {
        return Ok(version);
    }
    if captured.timed_out {
        Err(format!(
            "运行超过 {} 秒仍未返回，已终止进程；该程序可能不支持 --version",
            timeout.as_secs()
        ))
    } else {
        Err("输出中没有识别到版本号".to_string())
    }
}

/// 手动探测单个已纳管应用的版本并写回记录，随后按新版本对齐更新判定行。
/// 返回探测到的版本号。
pub async fn probe_installed_version(state: &dyn InstallerHost, app_id: &str) -> AppResult<String> {
    let guard = state.install_locks().try_acquire(app_id)?;
    let (app, revision) = {
        let db = state.db()?;
        db.in_write_scope(|| {
            Ok((
                db.get_installed_app(app_id)?,
                db.installation_revision(app_id)?,
            ))
        })?
    };
    let app = app.ok_or_else(|| format!("未找到已安装或管理的应用: {app_id}"))?;
    guard.lock_installed(&app)?;
    if super::appx_receipt::is_installed(&app) {
        // Package applications are activated through their OS registration;
        // running the raw executable with --version is not an alternate activation mode.
        #[cfg(windows)]
        {
            let binding = {
                let db = state.db()?;
                super::appx_receipt::Binding::load(&db, &app)
            }
            .ok_or("缺少此安装代的 Windows 包凭据；未执行程序")?;
            let observed = super::run_blocking(move || {
                let family = binding.expected.product.strip_prefix("appx:")?;
                let [current]: [_; 1] = super::platform::windows::appx_native::current(family)?
                    .try_into()
                    .ok()?;
                (current.full == binding.full
                    && current.publisher == binding.expected.publisher
                    && current.entry == std::path::Path::new(&app.install_path)
                    && binding.aumid().as_deref() == Some(current.aumid.as_str()))
                .then_some(current.version)
            })
            .await?;
            return observed.ok_or_else(|| {
                crate::AppError::new("无法核对此 Windows 应用包的当前用户注册版本；未执行程序")
            });
        }
        #[cfg(not(windows))]
        return Err("只能从 Windows 当前用户的包注册读取版本；未执行程序".into());
    }
    let target_app = app.clone();
    let exe = guard
        .scope(super::run_blocking(move || {
            resolve_probe_target(&target_app)
        }))
        .await??;
    guard.lock_path(&exe)?;
    // Keep the lease through process termination even when the caller goes away.
    let process_guard = guard.clone();
    let version = tokio::spawn(async move {
        let _lease = process_guard;
        probe_exe_version(&exe, PROBE_TIMEOUT).await
    })
    .await
    .map_err(|e| e.to_string())??;
    guard.invalidate()?;
    let mut updated = app.clone();
    updated.version = version.clone();
    updated.version_source = VersionSource::Probed;
    let db = state.db()?;
    let saved = db.in_write_scope(|| {
        if db.installation_revision(app_id)? != revision
            || db.get_installed_app(app_id)?.as_ref() != Some(&app)
        {
            return Ok(false);
        }
        db.save_installed_app(&updated)?;
        super::managed::rebase_cached_update(&db, &updated.app_id, &version);
        Ok(true)
    })?;
    if !saved {
        return Err("应用安装状态已变更，请重试".into());
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_app() -> InstalledApp {
        InstalledApp {
            app_id: "o/r".into(),
            app_name: "r".into(),
            version: String::new(),
            version_source: VersionSource::Manual,
            installed_at: 0,
            install_method: "system_import".into(),
            install_scope: None,
            install_path: String::new(),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        }
    }

    #[test]
    fn parses_common_version_outputs() {
        let cases = [
            ("cargo 1.78.0 (54d8815d0 2024-03-26)", "1.78.0"),
            ("git version 2.43.0.windows.1", "2.43.0"),
            ("Python 3.12.1", "3.12.1"),
            ("v20.11.0", "20.11.0"),
            ("ffmpeg version 6.1.1-full_build-www.gyan.dev", "6.1.1"),
            ("tool 1.2.3-beta.1+build5", "1.2.3-beta.1"),
            ("tool 2.0.0-rc2", "2.0.0-rc2"),
            ("(1.2.3)", "1.2.3"),
            ("7-Zip 24.08 (x64) : Copyright", "24.08"),
            ("app 1.2.3.4", "1.2.3.4"),
            ("usage: foo [options]\nfoo 4.5.6", "4.5.6"),
        ];
        for (text, want) in cases {
            assert_eq!(parse_version_output(text).as_deref(), Some(want), "{text}");
        }
    }

    #[test]
    fn ignores_text_without_a_dotted_version() {
        for text in [
            "",
            "usage: foo --help",
            "build 20240101",
            "error: unknown option",
            "abc1.2.3",
            "x.1.2",
        ] {
            assert_eq!(parse_version_output(text), None, "{text}");
        }
    }

    #[test]
    fn only_plain_binaries_are_probeable() {
        if cfg!(target_os = "windows") {
            assert!(is_probeable_binary(Path::new(r"C:\a\tool.exe")));
            assert!(is_probeable_binary(Path::new(r"C:\a\TOOL.EXE")));
            assert!(!is_probeable_binary(Path::new(r"C:\a\tool.cmd")));
            assert!(!is_probeable_binary(Path::new(r"C:\a\tool.lnk")));
        } else {
            assert!(is_probeable_binary(Path::new("/opt/a/tool")));
            assert!(is_probeable_binary(Path::new("/opt/a/tool.AppImage")));
            assert!(!is_probeable_binary(Path::new(
                "/usr/share/applications/a.desktop"
            )));
            assert!(!is_probeable_binary(Path::new("/Applications/A.app")));
        }
    }

    #[test]
    fn node_pm_apps_and_missing_paths_are_rejected() {
        let mut app = sample_app();
        app.install_method = "npm".into();
        assert!(resolve_probe_target(&app)
            .unwrap_err()
            .contains("package.json"));

        app.install_method = "system_import".into();
        app.install_path = String::new();
        assert!(resolve_probe_target(&app).unwrap_err().contains("没有记录"));

        app.install_path = std::env::temp_dir()
            .join("yezi-probe-missing-path")
            .to_string_lossy()
            .into_owned();
        assert!(resolve_probe_target(&app).unwrap_err().contains("不存在"));
    }

    #[test]
    fn installer_like_targets_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let installer = tmp.path().join("foo-setup.exe");
        std::fs::write(&installer, b"x").unwrap();
        let mut app = sample_app();
        app.install_method = "system_import".into();
        app.install_path = installer.to_string_lossy().into_owned();
        let err = resolve_probe_target(&app).unwrap_err();
        // Windows 上因 -setup.exe 命中安装包守卫；其他平台因扩展名不被允许而在更早处拒绝或同样命中守卫。
        assert!(err.contains("安装包") || err.contains("不支持"), "{err}");
    }

    /// 取一个必定存在、支持 `--version` 的程序：测试进程自己的 `cargo`。
    fn cargo_exe() -> Option<PathBuf> {
        std::env::var_os("CARGO")
            .map(PathBuf::from)
            .filter(|p| p.is_file())
    }

    #[tokio::test]
    async fn probes_a_real_executable() {
        let Some(cargo) = cargo_exe() else { return };
        let version = probe_exe_version(&cargo, Duration::from_secs(30))
            .await
            .expect("cargo --version must yield a version");
        assert!(version.split('.').count() >= 2, "{version}");
    }

    #[tokio::test]
    async fn output_is_capped_and_timeout_terminates_the_process() {
        let (bin, noisy, slow): (&str, Vec<&str>, Vec<&str>) = if cfg!(target_os = "windows") {
            (
                "powershell.exe",
                vec![
                    "-NoProfile",
                    "-Command",
                    "1..200000 | % { [Console]::Out.WriteLine('1.2.3 line ' + $_) }",
                ],
                vec!["-NoProfile", "-Command", "Start-Sleep -Seconds 30"],
            )
        } else {
            (
                "sh",
                vec![
                    "-c",
                    "i=0; while [ $i -lt 200000 ]; do echo \"1.2.3 line $i\"; i=$((i+1)); done",
                ],
                vec!["-c", "sleep 30"],
            )
        };

        // 输出远超上限：只保留上限内的内容，且开头的版本号仍可解析；读满后程序会因管道阻塞，靠超时终止。
        let noisy_out = run_capture(Path::new(bin), &noisy, Duration::from_secs(3))
            .await
            .expect("noisy command returns capped output");
        assert!(
            noisy_out.text.len() as u64 <= MAX_OUTPUT_BYTES * 2 + 2,
            "{}",
            noisy_out.text.len()
        );
        assert_eq!(
            parse_version_output(&noisy_out.text).as_deref(),
            Some("1.2.3")
        );

        let started = std::time::Instant::now();
        let slow_out = run_capture(Path::new(bin), &slow, Duration::from_secs(1))
            .await
            .expect("slow command is spawned");
        assert!(slow_out.timed_out);
        assert_eq!(parse_version_output(&slow_out.text), None);
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    /// 在 `target/debug/deps` 下建临时目录，避开系统的 `Temp` 路径段以免被临时目录守卫误判。
    fn non_temp_test_dir(prefix: &str) -> tempfile::TempDir {
        let base = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(base)
            .unwrap()
    }

    #[test]
    fn rejects_ipv4_urls_ports_and_oids_while_keeping_real_versions() {
        for text in [
            "192.168.1.20",
            "Listening on http://192.168.1.20:1068",
            "bind 127.0.0.1:8080",
            "server 0.0.0.0:3000",
            "connect 10.0.0.1:443",
            "dns 8.8.8.8:53",
            "subnet 10.0.0.0/24",
            "gateway 172.16.0.1",
            "mask 255.255.255.0",
            "link-local 169.254.10.20",
            "oid 1.2.3.4.5",
        ] {
            assert_eq!(parse_version_output(text), None, "{text}");
        }

        assert_eq!(
            parse_version_output("listening http://192.168.1.20:1068\nMacast 0.7.0").as_deref(),
            Some("0.7.0")
        );
        assert_eq!(
            parse_version_output("host 192.168.1.20 version 2.1.0").as_deref(),
            Some("2.1.0")
        );
        assert_eq!(
            parse_version_output("app 1.2.3.4").as_deref(),
            Some("1.2.3.4")
        );
        assert_eq!(
            parse_version_output("app 1.2.3:2026-01-01").as_deref(),
            Some("1.2.3")
        );
        assert_eq!(
            parse_version_output("tag v192.168.1.20").as_deref(),
            Some("192.168.1.20")
        );
    }

    #[test]
    fn known_version_apps_are_rejected_unless_probed_or_manual() {
        let dir = non_temp_test_dir(".probe_known_ver_");
        let exe = dir.path().join("tool.exe");
        std::fs::write(&exe, b"x").unwrap();
        let mut app = sample_app();
        app.version = "1.2.3".into();
        app.version_source = VersionSource::Auto;
        app.install_path = exe.to_string_lossy().into_owned();
        let err = resolve_probe_target(&app).unwrap_err();
        assert!(err.contains("已有版本号"), "{err}");

        app.version_source = VersionSource::Probed;
        assert_eq!(resolve_probe_target(&app).unwrap(), exe);

        app.version_source = VersionSource::Manual;
        assert_eq!(resolve_probe_target(&app).unwrap(), exe);
    }

    #[test]
    fn app_bundle_directories_are_rejected() {
        let dir = non_temp_test_dir(".probe_app_bundle_");
        let bundle = dir.path().join("Foo.app");
        let macos = bundle.join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(macos.join("Foo"), b"x").unwrap();

        let mut app = sample_app();
        app.app_name = "Foo".into();
        app.install_path = bundle.to_string_lossy().into_owned();
        let err = resolve_probe_target(&app).unwrap_err();
        assert!(err.contains("不支持"), "{err}");
    }

    #[test]
    fn directory_target_stays_within_recorded_dir() {
        let dir = non_temp_test_dir(".probe_in_dir_");
        // 扫描器的候选名在所有平台都含 `<name>.exe`，裸名候选仅 Linux 才有。
        let exe_path = dir.path().join("mytool.exe");
        std::fs::write(&exe_path, b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let mut app = sample_app();
        app.app_name = "mytool".into();
        app.install_path = dir.path().to_string_lossy().into_owned();
        assert_eq!(resolve_probe_target(&app).unwrap(), exe_path);

        // 空目录不能兜底逃逸到系统 PATH / ProgramFiles / 快捷方式。
        let empty = non_temp_test_dir(".probe_empty_dir_");
        app.app_name = if cfg!(target_os = "windows") {
            "powershell".into()
        } else {
            "sh".into()
        };
        app.install_path = empty.path().to_string_lossy().into_owned();
        let err = resolve_probe_target(&app).unwrap_err();
        assert!(err.contains("找不到"), "{err}");
    }

    #[test]
    fn temp_directory_is_refused_as_installer_path() {
        let base = non_temp_test_dir(".probe_temp_guard_");
        let temp_sub = base.path().join("temp").join("app");
        std::fs::create_dir_all(&temp_sub).unwrap();
        std::fs::write(temp_sub.join("mytool.exe"), b"x").unwrap();

        let mut app = sample_app();
        app.app_name = "mytool".into();
        app.install_path = temp_sub.to_string_lossy().into_owned();
        let err = resolve_probe_target(&app).unwrap_err();
        assert!(err.contains("安装包"), "{err}");
    }

    #[tokio::test]
    async fn finish_read_keeps_buffered_bytes_when_pipe_stays_open() {
        use tokio::io::AsyncWriteExt;

        let (mut writer, reader) = tokio::io::duplex(256);
        writer.write_all(b"tool 9.8.7\n").await.unwrap();
        writer.flush().await.unwrap();

        let buf = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn(read_capped(Some(reader), Arc::clone(&buf)));
        tokio::time::sleep(Duration::from_millis(20)).await;

        let collected = finish_read(task, buf, Duration::from_millis(50)).await;
        drop(writer);

        let text = String::from_utf8_lossy(&collected);
        assert_eq!(parse_version_output(&text).as_deref(), Some("9.8.7"));
    }
}
