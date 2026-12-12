//! 桌面端开机自启动注册表同步（Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`）。
//! 注册表值名取 [`ReleaseChannel::product_name`]（`stable` -> `YeZi`，`preview` -> `YeZi Preview`），
//! 与 NSIS 产品名 / 卸载键对齐，使两个通道的自启项互不覆盖。

use yezi_model::ReleaseChannel;

/// 按指定发布通道同步 Windows 开机自启动注册表项。
#[cfg(target_os = "windows")]
pub fn sync_launch_on_startup_for_channel(enabled: bool, channel: ReleaseChannel) {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;

    let value_name = channel.product_name();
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
pub fn sync_launch_on_startup_for_channel(_enabled: bool, _channel: ReleaseChannel) {}
