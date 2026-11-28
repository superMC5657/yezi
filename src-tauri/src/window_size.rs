//! 启动时按界面缩放与屏幕可用宽度确定主窗口宽度：屏幕放得下时，让精选 / 分类一打开就是一行 4 张。

use tauri::{LogicalSize, Manager, Runtime};

/// `tauri.conf.json` 中主窗口的默认逻辑宽度（`src/utils/windowSize.parity.test.ts` 校验一致）。
pub const DEFAULT_WIDTH: f64 = 1280.0;
/// 卡片网格切到一行 4 张所需的内容区宽度（CSS px），与前端 `@container content (max-width: 799px)` 一致（`src/utils/windowSize.parity.test.ts` 校验）。
pub const FOUR_COLUMN_CONTENT_WIDTH: f64 = 800.0;
/// 内容区以外占用的宽度（侧栏、内容区左右内边距、滚动条，CSS px），实测约 273，留出余量。
pub const CHROME_WIDTH: f64 = 300.0;
/// 窗口最多占屏幕可用宽度的比例。
pub const MAX_WORK_AREA_RATIO: f64 = 0.9;

/// 界面缩放倍数，与前端 `appZoomFactor` 同口径（`src/utils/windowSize.parity.test.ts` 校验）：非法值按 100% 处理。
pub fn ui_zoom_factor(ui_scale: Option<&str>) -> f64 {
    match ui_scale.map(str::trim) {
        Some("110") => 1.1,
        Some("125") => 1.25,
        Some("150") => 1.5,
        _ => 1.0,
    }
}

/// 启动窗口宽度（逻辑 px）：一行 4 张所需宽度超过默认宽度时放宽，但不超过屏幕可用宽度的 90%；
/// 不需要放宽或屏幕放不下更宽的窗口时返回 `None`，保持默认宽度。
pub fn startup_width(zoom: f64, work_area_width: f64) -> Option<f64> {
    let needed = (FOUR_COLUMN_CONTENT_WIDTH + CHROME_WIDTH) * zoom;
    if needed <= DEFAULT_WIDTH {
        return None;
    }
    let width = needed.min(work_area_width * MAX_WORK_AREA_RATIO).round();
    (width > DEFAULT_WIDTH).then_some(width)
}

/// 按 `ui_scale` 设置调整主窗口宽度并居中；高度保持当前值。任何一步失败都保持默认窗口。
pub fn apply_startup_width<R: Runtime>(app: &tauri::App<R>, ui_scale: Option<&str>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };
    let scale = monitor.scale_factor();
    if scale <= 0.0 {
        return;
    }
    let work_area_width = f64::from(monitor.work_area().size.width) / scale;
    let Some(width) = startup_width(ui_zoom_factor(ui_scale), work_area_width) else {
        return;
    };
    let Ok(size) = window.inner_size() else {
        return;
    };
    let height = f64::from(size.height) / scale;
    if window.set_size(LogicalSize::new(width, height)).is_ok() {
        let _ = window.center();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_factor_maps_presets_and_falls_back_to_100() {
        assert_eq!(ui_zoom_factor(Some("100")), 1.0);
        assert_eq!(ui_zoom_factor(Some("110")), 1.1);
        assert_eq!(ui_zoom_factor(Some("125")), 1.25);
        assert_eq!(ui_zoom_factor(Some("150")), 1.5);
        assert_eq!(ui_zoom_factor(Some("bogus")), 1.0);
        assert_eq!(ui_zoom_factor(None), 1.0);
    }

    #[test]
    fn default_width_already_fits_four_columns_at_100_and_110() {
        assert_eq!(startup_width(1.0, 1920.0), None);
        assert_eq!(startup_width(1.1, 1920.0), None);
    }

    #[test]
    fn larger_zoom_widens_the_window_on_a_large_screen() {
        assert_eq!(startup_width(1.25, 1920.0), Some(1375.0));
        assert_eq!(startup_width(1.5, 1920.0), Some(1650.0));
    }

    #[test]
    fn width_is_capped_at_ninety_percent_of_the_work_area() {
        // 1600 宽屏幕上限 1440
        assert_eq!(startup_width(1.5, 1600.0), Some(1440.0));
    }

    #[test]
    fn small_screens_keep_the_default_width() {
        // 1280 / 1366 宽屏幕的 90% 都不超过默认宽度
        assert_eq!(startup_width(1.25, 1280.0), None);
        assert_eq!(startup_width(1.5, 1366.0), None);
    }
}
