//! YeZi Tauri 桌面薄壳入口：仅负责 Tauri 应用引导、窗口生命周期、事件桥接与薄 IPC 命令转发；
//! 全部领域逻辑、数据库与网络访问均收口于 `yezi-core`（见 ADR-0037）。

pub mod commands;
mod event_bridge;
mod icon_codec;
mod window_material;
mod window_size;
pub mod z_log;

use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
use yezi_core::ReleaseChannel;

/// Tauri 壳固定运行于 `stable` 通道（数据目录 `com.yezi.app`、注册 `yezi://`、`latest.json` 更新清单）。
pub const TAURI_CHANNEL: ReleaseChannel = ReleaseChannel::Stable;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = yezi_core::config::set_process_channel(TAURI_CHANNEL);
    z_log::install_panic_hook();

    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = if cfg!(target_os = "macos") {
        builder
            .menu(menu_with_close_request)
            .on_menu_event(|app, event| {
                if event.id().as_ref() == QUIT_MENU_ID {
                    request_main_window_close(app);
                }
            })
    } else {
        builder
    };
    builder
        .register_asynchronous_uri_scheme_protocol("yezi-asset", icon_codec::handle_asset_protocol)
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(window_size::on_window_event)
        .setup(move |app| {
            use tauri::Manager;

            let window = window_material::create_main_window(app)?;

            let mut opts = BootstrapOptions::new(tauri::async_runtime::handle().inner().clone())
                .with_channel(TAURI_CHANNEL);
            if !cfg!(debug_assertions) {
                opts.plugin_resources = app
                    .path()
                    .resource_dir()
                    .ok()
                    .map(|root| root.join("plugins"));
            }
            // 外部插件接管全局日志与 WebView 转发。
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

            let mut prepared = CoreRuntime::prepare(opts);
            app.handle()
                .plugin(z_log::init_in(prepared.prepare_logging().to_owned()))?;

            let runtime = CoreRuntime::bootstrap_prepared(prepared)
                .map_err(|e| std::io::Error::other(e.to_string()))?;

            app.manage(std::sync::Arc::new(icon_codec::AssetRoots::new(
                runtime.paths.data_dir.clone(),
                runtime.paths.cache_dir.clone(),
            )));
            window_size::apply_startup_size(&window, &runtime);
            if !event_bridge::spawn(app.handle().clone(), std::sync::Arc::clone(&runtime), ()) {
                log::warn!(target: "app", "event bridge rejected during startup");
            }
            app.manage(runtime);
            window.show()?;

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
            commands::validate_launchpad_invites,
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
            commands::plugin_action,
            commands::plugin_reference,
            commands::plugin_preview,
            commands::get_startup_snapshot,
            commands::get_startup_catalog_sync_token,
            commands::acknowledge_startup_catalog_sync,
            commands::cached_card_actions,
            commands::get_cached_app_details_batch,
            commands::get_confirmed_icons_batch,
            commands::prepare_readme,
            commands::get_readme_variants,
            commands::fetch_or_cache_asset_url,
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
            commands::preview_install_dir,
            commands::unmanage_app,
            commands::has_kept_backups,
            commands::clear_kept_backups,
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
            commands::list_unavailable_links,
            commands::forget_unavailable_link,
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
            commands::draft_from_repo,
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
            commands::open_installed_apps_settings,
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
            commands::export_backup_to,
            z_log::zlog_get_dir,
            z_log::zlog_export_bundle
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run({
            let exit = Arc::new(AtomicU8::new(0));
            move |app, event| on_runtime_exit(app, event, &exit, |app, code| app.exit(code))
        });
}

#[cfg(desktop)]
const QUIT_MENU_ID: &str = "yezi-quit";

#[cfg(desktop)]
fn request_main_window_close<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window(yezi_core::window_size::MAIN_WINDOW_LABEL) {
        match window.close() {
            Ok(()) => return,
            Err(err) => log::warn!("could not request main window close: {err}"),
        }
    }
    app.exit(0);
}

#[cfg(all(test, desktop))]
#[test]
fn menu_quit_requests_window_close_before_exit() {
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use yezi_core::window_size::MAIN_WINDOW_LABEL;
    let app = mock_builder().build(mock_context(noop_assets())).unwrap();
    let mut requested = false;
    app.run(move |app, event| match event {
        tauri::RunEvent::Ready => {
            tauri::WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, tauri::WebviewUrl::default())
                .build()
                .unwrap();
            request_main_window_close(app);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { .. },
            ..
        } if label == MAIN_WINDOW_LABEL => requested = true,
        tauri::RunEvent::ExitRequested { .. } => assert!(requested),
        _ => {}
    });
}

/// The native macOS Quit action calls terminate: directly. Route Cmd+Q through
/// the same bounded settings flush as the main window's close button.
#[cfg(desktop)]
fn menu_with_close_request<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::default(app)?;
    let quit_title = PredefinedMenuItem::quit(app, None)?.text()?;
    let items = menu.items()?;
    if let Some(application) = items.first().and_then(|item| item.as_submenu()) {
        for (index, item) in application.items()?.iter().enumerate() {
            if let Some(native) = item.as_predefined_menuitem() {
                if native.text()? == quit_title {
                    let quit = MenuItem::with_id(
                        app,
                        QUIT_MENU_ID,
                        &quit_title,
                        true,
                        Some("CmdOrCtrl+Q"),
                    )?;
                    application.remove_at(index)?;
                    application.insert(&quit, index)?;
                    break;
                }
            }
        }
    }
    Ok(menu)
}

