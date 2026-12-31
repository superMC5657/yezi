use crate::models::DeepLinkAction;

#[cfg(any(windows, test))]
fn protocol_action(
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Option<crate::deeplink::ProtocolAction> {
    use crate::deeplink::ProtocolAction;
    let flag = args.next()?;
    if args.next().is_some() {
        return None;
    }
    match flag.to_str()? {
        "--yezi-protocol-install" => Some(ProtocolAction::Register),
        "--yezi-protocol-uninstall" => Some(ProtocolAction::Uninstall),
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn maintenance_target(
    channel: crate::ReleaseChannel,
    action: crate::deeplink::ProtocolAction,
    data_dir: Option<&std::ffi::OsStr>,
) -> Option<(crate::ReleaseChannel, crate::deeplink::ProtocolAction)> {
    crate::runtime::env_data_dir(data_dir)
        .is_none()
        .then_some((channel, action))
}

/// NSIS 专用入口。只接受单个固定参数，通道和可执行文件均由本进程决定。
/// 在单实例转发和打开数据库前返回，普通深链仍走原有 CLI 路由。
#[cfg(windows)]
pub fn protocol_maintenance(channel: crate::ReleaseChannel) -> Option<std::process::ExitCode> {
    use std::process::ExitCode;
    let action = protocol_action(std::env::args_os().skip(1))?;
    if cfg!(any(
        test,
        debug_assertions,
        feature = "test-isolated-config"
    )) {
        return Some(ExitCode::SUCCESS);
    }
    let env = std::env::var_os("YEZI_DATA_DIR");
    let Some((channel, action)) = maintenance_target(channel, action, env.as_deref()) else {
        return Some(ExitCode::SUCCESS);
    };
    Some(
        match crate::deeplink::sync_windows_protocol(channel, action) {
            Ok(_) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        },
    )
}

pub fn handle_deep_link(url: String) -> crate::AppResult<DeepLinkAction> {
    crate::deeplink::DeepLinkParser::parse(&url).ok_or_else(|| {
        // 失败 warn：只记首行短原因，不记完整 query / token。
        let mut ev = crate::z_log::WideEvent::new("app", "deeplink parse failed");
        ev.field("reason", crate::log_support::short_reason(&url));
        ev.warn();
        crate::AppError::new(format!("无法识别的 YeZi 深度链接: {}", url))
    })
}

fn find_cli_deep_link_in_args<I, S>(args: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().skip(1).find_map(|arg| {
        let s = arg.as_ref();
        s.get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("yezi://"))
            .then(|| s.to_string())
    })
}

/// 一次性消费的 CLI 深链槽：`take()` 后置空，保证冷启动深链只派发一次。
pub(crate) struct CliDeepLinkSlot(std::sync::Mutex<Option<String>>);

impl CliDeepLinkSlot {
    pub(crate) fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self(std::sync::Mutex::new(find_cli_deep_link_in_args(args)))
    }

    pub(crate) fn take(&self) -> Option<String> {
        self.0.lock().ok().and_then(|mut guard| guard.take())
    }
}

/// 启动参数 `argv` 本身是进程级资源，故默认槽按进程懒初始化；
/// 消费语义由 [`CliDeepLinkSlot`] 承载，测试各自构造实例互不干扰。
static PROCESS_CLI_DEEP_LINK: std::sync::OnceLock<CliDeepLinkSlot> = std::sync::OnceLock::new();

pub fn get_cli_deep_link() -> Option<String> {
    PROCESS_CLI_DEEP_LINK
        .get_or_init(|| CliDeepLinkSlot::from_args(std::env::args()))
        .take()
}

pub use yezi_desktop::browser::{open_external_url, validate_external_http_url};

#[cfg(any(windows, test))]
pub(crate) use crate::installer::paths::is_windows_network_path;

/// 在系统文件管理器中打开路径或高亮文件。
pub fn open_desktop_path(path: &std::path::Path, select_file: bool) -> Result<bool, String> {
    // 网络路径必须先于 `exists()` 拒绝：探测本身即会发起 SMB 连接。
    #[cfg(target_os = "windows")]
    if is_windows_network_path(&path.to_string_lossy()) {
        return Err(format!("拒绝打开网络路径: {}", path.to_string_lossy()));
    }
    if !path.exists() {
        return Err(format!("路径不存在: {}", path.to_string_lossy()));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        if select_file && path.is_file() {
            std::process::Command::new("explorer")
                .arg("/select,")
                .arg(path)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("无法打开文件所在目录: {}", e))?;
        } else {
            let dir = if path.is_file() {
                path.parent().unwrap_or(path)
            } else {
                path
            };
            std::process::Command::new("explorer")
                .arg(dir)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("无法打开目录: {}", e))?;
        }
        Ok(true)
    }
    #[cfg(target_os = "macos")]
    {
        if select_file {
            std::process::Command::new("open")
                .arg("-R")
                .arg(path)
                .spawn()
                .map_err(|e| format!("无法在访达中定位文件: {}", e))?;
        } else {
            let dir = if path.is_file() {
                path.parent().unwrap_or(path)
            } else {
                path
            };
            std::process::Command::new("open")
                .arg(dir)
                .spawn()
                .map_err(|e| format!("无法打开目录: {}", e))?;
        }
        Ok(true)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = select_file;
        let dir = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("无法打开目录: {}", e))?;
        Ok(true)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (path, select_file);
        Err("当前操作系统不支持打开本地目录".to_string())
    }
}

