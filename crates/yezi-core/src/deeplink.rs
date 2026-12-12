//! 深链协议重导出（纯解析/构建归口 `yezi-model::deeplink`）及桌面端协议注册。

pub use yezi_model::deeplink::*;

#[cfg(target_os = "windows")]
pub fn register_windows_protocol() -> Result<bool, String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let path = std::path::Path::new("Software")
        .join("Classes")
        .join("yezi");

    let (key, _) = hkcu
        .create_subkey_with_flags(&path, KEY_ALL_ACCESS)
        .map_err(|e| format!("无法创建注册表项: {}", e))?;

    key.set_value("", &"URL:YeZi Protocol")
        .map_err(|e| format!("设置默认值失败: {}", e))?;
    key.set_value("URL Protocol", &"")
        .map_err(|e| format!("设置 URL Protocol 失败: {}", e))?;

    let exe_path =
        std::env::current_exe().map_err(|e| format!("获取当前可执行文件路径失败: {}", e))?;
    let cmd_str = format!("\"{}\" \"%1\"", exe_path.to_string_lossy());

    let (shell_cmd, _) = key
        .create_subkey_with_flags("shell\\open\\command", KEY_ALL_ACCESS)
        .map_err(|e| format!("无法创建 command 项: {}", e))?;

    shell_cmd
        .set_value("", &cmd_str)
        .map_err(|e| format!("设置命令失败: {}", e))?;

    Ok(true)
}

#[cfg(not(target_os = "windows"))]
pub fn register_windows_protocol() -> Result<bool, String> {
    Ok(false)
}
