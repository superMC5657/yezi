pub use yezi_model::homepage::validate_external_http_url;

/// 拉起外部默认浏览器打开安全链接（http/https）。
pub fn open_external_url(url: &str) -> Result<bool, String> {
    let clean = validate_external_http_url(url)?;
    let clean = clean.as_str();

    #[cfg(target_os = "windows")]
    {
        use std::ptr::null;
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

        let url: Vec<u16> = clean.encode_utf16().chain([0]).collect();
        // SAFETY: URL 已校验且以 NUL 结尾，缓冲区在调用期间有效；其余可选参数留空。
        let status = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                windows_sys::w!("open"),
                url.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        } as isize;
        if status <= 32 {
            return Err(format!("无法调起系统默认浏览器 (ShellExecuteW: {status})"));
        }
        Ok(true)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        run_opener(std::process::Command::new(opener).arg(clean))
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("当前操作系统不支持调起外部浏览器".to_string())
    }
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn run_opener(command: &mut std::process::Command) -> Result<bool, String> {
    let status = command
        .status()
        .map_err(|e| format!("无法调起系统默认浏览器: {e}"))?;
    if !status.success() {
        return Err(format!("系统浏览器启动命令失败 ({status})"));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn opener_checks_exit_status_even_when_process_started() {
        // 测试程序的参数解析可跨平台提供成功和非零退出，不打开真实浏览器。
        let run = |arg: &str| {
            run_opener(
                Command::new(std::env::current_exe().unwrap())
                    .arg(arg)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null()),
            )
        };
        assert_eq!(run("--list"), Ok(true));
        assert!(run("--invalid-opener-argument").is_err());
    }
}
