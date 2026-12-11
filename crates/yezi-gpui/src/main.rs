#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod app_runtime;
pub mod assets;
pub mod components;
pub mod deeplink_router;
pub mod i18n;
pub mod modals;
pub mod shell;
pub mod single_instance;
pub mod stores;
pub mod theme;
pub mod utils;
pub mod views;
pub mod window;

use deeplink_router::DeepLinkRouter;
use single_instance::{AcquireOutcome, IpcEvent};
use std::process::ExitCode;
use std::sync::Arc;
use yezi_core::runtime::BootstrapOptions;

fn main() -> ExitCode {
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

    // 在读取配置目录与建立单实例锁前，静默将旧版数据/日志迁入配置目录，并确保默认配置模板存在。
    yezi_core::app_dirs::migrate_legacy_dirs();
    yezi_core::config::ensure_user_config_file();

    let opts = BootstrapOptions::new(tokio.handle().clone());
    let data_dir = yezi_core::runtime::resolve_app_data_dir(&opts);
    let cli_arg_link = single_instance::find_cli_deep_link_arg();

    // 在 CoreRuntime::bootstrap（打开 SQLite）之前抢占单实例或向首实例转发并退出。
    let (_single_instance_guard, ipc_tx, mut ipc_rx) = match single_instance::acquire_or_forward(
        &data_dir,
        cli_arg_link.as_deref(),
    ) {
        Ok(AcquireOutcome::ForwardedToExisting) => {
            return ExitCode::SUCCESS;
        }
        Ok(AcquireOutcome::Primary { guard, rx, tx }) => (Some(guard), Some(tx), Some(rx)),
        Err(err) => {
            log::warn!(target: "app", "Single-instance lock unavailable, continuing without IPC: {err}");
            let (tx, rx) = ::tokio::sync::mpsc::unbounded_channel();
            (None, Some(tx), Some(rx))
        }
    };

    let core = match app_runtime::bootstrap_core(&tokio, opts) {
        Ok(core) => core,
        Err(err) => {
            app_runtime::show_fatal_startup_error(
                "YeZi Startup Error",
                &format!("Failed to initialize application runtime: {err}"),
            );
            return ExitCode::FAILURE;
        }
    };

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

    // 首帧前同步读取持久化语言，避免英文用户启动时先闪中文。
    let initial_locale = initial_locale_from_settings(&core);

    let core_for_run = Arc::clone(&core);
    app.run(move |cx| {
        window::init_components(cx);
        i18n::Locale::init(cx, initial_locale);
        app_runtime::YeziGlobal::init(cx, core, tokio);
        theme::init(cx);
        app_runtime::spawn_core_event_pump(cx).detach();
        let app_store = stores::AppStore::init(cx);
        let router = DeepLinkRouter::init(cx, app_store);

        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        match window::open_main_window(cx) {
            Ok(handle) => {
                theme::attach_window(&handle, cx);

                // 主窗口就绪后一次性消费冷启动 CLI 深链
                if let Some(cli_url) = core_for_run.system().get_cli_deep_link() {
                    router.update(cx, |r, cx| r.dispatch_raw_url(&cli_url, cx));
                }

                // 消费后续热启动 IPC / macOS on_open_urls 事件并激活主窗口
                if let Some(mut rx) = ipc_rx.take() {
                    let router_ipc = router.clone();
                    cx.spawn(async move |cx| {
                        while let Some(ev) = rx.recv().await {
                            let _ = handle.update(cx, |_, window, cx| {
                                window.activate_window();
                                cx.activate(true);
                            });
                            if let IpcEvent::DeepLink(raw_url) = ev {
                                router_ipc.update(cx, |r, cx| {
                                    r.dispatch_raw_url(&raw_url, cx);
                                });
                            }
                        }
                    })
                    .detach();
                }
            }
            Err(err) => {
                app_runtime::show_fatal_startup_error(
                    "YeZi Window Error",
                    &format!("Failed to open main window: {err}"),
                );
                cx.quit();
            }
        }
    });

    ExitCode::SUCCESS
}

/// 从已持久化设置中读取界面语言；读取失败或缺失时回退默认语言。
fn initial_locale_from_settings(core: &yezi_core::runtime::CoreRuntime) -> i18n::Locale {
    match core.settings().get_settings() {
        Ok(map) => locale_from_settings_map(&map),
        Err(err) => {
            log::warn!(target: "app", "Failed to read persisted language, using default: {err}");
            i18n::Locale::default()
        }
    }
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
}
