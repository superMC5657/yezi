//! Tauri 日志插件薄封装：复用 `yezi_core::z_log` 的脱敏、领域标签与打包逻辑，
//! 通过 `tauri-plugin-log` 承接 WebView 控制台转发，并暴露日志目录/导出命令。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;
use yezi_core::runtime::CoreRuntime;
use yezi_core::z_log as core_log;
use yezi_core::{AppError, AppResult};

pub use yezi_core::z_log::install_panic_hook;

fn resolve_webview_tag_and_body(msg: &str) -> (&'static str, &'static str, &str) {
    if let Some(rest) = msg.strip_prefix("[trends] ") {
        return ("trends", "", rest);
    }
    for (bracketed, plain) in [
        ("[onerror] ", "onerror "),
        ("[unhandledrejection] ", "unhandledrejection "),
        ("[ipc-args] ", "ipc-args "),
        ("[demo-mock] ", "demo-mock "),
    ] {
        if let Some(rest) = msg.strip_prefix(bracketed) {
            return ("ui", plain, rest);
        }
    }
    ("ui", "", msg)
}

/// 初始化 Tauri 日志插件并写入与 `CoreRuntime.paths.log_dir` 一致的目录
/// （在 `.setup` 内、`yezi_core::runtime::prepare_logging_dir` 完成旧目录迁移与日志清理后、`CoreRuntime::bootstrap` 之前挂载）。
pub fn init_in(log_dir: PathBuf) -> tauri::plugin::TauriPlugin<tauri::Wry> {
    use tauri_plugin_log::{Builder, RotationStrategy, Target, TargetKind, TimezoneStrategy};

    let cfg = yezi_core::config::get_project_config();
    let max_file_size = (cfg.logging.max_single_file_mb.max(1) as u128) * 1024 * 1024;
    let keep_count = cfg.logging.rotation_keep_count.max(1);

    let format = time::macros::format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    let builder = Builder::default()
        .max_file_size(max_file_size)
        .rotation_strategy(RotationStrategy::KeepSome(keep_count))
        .timezone_strategy(TimezoneStrategy::UseLocal)
        .format(move |out, message, record| {
            let now = time::OffsetDateTime::now_local()
                .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
            let clean = core_log::redact(&message.to_string());
            let (tag, prefix, body) = if record.target().starts_with("webview") {
                resolve_webview_tag_and_body(&clean)
            } else {
                (core_log::domain_tag(record.target()), "", clean.as_str())
            };
            out.finish(format_args!(
                "[{}][{}][{}] {}{}",
                now.format(&format).unwrap_or_default(),
                core_log::short_level(record.level()),
                tag,
                prefix,
                body
            ))
        })
        .level_for("reqwest", log::LevelFilter::Warn)
        .level_for("hyper", log::LevelFilter::Warn)
        .level_for("tao", log::LevelFilter::Warn)
        .level_for("wry", log::LevelFilter::Warn)
        .level_for("h2", log::LevelFilter::Warn)
        .level_for("rustls", log::LevelFilter::Warn)
        .level_for("tauri_plugin_updater", log::LevelFilter::Warn)
        .level_for("tauri_plugin_log", log::LevelFilter::Warn);

    #[cfg(debug_assertions)]
    {
        builder
            .level(core_log::resolve_level(log::LevelFilter::Debug))
            .targets([
                Target::new(TargetKind::Stdout),
                Target::new(TargetKind::Webview),
                Target::new(TargetKind::Folder {
                    path: log_dir,
                    file_name: Some("yezi".to_string()),
                }),
            ])
            .build()
    }

    #[cfg(not(debug_assertions))]
    {
        builder
            .level(core_log::resolve_level(log::LevelFilter::Info))
            .targets([Target::new(TargetKind::Folder {
                path: log_dir,
                file_name: Some("yezi".to_string()),
            })])
            .build()
    }
}

#[tauri::command]
pub async fn zlog_get_dir(runtime: State<'_, Arc<CoreRuntime>>) -> AppResult<String> {
    let dir = runtime.paths.log_dir.clone();
    let display = dir.to_string_lossy().into_owned();
    // Opening the directory is a separate command; this lookup has always
    // returned the configured path even if directory creation fails.
    let _ = tokio::task::spawn_blocking(move || std::fs::create_dir_all(dir)).await;
    Ok(display)
}

#[tauri::command]
pub async fn zlog_export_bundle(runtime: State<'_, Arc<CoreRuntime>>) -> AppResult<Option<String>> {
    export_bundle(runtime.paths.log_dir.clone(), |log_dir, default_name| {
        rfd::FileDialog::new()
            .set_directory(log_dir)
            .set_file_name(default_name)
            .add_filter("ZIP", &["zip"])
            .save_file()
    })
    .await
}

async fn export_bundle(
    log_dir: PathBuf,
    pick_destination: impl FnOnce(&Path, &str) -> Option<PathBuf> + Send + 'static,
) -> AppResult<Option<String>> {
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&log_dir)?;
        let default_name = format!("yezi-logs-{}.zip", yezi_core::now_secs());
        let Some(out_path) = pick_destination(&log_dir, &default_name) else {
            return Ok(None);
        };
        let saved = core_log::export_log_bundle(&log_dir, &out_path)?;
        Ok(Some(saved.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| AppError::new(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::export_bundle;
    use std::fs;

    #[test]
    fn log_export_creates_directory_before_picker_and_only_saves_after_selection() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let root = tempfile::tempdir().unwrap();
        let log_dir = root.path().join("logs");
        let destination = root.path().join("picked").join("support.zip");

        assert_eq!(
            runtime
                .block_on(export_bundle(log_dir.clone(), |dir, filename| {
                    assert!(dir.is_dir());
                    assert!(filename.starts_with("yezi-logs-") && filename.ends_with(".zip"));
                    None
                }))
                .unwrap(),
            None
        );
        assert!(log_dir.is_dir());
        assert!(!destination.parent().unwrap().exists());

        fs::write(log_dir.join("yezi.log"), "fixture log").unwrap();
        fs::write(log_dir.join("not-a-log.db"), "must not be exported").unwrap();
        let selected = destination.clone();
        let saved = runtime
            .block_on(export_bundle(log_dir, move |_, _| Some(selected)))
            .unwrap();
        assert_eq!(saved.as_deref(), destination.to_str());
        let zip = fs::read(destination).unwrap();
        assert!(zip.starts_with(b"PK\x03\x04"));
        assert!(zip.windows(b"yezi.log".len()).any(|w| w == b"yezi.log"));
        assert!(zip.windows(b"README.txt".len()).any(|w| w == b"README.txt"));
        assert!(!zip
            .windows(b"not-a-log.db".len())
            .any(|w| w == b"not-a-log.db"));
    }
}
