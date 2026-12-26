// 防止在 Windows Release 模式下弹出额外的控制台窗口，切勿删除！！
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    if let Some(code) = yezi_core::services::system::protocol_maintenance(yezi_lib::TAURI_CHANNEL) {
        return code;
    }
    yezi_lib::z_log::install_panic_hook();
    yezi_lib::run();
    std::process::ExitCode::SUCCESS
}