fn on_runtime_exit<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    event: tauri::RunEvent,
    exit: &Arc<AtomicU8>,
    resume_exit: impl FnOnce(tauri::AppHandle<R>, i32) + Send + 'static,
) {
    use tauri::Manager;
    let Some(core) = app
        .try_state::<Arc<CoreRuntime>>()
        .map(|state| state.inner().clone())
    else {
        return;
    };
    match event {
        tauri::RunEvent::ExitRequested { code, api, .. }
            if code != Some(tauri::RESTART_EXIT_CODE) && exit.load(Ordering::Acquire) != 2 =>
        {
            api.prevent_exit();
            if exit
                .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let app = app.clone();
                let exit = exit.clone();
                tauri::async_runtime::spawn(async move {
                    if !core.finish_shell_shutdown().await {
                        log::warn!(target: "app", "runtime still had background work after the shutdown budget");
                    }
                    drop(core);
                    exit.store(2, Ordering::Release);
                    resume_exit(app, code.unwrap_or(0));
                });
            }
        }
        tauri::RunEvent::Exit if exit.load(Ordering::Acquire) != 2 => {
            // Tauri does not allow vetoing its restart sentinel. At final
            // Exit the event loop no longer services UI, so a bounded drain
            // protects shutdown state without blocking window interactions.
            if !core.finish_after_ui_exit() {
                log::warn!(target: "app", "runtime still had background work after the shutdown budget");
            }
            exit.store(2, Ordering::Release);
        }
        _ => {}
    }
}

#[cfg(test)]
#[test]
fn issue34_tauri_mock_exit_defers_without_rejecting_the_accepted_write() {
    use std::sync::Mutex;
    use std::time::Duration;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    fn run(with_bridge: bool) -> (usize, bool) {
        let data = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tauri::async_runtime::handle().inner().clone());
        opts.data_dir = Some(data.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let mut prepared = CoreRuntime::prepare(opts);
        assert_eq!(prepared.prepare_logging(), data.path().join("logs"));
        let core = CoreRuntime::bootstrap_prepared(prepared).unwrap();
        let (entered, ready) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel();
        let (finished, write_settled) = std::sync::mpsc::channel();
        tauri::async_runtime::spawn({
            let worker_core = core.clone();
            async move {
                let settings = worker_core.settings();
                worker_core
                    .durable_blocking(move || {
                        entered.send(()).unwrap();
                        held.recv_timeout(Duration::from_secs(5)).unwrap();
                        settings.ui_prefs_set("ui.trends.opts", r#"{"board":"weekly"}"#)
                    })
                    .await
                    .unwrap();
                drop(worker_core);
                finished.send(()).unwrap();
            }
        });
        ready.recv_timeout(Duration::from_secs(3)).unwrap();
        let app = mock_builder()
            .manage(core.clone())
            .build(mock_context(noop_assets()))
            .unwrap();
        let state = Arc::new(AtomicU8::new(0));
        let for_run = state.clone();
        let weak_core = Arc::downgrade(&core);
        let event_core = core.clone();
        let witness = Arc::new(Mutex::new(None));
        let observed = witness.clone();
        let mut release = Some(release);
        app.run(move |app, event| {
            let is_first_request =
                matches!(event, tauri::RunEvent::ExitRequested { .. }) && release.is_some();
            if matches!(event, tauri::RunEvent::Ready) {
                if with_bridge {
                    let owned_by_the_pump = Arc::new(event_core.clone());
                    let weak = Arc::downgrade(&owned_by_the_pump);
                    assert!(event_bridge::spawn(
                        app.clone(),
                        event_core.clone(),
                        owned_by_the_pump,
                    ));
                    assert!(weak.upgrade().is_some(), "the real bridge was not admitted");
                    *observed.lock().unwrap() = Some(weak);
                }
                let window =
                    tauri::WebviewWindowBuilder::new(app, "fixture", tauri::WebviewUrl::default())
                        .build()
                        .unwrap();
                window.close().unwrap();
            }
            on_runtime_exit(app, event, &for_run, move |app, code| {
                assert_eq!(code, 0);
                // MockRuntime::request_exit is unimplemented. Deliver a second
                // last-window close on its real event loop after the drain.
                let handle = app.clone();
                app.run_on_main_thread(move || {
                    let win = tauri::WebviewWindowBuilder::new(
                        &handle,
                        "drained",
                        tauri::WebviewUrl::default(),
                    )
                    .build()
                    .unwrap();
                    win.close().unwrap();
                })
                .unwrap();
            });
            if is_first_request {
                assert_eq!(for_run.load(Ordering::Acquire), 1);
                release.take().unwrap().send(()).unwrap();
            }
        });
        write_settled.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(state.load(Ordering::Acquire), 2);
        assert!(!core.has_durable_work());
        if with_bridge {
            let witness = witness.lock().unwrap();
            assert!(
                witness
                    .as_ref()
                    .expect("bridge actually started")
                    .upgrade()
                    .is_none(),
                "the actual bridge future still owns its Core reference"
            );
        } else {
            assert!(witness.lock().unwrap().is_none());
        }
        let extra_owners = Arc::strong_count(&core) - 1;
        drop(core);
        let mock_keeps_core = weak_core.upgrade().is_some();
        let db = yezi_core::db::Database::open(data.path().join("yezi.db")).unwrap();
        assert_eq!(
            db.get_ui_pref("ui.trends.opts").unwrap().as_deref(),
            Some(r#"{"board":"weekly"}"#)
        );
        (extra_owners, mock_keeps_core)
    }

    let control = run(false);
    let managed = run(true);
    assert_eq!(
        managed, control,
        "enabling the bridge adds Core ownership after exit"
    );
    println!("YEZI34_TAURI mock_without_bridge={control:?} mock_with_bridge={managed:?} bridge_reference_released=true");
}
