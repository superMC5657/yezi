//! 主窗口启动尺寸：优先恢复上次关闭时的窗口大小；没有记录时按界面缩放与屏幕可用宽度确定宽度，
//! 屏幕放得下时让精选 / 分类一打开就是一行 4 张。

use tauri::{LogicalSize, Manager, Runtime, Window, WindowEvent};

/// 主窗口标签（`tauri.conf.json` 的 `app.windows[].label`）。
pub const MAIN_WINDOW_LABEL: &str = "main";
/// 界面缩放的受管设置键（默认值与白名单见 `commands/settings.rs`）。
const UI_SCALE_KEY: &str = "ui_scale";

/// 上次关闭时主窗口逻辑尺寸的设置键，值形如 `1400x900`；不在受管设置白名单内，前端不可见。
const SAVED_SIZE_KEY: &str = "window_size";

/// `tauri.conf.json` 中主窗口的默认逻辑宽度（`src/utils/windowSize.parity.test.ts` 校验一致）。
pub const DEFAULT_WIDTH: f64 = 1280.0;
/// `tauri.conf.json` 中主窗口的最小逻辑宽高（`src/utils/windowSize.parity.test.ts` 校验一致）。
pub const MIN_WIDTH: f64 = 1120.0;
pub const MIN_HEIGHT: f64 = 720.0;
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

/// 解析 `SAVED_SIZE_KEY` 的值（`<宽>x<高>`，逻辑 px）；格式错误或非正数返回 `None`。
pub fn parse_saved_size(value: &str) -> Option<(f64, f64)> {
    let (w, h) = value.trim().split_once('x')?;
    let w: f64 = w.trim().parse().ok()?;
    let h: f64 = h.trim().parse().ok()?;
    (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some((w, h))
}

/// 序列化为 `SAVED_SIZE_KEY` 的值，取整到逻辑像素。
pub fn format_saved_size(width: f64, height: f64) -> String {
    format!("{}x{}", width.round(), height.round())
}

/// 恢复尺寸：不小于窗口最小尺寸，也不超过当前屏幕可用区域（换到更小的屏幕时窗口仍完整可见）；
/// 屏幕比最小尺寸还小时以最小尺寸为准。
pub fn restored_size(saved: (f64, f64), work_area: (f64, f64)) -> (f64, f64) {
    let clamp = |v: f64, min: f64, max: f64| v.min(max).max(min).round();
    (
        clamp(saved.0, MIN_WIDTH, work_area.0),
        clamp(saved.1, MIN_HEIGHT, work_area.1),
    )
}

/// 启动时设置主窗口尺寸并居中：有上次关闭时的记录就恢复，否则按 `ui_scale` 放宽默认宽度。
/// 任何一步失败都保持默认窗口。
pub fn apply_startup_size<R: Runtime>(app: &tauri::App<R>, db: &crate::db::Database) {
    let setting = |key: &str| db.get_setting(key).ok().flatten();
    let saved_size = setting(SAVED_SIZE_KEY);
    let ui_scale = setting(UI_SCALE_KEY);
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

/// 窗口事件入口：主窗口请求关闭时记录尺寸，其余窗口与事件忽略。
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW_LABEL || !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    let Some(state) = window.try_state::<crate::AppState>() else {
        return;
    };
    let Ok(db) = state.db() else {
        return;
    };
    save_size_on_close(window, &db);
}

/// 关闭前记录主窗口的逻辑尺寸；最大化 / 最小化时不记录，保留上一次的常规尺寸。
fn save_size_on_close<R: Runtime>(window: &Window<R>, db: &crate::db::Database) {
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
    if let Err(e) = db.set_setting(SAVED_SIZE_KEY, &value) {
        log::warn!(target: "app", "save window size failed: {e}");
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

    #[test]
    fn saved_size_round_trips() {
        assert_eq!(format_saved_size(1400.4, 899.6), "1400x900");
        assert_eq!(parse_saved_size("1400x900"), Some((1400.0, 900.0)));
        assert_eq!(parse_saved_size(" 1400 x 900 "), Some((1400.0, 900.0)));
    }

    #[test]
    fn malformed_saved_size_is_ignored() {
        for bad in [
            "", "1400", "1400x", "x900", "0x900", "-1x900", "axb", "NaNx900", "infx900",
        ] {
            assert_eq!(parse_saved_size(bad), None, "{bad}");
        }
    }

    #[test]
    fn restored_size_keeps_a_size_that_fits() {
        assert_eq!(
            restored_size((1400.0, 900.0), (1920.0, 1040.0)),
            (1400.0, 900.0)
        );
    }

    #[test]
    fn restored_size_shrinks_to_a_smaller_work_area() {
        assert_eq!(
            restored_size((2400.0, 1400.0), (1536.0, 824.0)),
            (1536.0, 824.0)
        );
    }

    #[test]
    fn restored_size_never_goes_below_the_window_minimum() {
        assert_eq!(
            restored_size((800.0, 500.0), (1920.0, 1040.0)),
            (MIN_WIDTH, MIN_HEIGHT)
        );
        // 屏幕比最小尺寸还小时以最小尺寸为准
        assert_eq!(
            restored_size((1400.0, 900.0), (1024.0, 700.0)),
            (MIN_WIDTH, MIN_HEIGHT)
        );
    }
}
