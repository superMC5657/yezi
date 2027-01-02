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
            session::browse::app_actions,
            session::browse::catalog_icon,
            session::project::similar_apps,
            session::project::recent_views,
            session::project::confirmed_icons,
            session::project::icon_source,
            session::project::readme_page,
            session::project::prepare_readme,
            session::project::readme_image,
            session::project::hand_off,
            session::exports::file_exports,
            session::exports::start_file_export,
            session::exports::cancel_file_export,
            session::exports::stop_saving_export,
            session::exports::save_file_export,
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
