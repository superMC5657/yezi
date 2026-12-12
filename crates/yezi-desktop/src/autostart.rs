//! 桌面端开机自启动注册表同步（Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`）。
//! 按发布通道使用独立注册表值名（`stable` -> `YeZi`，`preview` -> `YeZi Preview`），与 NSIS 卸载键对齐。

/// 返回通道对应的 Windows Run 注册表值名。
pub fn autostart_registry_value_name(channel: &str) -> &'static str {
    if channel.trim().eq_ignore_ascii_case("preview") {
        "YeZi Preview"
    } else {
        "YeZi"
    }
}

/// 按指定发布通道同步 Windows 开机自启动注册表项。
#[cfg(target_os = "windows")]
pub fn sync_launch_on_startup_for_channel(enabled: bool, channel: &str) {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;

    let value_name = autostart_registry_value_name(channel);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run_path = std::path::Path::new("Software")
        .join("Microsoft")
        .join("Windows")
        .join("CurrentVersion")
        .join("Run");

    match hkcu.create_subkey_with_flags(&run_path, KEY_ALL_ACCESS) {
        Ok((key, _)) => {
            if enabled {
                match std::env::current_exe() {
                    Ok(exe_path) => {
                        let cmd = format!("\"{}\"", exe_path.to_string_lossy());
                        if let Err(err) = key.set_value(value_name, &cmd) {
                            log::warn!(target: "app", "autostart set_value failed name={value_name} err={err}");
                        }
                    }
                    Err(err) => {
                        log::warn!(target: "app", "autostart resolve current_exe failed err={err}");
                    }
                }
            } else if let Err(err) = key.delete_value(value_name) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    log::warn!(target: "app", "autostart delete_value failed name={value_name} err={err}");
                }
            }
        }
        Err(err) => {
            log::warn!(target: "app", "autostart open Run key failed err={err}");
        }
    }
}

/// 按指定发布通道同步开机自启动（非 Windows 平台空实现）。
#[cfg(not(target_os = "windows"))]
pub fn sync_launch_on_startup_for_channel(_enabled: bool, _channel: &str) {}

/// 按当前进程生效通道同步开机自启动。
pub fn sync_launch_on_startup(enabled: bool) {
    let channel = yezi_net::config::active_process_app_config().channel;
    sync_launch_on_startup_for_channel(enabled, &channel);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_registry_value_name_isolates_preview_from_stable() {
        assert_eq!(autostart_registry_value_name("stable"), "YeZi");
        assert_eq!(autostart_registry_value_name("preview"), "YeZi Preview");
        assert_eq!(autostart_registry_value_name(" PREVIEW "), "YeZi Preview");
    }
}
