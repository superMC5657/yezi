#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod app_runtime;
pub mod assets;
pub mod components;
pub mod deeplink_router;
mod frame_trace;
pub mod i18n;
pub mod modals;
mod ordered_writes;
pub mod shell;
pub mod single_instance;
pub mod stores;
#[cfg(test)]
mod test_support;
pub mod theme;
pub mod utils;
pub mod views;
pub mod window;

use deeplink_router::DeepLinkRouter;
use single_instance::{AcquireOutcome, IpcEvent};
use std::process::ExitCode;
use std::sync::Arc;
use yezi_core::runtime::BootstrapOptions;
use yezi_core::ReleaseChannel;

/// 编译期通道标记（驻留于二进制只读段，供 `xtask bundle` 离线校验外部二进制通道一致性）。
const GPUI_CHANNEL_MARKER: &str = concat!(
    "YEZI_GPUI_BUILD_CHANNEL=",
    env!("YEZI_GPUI_RESOLVED_CHANNEL")
);

#[used]
static GPUI_CHANNEL_MARKER_BYTES: &[u8] = GPUI_CHANNEL_MARKER.as_bytes();

/// GPUI 原生壳默认运行通道：缺省为 `preview`（与 Tauri `stable` 共享深链协议，隔离数据目录与单实例），
/// 发布正式版时可在编译期设置 `YEZI_GPUI_CHANNEL=stable` 切换，无需改动共享后端。
pub fn default_gpui_channel() -> ReleaseChannel {
    ReleaseChannel::parse(env!("YEZI_GPUI_RESOLVED_CHANNEL")).unwrap_or(ReleaseChannel::Preview)
}

