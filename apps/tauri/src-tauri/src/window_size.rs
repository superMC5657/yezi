//! Tauri 主窗口尺寸适配：复用 `yezi_core::window_size` 纯几何计算，仅做 Tauri 窗口读写桥接。

use std::sync::Arc;
use tauri::{LogicalSize, Manager, PhysicalSize, Runtime, WebviewWindow, Window, WindowEvent};
use yezi_core::runtime::CoreRuntime;
use yezi_core::window_size::{format_saved_size, startup_size_from_inputs, MAIN_WINDOW_LABEL};

pub fn apply_startup_size<R: Runtime>(window: &WebviewWindow<R>, runtime: &CoreRuntime) {
    // 隐藏窗口在首次显示前可能尚未关联到屏幕。
    let Some(monitor) = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
    else {
        return;
    };
    let (saved_size, ui_scale) = runtime.settings().window_size_inputs();
    let Some(target) = startup_target(
        monitor.work_area().size,
        monitor.scale_factor(),
        saved_size.as_deref(),
        ui_scale.as_deref(),
    ) else {
        return;
    };
    if window.set_size(target).is_ok() {
        let _ = window.center();
    }
}

fn startup_target(
    physical: PhysicalSize<u32>,
    scale: f64,
    saved: Option<&str>,
    ui_scale: Option<&str>,
) -> Option<LogicalSize<f64>> {
    if !scale.is_finite() || scale <= 0.0 || physical.width == 0 || physical.height == 0 {
        return None;
    }
    let area = physical.to_logical::<f64>(scale);
    let (width, height) = startup_size_from_inputs(saved, ui_scale, (area.width, area.height));
    Some(LogicalSize::new(width, height))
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

#[test]
fn startup_target_converts_the_work_area_to_logical_pixels_once() {
    let area = PhysicalSize::new(2880, 1640);
    assert_eq!(
        startup_target(area, 2.0, None, None),
        Some(LogicalSize::new(1280.0, 738.0))
    );
    assert_eq!(
        startup_target(area, 2.0, Some("1400x800"), Some("150")),
        Some(LogicalSize::new(1400.0, 800.0))
    );
    assert_eq!(startup_target(area, 0.0, None, None), None);
}
