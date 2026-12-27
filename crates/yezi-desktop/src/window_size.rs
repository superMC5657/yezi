//! 主窗口优先恢复上次关闭时的大小。首次启动在工作区内留出边距，空间充足时让精选显示 4 列。

use yezi_net::config::{get_project_config, CardSize};

/// 主窗口标签。
pub const MAIN_WINDOW_LABEL: &str = "main";
/// 界面缩放的受管设置键（默认值与白名单见 `services/settings.rs`）。
pub const UI_SCALE_KEY: &str = "ui_scale";

/// 上次关闭时主窗口逻辑尺寸的设置键，值形如 `1400x900`；不在受管设置白名单内，UI 不可见。
pub const SAVED_SIZE_KEY: &str = "window_size";

/// 主窗口默认逻辑宽度。
pub const DEFAULT_WIDTH: f64 = 1280.0;
/// 主窗口默认逻辑高度。
pub const DEFAULT_HEIGHT: f64 = 860.0;
/// 主窗口最小逻辑宽高。
pub const MIN_WIDTH: f64 = 1120.0;
pub const MIN_HEIGHT: f64 = 720.0;
/// 内容列两侧边距与滚动条占用的宽度（逻辑 px），实测约 53，留出余量。
const CONTENT_CHROME_WIDTH: f64 = 80.0;
/// 首次启动时宽、高各自占工作区的上限，窗口最小尺寸优先。
pub const MAX_WORK_AREA_RATIO: f64 = 0.9;

/// 界面缩放倍数：非法值按 100% 处理。
pub fn ui_zoom_factor(ui_scale: Option<&str>) -> f64 {
    match ui_scale.map(str::trim) {
        Some("110") => 1.1,
        Some("125") => 1.25,
        Some("150") => 1.5,
        _ => 1.0,
    }
}

