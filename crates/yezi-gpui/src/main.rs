#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod app_runtime;
pub mod assets;
pub mod components;
pub mod i18n;
pub mod shell;
pub mod stores;
pub mod theme;
pub mod views;
pub mod window;

use std::process::ExitCode;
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

    let opts = BootstrapOptions::new(tokio.handle().clone());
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

    gpui_platform::application()
        .with_assets(assets::YeziAssets)
        .run(move |cx| {
            window::init_components(cx);
            i18n::Locale::init(cx, i18n::Locale::default());
            app_runtime::YeziGlobal::init(cx, core, tokio);
            theme::init(cx);
            app_runtime::spawn_core_event_pump(cx).detach();
            stores::AppStore::init(cx);

            cx.on_window_closed(|cx, _window_id| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            match window::open_main_window(cx) {
                Ok(handle) => theme::attach_window(&handle, cx),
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

#[cfg(test)]
mod tests {
    #[test]
    fn crate_version_is_non_empty() {
        assert!(!env!("CARGO_PKG_VERSION").is_empty());
    }
}