pub fn open_url(url: String) -> crate::AppResult<bool> {
    Ok(open_external_url(&url)?)
}

/// Windows removes app packages (MSIX/AppX) itself: open Settings > Apps.
pub fn open_installed_apps_settings() -> crate::AppResult<bool> {
    #[cfg(target_os = "windows")]
    {
        crate::installer::platform::windows::open_installed_apps_settings()?;
        Ok(true)
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("仅 Windows 提供系统应用设置入口".to_string().into())
    }
}

#[cfg(test)]
mod tests {
    use yezi_desktop::browser::validate_external_http_url as validate;

    #[test]
    fn protocol_maintenance_respects_isolated_data_for_both_channels() {
        use crate::deeplink::ProtocolAction::{Register, Uninstall};
        use crate::ReleaseChannel::{Preview, Stable};
        use std::ffi::OsStr;

        for channel in [Stable, Preview] {
            for action in [Register, Uninstall] {
                for env in [None, Some(OsStr::new("")), Some(OsStr::new("  "))] {
                    assert_eq!(
                        super::maintenance_target(channel, action, env),
                        Some((channel, action))
                    );
                }
                assert_eq!(
                    super::maintenance_target(channel, action, Some(OsStr::new(" sandbox "))),
                    None
                );
            }
        }
    }

    #[test]
    fn protocol_registration_requires_one_exact_maintenance_argument() {
        use crate::deeplink::ProtocolAction::*;
        let parse =
            |args: &[&str]| super::protocol_action(args.iter().map(std::ffi::OsString::from));
        assert_eq!(parse(&["--yezi-protocol-install"]), Some(Register));
        assert_eq!(parse(&["--yezi-protocol-uninstall"]), Some(Uninstall));
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&["yezi://app/acme/tool"]), None);
        assert_eq!(
            parse(&["--yezi-protocol-uninstall", "yezi://app/acme/tool"]),
            None
        );
        assert_eq!(
            parse(&["yezi://view/installed", "--yezi-protocol-install"]),
            None
        );
    }

    #[test]
    fn network_paths_are_detected() {
        use super::is_windows_network_path as net;
        for p in [
            r"\\server\share\file.txt",
            "//server/share",
            r"\\?\UNC\server\share",
            r"\\.\pipe\x",
            r"\\?\GLOBALROOT\Device",
        ] {
            assert!(net(p), "{p:?} must be treated as network path");
        }
        for p in [
            r"C:\Users\me\Downloads",
            r"\\?\C:\Users\me",
            r"relative\dir",
            "/usr/local",
            "",
        ] {
            assert!(!net(p), "{p:?} is a local path");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn open_desktop_path_rejects_unc_before_probing() {
        let err =
            super::open_desktop_path(std::path::Path::new(r"\\127.0.0.1\c$"), false).unwrap_err();
        assert!(err.contains("网络路径"), "{err}");
    }

    #[test]
    fn test_validate_external_http_url_accepts_case_variant_http_schemes() {
        assert_eq!(
            validate("HTTPS://example.com/path").as_deref(),
            Ok("https://example.com/path")
        );
        assert_eq!(
            validate("  http://example.com ").as_deref(),
            Ok("http://example.com")
        );
    }

    #[test]
    fn test_validate_external_http_url_rejects_non_web_inputs() {
        assert!(validate("https://github.com/login/device\0extra").is_err());
        for bad in [
            "",
            "   ",
            "ftp://files.example.com",
            "javascript:alert(1)",
            "file:///C:/test",
            "yezi://app/o/r",
            "https://user:pass@example.com",
            "https://example.com/a b",
            "https://",
        ] {
            assert!(validate(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn cli_deep_link_parses_case_insensitively_and_consumes_once() {
        let found = super::find_cli_deep_link_in_args(["yezi.exe", "--flag", "YEZI://app/o/r"]);
        assert_eq!(found.as_deref(), Some("YEZI://app/o/r"));
        assert_eq!(
            super::find_cli_deep_link_in_args(["yezi.exe", "https://example.com"]),
            None
        );

        let slot = super::CliDeepLinkSlot::from_args(["yezi.exe", "YEZI://app/o/r"]);
        let other = super::CliDeepLinkSlot::from_args(["yezi.exe", "yezi://app/x/y"]);
        assert_eq!(slot.take().as_deref(), Some("YEZI://app/o/r"));
        assert_eq!(slot.take(), None);
        // 独立实例互不共享消费状态。
        assert_eq!(other.take().as_deref(), Some("yezi://app/x/y"));
    }
}
