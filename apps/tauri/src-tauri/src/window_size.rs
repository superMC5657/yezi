//! Tauri 主窗口尺寸适配：复用 `yezi_core::window_size` 纯几何计算，仅做 Tauri 窗口读写桥接。

use std::sync::Arc;
use tauri::{App, LogicalSize, Manager, Runtime, Window, WindowEvent};
use yezi_core::runtime::CoreRuntime;
use yezi_core::window_size::{
    format_saved_size, parse_saved_size, restored_size, startup_width, ui_zoom_factor,
    MAIN_WINDOW_LABEL,
};

/// 启动期恢复主窗口尺寸；无记录时按 `ui_scale` 与屏幕可用宽度放宽默认宽度。
pub fn apply_startup_size<R: Runtime>(app: &App<R>, runtime: &CoreRuntime) {
    let (saved_size, ui_scale) = runtime.settings().window_size_inputs();

    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };
    let scale = monitor.scale_factor();
    if scale <= 0.0 {
        return;
    }
    let work_area = monitor.work_area().size;
    let work_area = (
        f64::from(work_area.width) / scale,
        f64::from(work_area.height) / scale,
    );

    let target = match saved_size.as_deref().and_then(parse_saved_size) {
        Some(saved) => restored_size(saved, work_area),
        None => {
            let Some(width) = startup_width(ui_zoom_factor(ui_scale.as_deref()), work_area.0)
            else {
                return;
            };
            let Ok(size) = window.inner_size() else {
                return;
            };
            (width, f64::from(size.height) / scale)
        }
    };
    if window
        .set_size(LogicalSize::new(target.0, target.1))
        .is_ok()
    {
        let _ = window.center();
    }
}

/// 窗口关闭前记录逻辑尺寸；最大化 / 最小化时不覆盖上次常规尺寸。
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW_LABEL || !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    // A JavaScript close listener prevents native close even when the web
    // process is hung. The native timer survives a crashed renderer.
    let closing = window.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        if closing
            .app_handle()
            .get_webview_window(MAIN_WINDOW_LABEL)
            .is_some()
        {
            let _ = closing.destroy();
        }
    });
    let Some(runtime) = window.try_state::<Arc<CoreRuntime>>() else {
        return;
    };
    if window.is_maximized().unwrap_or(true) || window.is_minimized().unwrap_or(true) {
        return;
    }
    let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) else {
        return;
    };
    if scale <= 0.0 || size.width == 0 || size.height == 0 {
        return;
    }
    let value = format_saved_size(
        f64::from(size.width) / scale,
        f64::from(size.height) / scale,
    );
    if let Err(e) = runtime.settings().save_window_size(&value) {
        log::warn!(target: "app", "save window size failed: {e}");
    }
}