fn main() -> ExitCode {
    let channel = default_gpui_channel();
    #[cfg(windows)]
    if let Some(code) = yezi_core::services::system::protocol_maintenance(channel) {
        return code;
    }
    frame_trace::init();
    std::hint::black_box(GPUI_CHANNEL_MARKER);
    let _ = yezi_core::config::set_process_channel(channel);

    let tokio = match app_runtime::build_tokio_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            app_runtime::show_fatal_startup_error(
                "YeZi Startup Error",
                &format!("Failed to create Tokio runtime: {err}"),
            );
            return ExitCode::FAILURE;
        }
    };

    frame_trace::milestone("tokio_ready");
    let opts = BootstrapOptions::new(tokio.handle().clone()).with_channel(channel);
    // Unix Socket 需要迁移后的目录；只有主实例继续初始化日志和数据库。
    let prepared = yezi_core::runtime::CoreRuntime::prepare(opts);
    let cli_arg_link = yezi_core::services::system::get_cli_deep_link();

    // 在打开 SQLite 之前抢占单实例或向首实例转发并退出。
    let mut single_instance_warn: Option<String> = None;
    let (single_instance_guard, ipc_tx, ipc_rx) = match single_instance::acquire_or_forward(
        prepared.data_dir(),
        channel,
        cli_arg_link.as_deref(),
    ) {
        Ok(AcquireOutcome::ForwardedToExisting) => {
            return ExitCode::SUCCESS;
        }
        Ok(AcquireOutcome::Primary { guard, rx, tx }) => (Some(guard), Some(tx), Some(rx)),
        Err(err) => {
            single_instance_warn = Some(err.to_string());
            let (tx, rx) = ::tokio::sync::mpsc::unbounded_channel();
            (None, Some(tx), Some(rx))
        }
    };

    let core = match yezi_core::runtime::CoreRuntime::bootstrap_prepared(prepared) {
        Ok(core) => core,
        Err(err) => {
            app_runtime::show_fatal_startup_error(
                "YeZi Startup Error",
                &format!("Failed to initialize application runtime: {err}"),
            );
            return ExitCode::FAILURE;
        }
    };
    frame_trace::milestone("core_ready");
    if let Some(err) = single_instance_warn {
        log::warn!(
            target: "app",
            "Single-instance lock unavailable, continuing without IPC: {err}"
        );
    }

    let startup = prepare_startup(&core);
    let initial_locale = locale_from_settings_map(&startup.settings);
    let writes = ordered_writes::OrderedWrites::default();
    let writes_for_run = writes;
    let tokio_for_run = Arc::clone(&tokio);
    let app = gpui_platform::application().with_assets(assets::YeziAssets);
    if let Some(tx_urls) = ipc_tx {
        app.on_open_urls(move |urls| {
            for url in urls {
                if !url.trim().is_empty() {
                    let _ = tx_urls.send(IpcEvent::DeepLink(url));
                }
            }
        });
    }

    let core_on_exit = Arc::clone(&core);
    let update_on_exit = core.client_update();
    let core_for_run = Arc::clone(&core);
    app.run(move |cx| {
        frame_trace::milestone("platform_ready");
        if frame_trace::enabled() {
            cx.on_app_quit(|_| {
                log::info!(target: "app", "frame_trace summary={}", frame_trace::report());
                log::logger().flush();
                std::future::ready(())
            })
            .detach();
        }
        window::init_components(cx);
        i18n::Locale::init(cx, initial_locale);
        app_runtime::YeziGlobal::init_with_startup(
            cx,
            core,
            tokio_for_run,
            startup,
            writes_for_run,
        );
        theme::init(cx);
        theme::set_window_material(theme::material::detect(cx), cx);
        app_runtime::spawn_core_event_pump(cx).detach();
        let app_store = stores::AppStore::init(cx);
        let router = DeepLinkRouter::init(cx, app_store);

        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let opening = window::open_main_window(cx);
        cx.spawn(async move |cx| {
            let handle = match opening.await {
                Ok(handle) => handle,
                Err(err) => {
                    app_runtime::show_fatal_startup_error(
                        "YeZi Window Error",
                        &format!("Failed to open main window: {err}"),
                    );
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            frame_trace::milestone("window_opened");
            cx.update(|cx| {
                theme::attach_window(&handle, cx);
                let core_on_quit = Arc::clone(&core_for_run);
                cx.on_app_quit(move |cx| {
                    // A menu/keyboard quit can bypass a platform close request.
                    let _ = handle.update(cx, |_, window, cx| {
                        views::settings::storage::commit_focused_directory(window, cx);
                        window::persist_main_window_size(window, &core_on_quit);
                    });
                    std::future::ready(())
                })
                .detach();

                // 只有主实例在窗口就绪后派发冷启动深链。
                if let Some(cli_url) = cli_arg_link {
                    router.update(cx, |r, cx| r.dispatch_raw_url(&cli_url, cx));
                }
            });

            // 消费后续热启动 IPC / macOS on_open_urls 事件并激活主窗口
            if let Some(mut rx) = ipc_rx {
                while let Some(ev) = rx.recv().await {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.activate_window();
                        cx.activate(true);
                    });
                    if let IpcEvent::DeepLink(raw_url) = ev {
                        router.update(cx, |r, cx| r.dispatch_raw_url(&raw_url, cx));
                    }
                }
            }
        })
        .detach();
    });

    // The window quit callback has already queued its last sample. All
    // accepted UI FIFO nodes and window writes are tracked in Core at enqueue.
    if !core_on_exit.finish_after_ui_exit() {
        log::warn!(target: "app", "runtime still had background work after the shutdown budget");
    }
    drop(single_instance_guard);
    if let Err(error) = update_on_exit.finish_requested_restart_after_loop() {
        log::error!(target: "app", "restart after self-update failed: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Prepare the first window's inputs before creating the GPUI application.
fn prepare_startup(
    core: &yezi_core::runtime::CoreRuntime,
) -> yezi_core::services::ShellStartupSettings {
    use yezi_core::db::{
        UI_PREF_PENDING_SECTIONS, UI_PREF_PLATFORM_FILTER, UI_PREF_RECENT_VIEWS_MASK,
        UI_PREF_SIDEBAR_WIDTH, UI_PREF_STARRED_OPTS, UI_PREF_TRENDS_OPTS,
    };
    core.settings()
        .shell_startup_settings(&[
            UI_PREF_PLATFORM_FILTER,
            stores::platform_filter::LEGACY_UI_PREF_PLATFORM_FILTER_KEY,
            UI_PREF_RECENT_VIEWS_MASK,
            UI_PREF_TRENDS_OPTS,
            UI_PREF_STARRED_OPTS,
            UI_PREF_PENDING_SECTIONS,
            UI_PREF_SIDEBAR_WIDTH,
        ])
        .unwrap_or_else(|error| {
            log::warn!(target: "app", "Failed to read startup settings: {error}");
            Default::default()
        })
}

fn locale_from_settings_map(map: &std::collections::HashMap<String, String>) -> i18n::Locale {
    map.get("language")
        .map(|v| i18n::Locale::from_setting(v))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_locale_reads_persisted_language() {
        let mut map = std::collections::HashMap::new();
        assert_eq!(locale_from_settings_map(&map), i18n::Locale::ZhCn);
        map.insert("language".to_string(), "en-US".to_string());
        assert_eq!(locale_from_settings_map(&map), i18n::Locale::EnUs);
    }

    #[test]
    fn crate_version_is_non_empty() {
        assert!(!env!("CARGO_PKG_VERSION").is_empty());
    }

    #[test]
    fn gpui_tests_isolate_host_external_config() {
        assert_eq!(yezi_core::config::config_source_summary(), "embedded");
    }

    #[test]
    fn gpui_shell_defaults_to_preview_channel_while_core_stays_stable() {
        // Process channel is write-once. Read the uninjected default before
        // another test can bootstrap the preview runtime in this process.
        const CHILD: &str = "YEZI_TEST_FRESH_CHANNEL";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::gpui_shell_defaults_to_preview_channel_while_core_stays_stable",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let output = String::from_utf8_lossy(&result.stdout);
            assert!(
                result.status.success() && output.contains("1 passed"),
                "{output}{}",
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let default_opts = BootstrapOptions::new(rt.handle().clone());
        let default_app = yezi_core::runtime::effective_app_config(&default_opts);
        assert_eq!(default_app.channel, ReleaseChannel::Stable);
        assert_eq!(default_app.effective_identifier(), "com.yezi.app");

        let gpui_opts =
            BootstrapOptions::new(rt.handle().clone()).with_channel(default_gpui_channel());
        let gpui_app = yezi_core::runtime::effective_app_config(&gpui_opts);
        if option_env!("YEZI_GPUI_CHANNEL").is_none() {
            assert_eq!(gpui_app.channel, ReleaseChannel::Preview);
            assert_eq!(gpui_app.effective_identifier(), "com.yezi.app.preview");
            assert_eq!(gpui_opts.register_protocol, !cfg!(debug_assertions));
        }
    }
}

#[cfg(test)]
mod render_regressions;

#[cfg(test)]
#[gpui::test]
fn issue34_gpui_quit_drains_fifo_and_the_actual_window_sample(cx: &mut gpui::TestAppContext) {
    use std::time::Duration;
    let data = tempfile::tempdir().unwrap();
    let tokio = app_runtime::build_tokio_runtime().unwrap();
    let mut opts = yezi_core::runtime::BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(data.path().into());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
    let writes = ordered_writes::OrderedWrites::default();
    let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |_, _| gpui::Empty);
    cx.update(|cx| {
        let core = core.clone();
        cx.on_app_quit(move |cx| {
            handle
                .update(cx, |_, window, _| {
                    window::persist_main_window_size(window, &core)
                })
                .unwrap();
            std::future::ready(())
        })
        .detach();
    });
    let (entered, ready) = std::sync::mpsc::channel();
    let (release, held) = std::sync::mpsc::channel();
    let settings = core.settings();
    let discard_first = writes.enqueue(
        &tokio,
        core.clone(),
        "pref:ui.trends.opts".into(),
        move || {
            entered.send(()).unwrap();
            held.recv_timeout(Duration::from_secs(5)).unwrap();
            settings.ui_prefs_set("ui.trends.opts", r#"{"board":"daily"}"#)
        },
    );
    ready.recv_timeout(Duration::from_secs(3)).unwrap();
    let discard_last = writes.enqueue_ui_pref(
        &tokio,
        core.clone(),
        "ui.trends.opts".into(),
        r#"{"board":"weekly"}"#.into(),
        None,
    );
    drop((discard_first, discard_last));
    cx.update(gpui::App::shutdown);
    release.send(()).unwrap();
    assert!(core.finish_after_ui_exit());
    drop(core);
    let db = yezi_core::db::Database::open(data.path().join("yezi.db")).unwrap();
    assert_eq!(
        db.get_ui_pref("ui.trends.opts").unwrap().as_deref(),
        Some(r#"{"board":"weekly"}"#)
    );
    assert!(db
        .get_setting(yezi_core::window_size::SAVED_SIZE_KEY)
        .unwrap()
        .is_some());
}
