//! Tauri 日志插件薄封装：复用 `yezi_core::z_log` 的脱敏、领域标签与打包逻辑，
//! 通过 `tauri-plugin-log` 承接 WebView 控制台转发，并暴露日志目录/导出命令。

use std::path::PathBuf;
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
pub fn zlog_get_dir(runtime: State<'_, Arc<CoreRuntime>>) -> AppResult<String> {
    let dir: PathBuf = runtime.paths.log_dir.clone();
    let _ = std::fs::create_dir_all(&dir);
    Ok(dir.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn zlog_export_bundle(runtime: State<'_, Arc<CoreRuntime>>) -> AppResult<Option<String>> {
    let log_dir = runtime.paths.log_dir.clone();
    std::fs::create_dir_all(&log_dir)?;
    let default_name = format!("yezi-logs-{}.zip", yezi_core::now_secs());

    let res = tokio::task::spawn_blocking(move || -> AppResult<Option<String>> {
        let picked = rfd::FileDialog::new()
            .set_directory(&log_dir)
            .set_file_name(&default_name)
            .add_filter("ZIP", &["zip"])
            .save_file();
        let Some(out_path) = picked else {
            return Ok(None);
        };
        let saved = core_log::export_log_bundle(&log_dir, &out_path)?;
        Ok(Some(saved.to_string_lossy().to_string()))
    })
    .await
    .map_err(|e| AppError::new(e.to_string()))??;

    Ok(res)
}
