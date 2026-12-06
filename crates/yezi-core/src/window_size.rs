//! 主窗口启动尺寸：优先恢复上次关闭时的窗口大小；没有记录时按界面缩放与屏幕可用宽度确定宽度，
//! 屏幕放得下时让精选 / 分类一打开就是一行 4 张。

/// 主窗口标签。
pub const MAIN_WINDOW_LABEL: &str = "main";
/// 界面缩放的受管设置键（默认值与白名单见 `services/settings.rs`）。
#[allow(dead_code)]
const UI_SCALE_KEY: &str = "ui_scale";

/// 上次关闭时主窗口逻辑尺寸的设置键，值形如 `1400x900`；不在受管设置白名单内，UI 不可见。
#[allow(dead_code)]
const SAVED_SIZE_KEY: &str = "window_size";

/// 主窗口默认逻辑宽度。
pub const DEFAULT_WIDTH: f64 = 1280.0;
/// 主窗口最小逻辑宽高。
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