/// 容纳默认布局或 4 张紧凑卡片的理想宽度（逻辑 px）。
fn preferred_width(zoom: f64) -> f64 {
    let layout = &get_project_config().layout;
    let four_cards = layout.width_for_columns(CardSize::Compact, 4);
    let needed = (f64::from(four_cards + layout.sidebar_width) + CONTENT_CHROME_WIDTH) * zoom;
    needed.max(DEFAULT_WIDTH)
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

/// 计算启动时主窗口逻辑尺寸：优先恢复合法的 `window_size` 记录并夹紧到 `[MIN, work_area]`；
/// 无有效记录时按界面缩放和可用工作区确定初始尺寸。
pub fn compute_startup_window_size(db: &yezi_db::Database, work_area: (f64, f64)) -> (f64, f64) {
    let saved = db.get_setting(SAVED_SIZE_KEY).ok().flatten();
    let scale = db.get_setting(UI_SCALE_KEY).ok().flatten();
    startup_size_from_inputs(saved.as_deref(), scale.as_deref(), work_area)
}

/// 无效显示器不能遮挡后续可用的工作区。
pub fn valid_work_area((width, height): (f64, f64)) -> bool {
    width.is_finite() && height.is_finite() && width > 0. && height > 0.
}

/// 显示器提供物理像素时，优先转换工作区，缺失时转换同屏尺寸。
pub fn logical_monitor_size(work: (u32, u32), full: (u32, u32), scale: f64) -> Option<(f64, f64)> {
    if !scale.is_normal() || scale <= 0. {
        return None;
    }
    [work, full]
        .into_iter()
        .map(|(w, h)| (f64::from(w) / scale, f64::from(h) / scale))
        .find(|size| valid_work_area(*size))
}

/// 合成器提供的窗口边界和最大化客户区均为逻辑尺寸。零值表示未提供。
pub fn client_work_area(
    bounds: Option<(i32, i32)>,
    maximized: Option<(i32, i32)>,
) -> Option<(i32, i32)> {
    [bounds, maximized]
        .into_iter()
        .flatten()
        .filter(|&(w, h)| w > 0 && h > 0)
        .reduce(|(w, h), (mw, mh)| (w.min(mw), h.min(mh)))
}

/// 将虚拟桌面的物理工作区裁剪到目标显示器，返回逻辑坐标 （左、上、宽、高）。
pub fn monitor_work_area(
    monitor: [i32; 4],
    desktop: Option<[u32; 4]>,
    scale: f32,
) -> Option<[f32; 4]> {
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    let [x, y, width, height] = monitor;
    let mut left = x;
    let mut top = y;
    let mut right = x.checked_add(width)?;
    let mut bottom = y.checked_add(height)?;
    if let Some(area) = desktop {
        let (ax, ay) = (area[0] as i32, area[1] as i32);
        left = left.max(ax);
        top = top.max(ay);
        right = right.min(ax.checked_add(i32::try_from(area[2]).ok()?)?);
        bottom = bottom.min(ay.checked_add(i32::try_from(area[3]).ok()?)?);
    }
    if left >= right || top >= bottom {
        return None;
    }
    Some([left, top, right - left, bottom - top].map(|v| v as f32 / scale))
}

/// 仅用已读取的设置计算窗口尺寸，不接触数据库。
pub fn startup_size_from_inputs(
    saved: Option<&str>,
    ui_scale: Option<&str>,
    work_area: (f64, f64),
) -> (f64, f64) {
    let has_area = valid_work_area(work_area);

    if let Some(saved) = saved.and_then(parse_saved_size) {
        return if has_area {
            restored_size(saved, work_area)
        } else {
            (
                saved.0.max(MIN_WIDTH).round(),
                saved.1.max(MIN_HEIGHT).round(),
            )
        };
    }

    if !has_area {
        return (DEFAULT_WIDTH, DEFAULT_HEIGHT);
    }
    let initial_limit = (
        (work_area.0 * MAX_WORK_AREA_RATIO).floor(),
        (work_area.1 * MAX_WORK_AREA_RATIO).floor(),
    );
    restored_size(
        (preferred_width(ui_zoom_factor(ui_scale)), DEFAULT_HEIGHT),
        initial_limit,
    )
}

/// 关闭前持久化主窗口逻辑尺寸；最大化、最小化或无效尺寸时不写入，保留上一次常规尺寸。
pub fn persist_window_size(
    db: &yezi_db::Database,
    logical_size: (f64, f64),
    is_maximized: bool,
    is_minimized: bool,
) {
    if let Some(value) = window_size_to_save(logical_size, is_maximized, is_minimized) {
        if let Err(e) = db.set_setting(SAVED_SIZE_KEY, &value) {
            log::warn!(target: "app", "save window size failed: {e}");
        }
    }
}

pub fn window_size_to_save(
    logical_size: (f64, f64),
    is_maximized: bool,
    is_minimized: bool,
) -> Option<String> {
    if is_maximized || is_minimized {
        return None;
    }
    let (w, h) = logical_size;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some(format_saved_size(w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_area_validates_display_inputs_before_converting_once() {
        assert_eq!(
            logical_monitor_size((0, 0), (2732, 1536), 2.),
            Some((1366., 768.))
        );
        assert_eq!(logical_monitor_size((10, 10), (10, 10), f64::NAN), None);
        assert_eq!(
            client_work_area(Some((1440, 900)), Some((1500, 820))),
            Some((1440, 820))
        );
        assert_eq!(client_work_area(Some((-1, 900)), None), None);
        let screen = [2880, 0, 2880, 1800];
        assert_eq!(
            monitor_work_area(screen, Some([0, 60, 5760, 1640]), 2.),
            Some([1440., 30., 1440., 820.])
        );
        assert!(monitor_work_area(screen, Some([0, 0, 2880, 1800]), 2.).is_none());
        assert!(monitor_work_area(screen, None, 0.).is_none());
        assert!(monitor_work_area([i32::MAX, 0, 1, 10], None, 1.).is_none());
    }

    #[test]
    fn first_launch_never_rounds_up_past_the_work_area_limit() {
        let area = (1364.0, 824.0);
        assert_eq!(startup_size_from_inputs(None, None, area), (1227.0, 741.0));
        assert_eq!(
            startup_size_from_inputs(Some("1300x800"), None, area),
            (1300.0, 800.0)
        );
        assert_eq!(
            startup_size_from_inputs(Some("1400x800"), None, (0.0, 0.0)),
            (1400.0, 800.0)
        );
    }

    #[test]
    fn first_launch_leaves_room_on_laptop_work_area() {
        let area = (1440.0, 820.0);
        assert_eq!(startup_size_from_inputs(None, None, area), (1280.0, 738.0));
        assert_eq!(
            startup_size_from_inputs(Some("invalid"), Some("150"), (1366.0, 768.0)),
            (1229.0, MIN_HEIGHT)
        );
        assert_eq!(
            startup_size_from_inputs(Some("1400x800"), Some("150"), area),
            (1400.0, 800.0)
        );
        assert_eq!(
            startup_size_from_inputs(None, None, (0.0, f64::NAN)),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
    }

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
        assert_eq!(preferred_width(1.0), DEFAULT_WIDTH);
        assert_eq!(preferred_width(1.1), DEFAULT_WIDTH);
    }

    #[test]
    fn larger_zoom_widens_the_window_on_a_large_screen() {
        assert_eq!(preferred_width(1.25), 1375.0);
        assert_eq!(preferred_width(1.5), 1650.0);
    }

    #[test]
    fn small_screens_shrink_both_axes_down_to_the_window_minimum() {
        assert_eq!(
            startup_size_from_inputs(None, None, (1280.0, 800.0)),
            (1152.0, 720.0)
        );
        assert_eq!(
            startup_size_from_inputs(None, Some("125"), (1200.0, 750.0)),
            (MIN_WIDTH, MIN_HEIGHT)
        );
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

    #[test]
    fn compute_startup_window_size_uses_defaults_and_ui_scale_when_unsaved() {
        let db = yezi_db::Database::open_in_memory().unwrap();
        assert_eq!(
            compute_startup_window_size(&db, (1920.0, 1040.0)),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );

        db.set_setting(UI_SCALE_KEY, "125").unwrap();
        assert_eq!(
            compute_startup_window_size(&db, (1920.0, 1040.0)),
            (1375.0, DEFAULT_HEIGHT)
        );

        db.set_setting(UI_SCALE_KEY, "150").unwrap();
        assert_eq!(
            compute_startup_window_size(&db, (1600.0, 900.0)),
            (1440.0, 810.0)
        );

        // 无效保存值回退默认 / ui_scale 逻辑，不崩溃。
        db.set_setting(SAVED_SIZE_KEY, "invalid").unwrap();
        assert_eq!(
            compute_startup_window_size(&db, (1920.0, 1040.0)),
            (1650.0, DEFAULT_HEIGHT)
        );
    }

    #[test]
    fn compute_startup_window_size_restores_and_clamps_saved_size() {
        let db = yezi_db::Database::open_in_memory().unwrap();
        db.set_setting(UI_SCALE_KEY, "150").unwrap();
        db.set_setting(SAVED_SIZE_KEY, "1420x910").unwrap();
        assert_eq!(
            compute_startup_window_size(&db, (1920.0, 1040.0)),
            (1420.0, 910.0)
        );

        // 保存尺寸超出当前屏幕工作区时被夹紧到工作区大小。
        db.set_setting(SAVED_SIZE_KEY, "2400x1400").unwrap();
        assert_eq!(
            compute_startup_window_size(&db, (1536.0, 824.0)),
            (1536.0, 824.0)
        );

        // 低于最小尺寸时夹紧到 MIN_WIDTH x MIN_HEIGHT。
        db.set_setting(SAVED_SIZE_KEY, "800x500").unwrap();
        assert_eq!(
            compute_startup_window_size(&db, (1920.0, 1040.0)),
            (MIN_WIDTH, MIN_HEIGHT)
        );
    }

    #[test]
    fn persist_window_size_skips_maximized_minimized_and_invalid_sizes() {
        let db = yezi_db::Database::open_in_memory().unwrap();

        persist_window_size(&db, (1400.4, 899.6), false, false);
        assert_eq!(
            db.get_setting(SAVED_SIZE_KEY).unwrap().as_deref(),
            Some("1400x900")
        );
        assert_eq!(
            compute_startup_window_size(&db, (1920.0, 1040.0)),
            (1400.0, 900.0)
        );

        // 最大化 / 最小化不得覆盖既有的常规窗口尺寸。
        persist_window_size(&db, (1920.0, 1040.0), true, false);
        persist_window_size(&db, (200.0, 100.0), false, true);
        persist_window_size(&db, (0.0, 900.0), false, false);
        persist_window_size(&db, (f64::NAN, 900.0), false, false);
        assert_eq!(
            db.get_setting(SAVED_SIZE_KEY).unwrap().as_deref(),
            Some("1400x900")
        );
    }
}
