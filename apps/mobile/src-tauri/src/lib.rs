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
            session::browse::browse_home,
            session::discover::browse_apps,
            session::discover::browse_categories,
            session::discover::search_history,
            session::discover::search_online,
            session::discover::trend_board,
            session::discover::trend_cards,
            session::discover::app_platforms,
            session::browse::favorite_apps,
            session::browse::toggle_favorite,
            session::browse::browse_detail,
            session::browse::catalog_icon,
            session::downloads::apk_downloads,
            session::downloads::start_apk_download,
            session::downloads::cancel_apk_download,
            session::installs::apk_installs,
            session::installs::install_apk,
            session::installs::install_permission,
            session::installs::install_settings,
            session::installs::preview_apk_install,
            session::installs::preview_apk_link,
            session::installs::manage_apk,
            session::installs::check_apk_updates,
            session::appearance::save_appearance,
            session::appearance::settings_anchor,
            session::appearance::apply_theme,
            session::network::network_settings,
            session::network::switch_mirror,
            session::network::test_proxy,
            session::sources::catalog_sources,
            session::sources::save_catalog_sources,
            session::sources::pick_catalog_document,
            session::sources::acknowledge_catalog,
            session::account::mobile_account,
            session::account::account_action,
        ])
        .build(tauri::generate_context!())
        .expect("Android shell")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<session::Session>().shutdown());
            }
        });
}
