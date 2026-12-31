#[cfg(any(target_os = "android", test))]
mod device;
#[cfg(any(target_os = "android", test))]
mod session;

#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn run() {
    use tauri::{Manager, RunEvent};

    tauri::Builder::default()
        .manage(session::Session::default())
        .plugin(device::bridge())
        .invoke_handler(tauri::generate_handler![
            session::get_startup_snapshot,
            session::refresh_catalog,
            device::device_info,
        ])
        .build(tauri::generate_context!())
        .expect("Android shell")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<session::Session>().shutdown());
            }
        });
}
