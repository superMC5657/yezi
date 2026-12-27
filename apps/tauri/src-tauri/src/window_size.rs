//! Tauri 主窗口尺寸适配：复用 `yezi_core::window_size` 纯几何计算，仅做 Tauri 窗口读写桥接。

use std::sync::Arc;
use tauri::{LogicalSize, Manager, PhysicalSize, Runtime, WebviewWindow, Window, WindowEvent};
use yezi_core::runtime::CoreRuntime;
use yezi_core::window_size::{
    format_saved_size, logical_monitor_size, startup_size_from_inputs, MAIN_WINDOW_LABEL,
};

pub fn apply_startup_size<R: Runtime>(window: &WebviewWindow<R>, runtime: &CoreRuntime) {
    // 隐藏窗口在首次显示前可能尚未关联到屏幕。
    let monitors = window
        .current_monitor()
        .ok()
        .flatten()
        .into_iter()
        .chain(std::iter::once_with(|| window.primary_monitor().ok().flatten()).flatten())
        .chain(std::iter::once_with(|| window.available_monitors().unwrap_or_default()).flatten());
    let (saved_size, ui_scale) = runtime.settings().window_size_inputs();
    let target = startup_target(
        monitors.map(|m| Screen {
            work: m.work_area().size,
            full: *m.size(),
            scale: m.scale_factor(),
        }),
        saved_size.as_deref(),
        ui_scale.as_deref(),
    );
    if let Err(err) = resize_and_center(target, |size| window.set_size(size), || window.center()) {
        // 窗口管理器拒绝尺寸或定位时，仍允许主窗口显示。
        log::warn!(target: "app", "apply startup window bounds failed: {err}");
    }
}

fn resize_and_center(
    target: LogicalSize<f64>,
    resize: impl FnOnce(LogicalSize<f64>) -> tauri::Result<()>,
    center: impl FnOnce() -> tauri::Result<()>,
) -> tauri::Result<()> {
    resize(target)?;
    center()
}

#[derive(Clone, Copy)]
struct Screen {
    work: PhysicalSize<u32>,
    full: PhysicalSize<u32>,
    scale: f64,
}

fn startup_target(
    monitors: impl IntoIterator<Item = Screen>,
    saved: Option<&str>,
    ui_scale: Option<&str>,
) -> LogicalSize<f64> {
    let area = monitors
        .into_iter()
        .find_map(|screen| {
            logical_monitor_size(screen.work.into(), screen.full.into(), screen.scale)
        })
        .unwrap_or_default();
    let (width, height) = startup_size_from_inputs(saved, ui_scale, area);
    LogicalSize::new(width, height)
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
    let area = Screen {
        work: PhysicalSize::new(2880, 1640),
        full: PhysicalSize::new(2880, 1800),
        scale: 2.0,
    };
    assert_eq!(
        startup_target([area], None, None),
        LogicalSize::new(1280.0, 738.0)
    );
    assert_eq!(
        startup_target([area], Some("1400x800"), Some("150")),
        LogicalSize::new(1400.0, 800.0)
    );
}

#[test]
fn unavailable_monitor_preserves_saved_dimensions() {
    for monitor in [
        None,
        Some(Screen {
            work: PhysicalSize::new(0, 0),
            full: PhysicalSize::new(0, 0),
            scale: 1.0,
        }),
        Some(Screen {
            work: PhysicalSize::new(2880, 1640),
            full: PhysicalSize::new(2880, 1800),
            scale: 0.0,
        }),
    ] {
        assert_eq!(
            startup_target(monitor, Some("1400x800"), None),
            LogicalSize::new(1400.0, 800.0)
        );
        assert_eq!(
            startup_target(monitor, None, None),
            LogicalSize::new(1280.0, 860.0)
        );
    }
}

#[test]
fn hidden_window_uses_the_first_usable_screen_when_no_primary_is_available() {
    let empty = Screen {
        work: PhysicalSize::new(0, 0),
        full: PhysicalSize::new(0, 0),
        scale: 1.0,
    };
    let screen = Screen {
        full: PhysicalSize::new(2732, 1536),
        scale: 2.0,
        ..empty
    };
    assert_eq!(
        startup_target([empty, screen], None, None),
        LogicalSize::new(1229., 720.)
    );
    assert_eq!(
        startup_target([screen], Some("1400x900"), None),
        LogicalSize::new(1366., 768.)
    );
}

#[test]
fn failed_resize_reports_the_error_without_centering_the_wrong_size() {
    let result = resize_and_center(
        LogicalSize::new(1229., 720.),
        |_| Err(tauri::Error::WindowNotFound),
        || panic!("cannot center a failed resize"),
    );
    assert!(matches!(result, Err(tauri::Error::WindowNotFound)));
}
