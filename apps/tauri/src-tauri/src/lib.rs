//! YeZi Tauri 桌面薄壳入口：仅负责 Tauri 应用引导、窗口生命周期、事件桥接与薄 IPC 命令转发；
//! 全部领域逻辑、数据库与网络访问均收口于 `yezi-core`（见 ADR-0037）。

pub mod commands;
mod event_bridge;
mod icon_codec;
mod window_size;
pub mod z_log;

use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
use yezi_core::ReleaseChannel;

/// Tauri 壳固定运行于 `stable` 通道（数据目录 `com.yezi.app`、注册 `yezi://`、`latest.json` 更新清单）。
const TAURI_CHANNEL: ReleaseChannel = ReleaseChannel::Stable;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = yezi_core::config::set_process_channel(TAURI_CHANNEL);
    z_log::install_panic_hook();

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("yezi-asset", icon_codec::handle_asset_protocol)
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(window_size::on_window_event)
        .setup(move |app| {
            use tauri::Manager;

            let mut opts = BootstrapOptions::new(tauri::async_runtime::handle().inner().clone())
                .with_channel(TAURI_CHANNEL);
            // Tauri 壳通过 `tauri-plugin-log` 接管全局日志与 WebView 转发，
            // 先由 `yezi_core::runtime::prepare_logging_dir` 完成目录迁移与旧日志清理并挂载插件，再启动 `CoreRuntime::bootstrap`。
            opts.init_logger = false;
            #[cfg(mobile)]
            {
                if let Ok(config_dir) = app.path().app_config_dir() {
                    opts.data_dir = Some(config_dir);
                }
                if let Ok(cache_dir) = app.path().app_cache_dir() {
                    opts.cache_dir = Some(cache_dir);
                }
            }

            let log_dir = yezi_core::runtime::prepare_logging_dir(&opts);
            app.handle().plugin(z_log::init_in(log_dir))?;

            let runtime =
                CoreRuntime::bootstrap(opts).map_err(|e| std::io::Error::other(e.to_string()))?;

            app.manage(std::sync::Arc::new(icon_codec::AssetRoots::new(
                runtime.paths.data_dir.clone(),
                runtime.paths.cache_dir.clone(),
            )));
            window_size::apply_startup_size(app, &runtime);
            event_bridge::spawn(app.handle().clone(), std::sync::Arc::clone(&runtime));
            app.manage(runtime);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::search_apps,
            commands::get_launchpad_feed,
            commands::sync_launchpad_discussions,
            commands::get_launchpad_discussion,
            commands::add_launchpad_comment,
            commands::toggle_launchpad_upvote,
            commands::toggle_launchpad_comment_upvote,
            commands::toggle_launchpad_reaction,
            commands::build_launchpad_issue_url,
            commands::preflight_launchpad_submission,
            commands::get_featured_page,
            commands::get_affinity_profile_summary,
            commands::save_interest_seeds,
            commands::dismiss_featured,
            commands::clear_feed_feedback,
            commands::search_apps_online,
            commands::enrich_trend_repos,
            commands::get_category_apps,
            commands::get_latest_catalog_apps,
            commands::get_app_details,
            commands::get_similar_apps,
            commands::build_collection_deeplink,
            commands::resolve_collection_apps,
            commands::get_platforms_lite,
            commands::get_platforms_lite_batch,
            commands::get_startup_snapshot,
            commands::get_startup_catalog_sync_token,
            commands::acknowledge_startup_catalog_sync,
            commands::cached_card_actions,
            commands::get_cached_app_details_batch,
            commands::get_confirmed_icons_batch,
            commands::get_readme_variants,
            commands::fetch_or_cache_asset_url,
            commands::installed_inventory_json,
            commands::get_installed_apps,
            commands::install_app,
            commands::download_asset,
            commands::download_progress_snapshot,
            commands::cancel_download,
            commands::show_file_in_folder,
            commands::open_folder,
            commands::uninstall_app,
            commands::clean_leftovers,
            commands::open_leftover_directory,
            commands::uninstall_history_page,
            commands::rescan_leftovers,
            commands::revoke_review,
            commands::preview_file_consent,
            commands::preview_action,
            commands::apply_action,
            commands::tool_options,
            commands::launch_terminal,
            commands::preview_single_file,
            commands::unmanage_app,
            commands::check_for_updates,
            commands::client_update_check,
            commands::client_update_download,
            commands::client_update_cancel,
            commands::client_update_restart,
            commands::get_cached_updates,
            commands::switch_mirror,
            commands::get_runtime_config,
            commands::get_settings,
            commands::list_host_quotas,
            commands::ui_prefs_get,
            commands::ui_prefs_set,
            commands::save_setting,
            commands::get_favorites,
            commands::get_favorite_entries,
            commands::add_favorite,
            commands::toggle_favorite,
            commands::test_proxy,
            commands::get_trend_board,
            commands::scan_and_match_local_apps,
            commands::import_matched_apps,
            commands::list_custom_scan_dirs,
            commands::save_custom_scan_dirs,
            commands::launch_app,
            commands::probe_app_version,
            commands::set_app_version,
            commands::get_update_rules,
            commands::set_app_skip_version,
            commands::set_app_frozen,
            commands::set_app_hidden,
            commands::get_developer_profile,
            commands::list_github_starred,
            commands::get_starred_feed_cache,
            commands::save_starred_feed_cache,
            commands::get_repo_cards_batch,
            commands::get_search_list_cache,
            commands::save_search_list_cache,
            commands::sync_affinity_signals,
            commands::record_search_query,
            commands::get_search_history,
            commands::clear_search_history,
            commands::remove_search_query,
            commands::record_app_view,
            commands::get_recently_viewed_apps,
            commands::handle_deep_link,
            commands::get_cli_deep_link,
            commands::sync_catalog,
            commands::consume_startup_catalog_synced,
            commands::list_custom_apps,
            commands::move_in_to_draft,
            commands::save_custom_app,
            commands::delete_custom_app,
            commands::collect_local_app,
            commands::revert_collected_to_draft,
            commands::withdraw_submitted,
            commands::mark_submitted,
            commands::get_custom_app_pr_url,
            commands::get_custom_app_pr_payload,
            commands::get_license_allowlist,
            commands::validate_custom_draft,
            commands::select_folder,
            commands::get_or_fetch_icon,
            commands::cycle_app_icon,
            commands::restore_or_fetch_icon_cycle,
            commands::open_url,
            commands::watch_app,
            commands::unwatch_app,
            commands::get_watched_apps,
            commands::get_watch_notifications,
            commands::check_watched_updates,
            commands::dismiss_watch_notification,
            commands::get_dismissed_watch_notifications,
            commands::restore_watch_notification,
            commands::oauth_device_start,
            commands::oauth_device_poll,
            commands::get_oauth_user,
            commands::oauth_logout,
            commands::repository_star,
            commands::star_app,
            commands::unstar_app,
            commands::fetch_starred_status,
            commands::check_github_following,
            commands::follow_github_user,
            commands::unfollow_github_user,
            commands::import_user_data,
            commands::export_backup_file,
            commands::export_backup_to,
            z_log::zlog_get_dir,
            z_log::zlog_export_bundle
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                use tauri::Manager;
                if let Some(rt) = app.try_state::<std::sync::Arc<CoreRuntime>>() {
                    if let Err(error) = rt.settings().flush_window_size() {
                        log::warn!(target: "app", "flush window size failed: {error}");
                    }
                }
            }
        });
}
