//! 两端共用的页面布局，数值来自 `config/yezi.toml` 的 `[layout]`，规则见 `docs/guides/layout.md`。
//! 单位是标准像素：界面缩放 100% 时的 1 个逻辑像素。界面宽度先除以缩放倍数，再交给这里判断。

use serde::{Deserialize, Serialize};

/// 网格卡片的宽窄，决定每张的最小宽度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardSize {
    /// 竖排的紧凑卡片：精选
    Compact,
    /// 横排或内容较多的宽卡片：分类、广场
    Wide,
}

/// 弹窗的宽度档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModalSize {
    /// 确认，或只填一项
    Sm,
    /// 表单与分享
    Md,
    /// 详情与列表
    #[default]
    Lg,
    /// 双栏向导
    Xl,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutConfig {
    pub content_max_width: f32,
    pub settings_max_width: f32,
    pub gutter_percent: f32,
    pub gutter_min: f32,
    pub gutter_max: f32,
    pub card_gap: f32,
    pub compact_card_min_width: f32,
    pub wide_card_min_width: f32,
    pub hero_visual_min_width: f32,
    pub list_row_compact_max_window: f32,
    pub sidebar_width: f32,
    pub sidebar_min_width: f32,
    pub sidebar_max_width: f32,
    pub modal_sm_width: f32,
    pub modal_md_width: f32,
    pub modal_lg_width: f32,
    pub modal_xl_width: f32,
    pub modal_margin: f32,
    pub modal_height_percent: f32,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            content_max_width: 1600.0,
            settings_max_width: 720.0,
            gutter_percent: 3.0,
            gutter_min: 16.0,
            gutter_max: 56.0,
            card_gap: 16.0,
            compact_card_min_width: 188.0,
            wide_card_min_width: 392.0,
            hero_visual_min_width: 600.0,
            list_row_compact_max_window: 900.0,
            sidebar_width: 220.0,
            sidebar_min_width: 180.0,
            sidebar_max_width: 280.0,
            modal_sm_width: 480.0,
            modal_md_width: 640.0,
            modal_lg_width: 800.0,
            modal_xl_width: 960.0,
            modal_margin: 20.0,
            modal_height_percent: 88.0,
        }
    }
}

/// 界面宽度取整到整像素，换算后最多差半个，不能因此越过界线：刚好放得下的宽度会少排一列。
const ROUNDING: f32 = 0.5;

impl LayoutConfig {
    /// 一行放下 `columns` 张卡片所需的宽度。
    pub fn width_for_columns(&self, size: CardSize, columns: usize) -> f32 {
        let card = match size {
            CardSize::Compact => self.compact_card_min_width,
            CardSize::Wide => self.wide_card_min_width,
        };
        card * columns as f32 + self.card_gap * columns.saturating_sub(1) as f32
    }

    /// 宽 `width` 的内容列一行放几张卡片：1、2 或 4，取放得下的最多张数。
    pub fn card_columns(&self, size: CardSize, width: f32) -> usize {
        [4, 2]
            .into_iter()
            .find(|&columns| width + ROUNDING >= self.width_for_columns(size, columns))
            .unwrap_or(1)
    }

    /// 窗口宽 `window` 时，列表行是否让出简介和平台标签。
    pub fn compact_list_row(&self, window: f32) -> bool {
        window <= self.list_row_compact_max_window + ROUNDING
    }

    /// 窗口宽 `window` 时内容列一侧的边距。
    pub fn gutter(&self, window: f32) -> f32 {
        (window * self.gutter_percent / 100.0).clamp(self.gutter_min, self.gutter_max)
    }

    /// 窗口宽 `window` 时弹窗的宽度：所选档位的宽度，放不下时让出两侧边距。
    pub fn modal_width(&self, size: ModalSize, window: f32) -> f32 {
        let width = match size {
            ModalSize::Sm => self.modal_sm_width,
            ModalSize::Md => self.modal_md_width,
            ModalSize::Lg => self.modal_lg_width,
            ModalSize::Xl => self.modal_xl_width,
        };
        width.min(self.inside_modal_margin(window))
    }

    /// 窗口高 `window` 时弹窗的最大高度。
    pub fn modal_max_height(&self, window: f32) -> f32 {
        self.inside_modal_margin(window) * self.modal_height_percent / 100.0
    }

    fn inside_modal_margin(&self, window: f32) -> f32 {
        (window - 2.0 * self.modal_margin).max(0.0)
    }

    /// 把拖出来的侧栏宽度取整并限制在上下限内。
    pub fn clamp_sidebar_width(&self, width: f32) -> f32 {
        if !width.is_finite() {
            return self.sidebar_width;
        }
        width
            .round()
            .clamp(self.sidebar_min_width, self.sidebar_max_width)
    }

    /// 启动时侧栏的宽度。`saved` 是界面偏好 `ui.sidebar.width` 的 JSON 数字，没有或无效时用默认宽度。
    pub fn saved_sidebar_width(&self, saved: Option<&str>) -> f32 {
        saved
            .and_then(|raw| raw.trim().parse().ok())
            .map_or(self.sidebar_width, |width| self.clamp_sidebar_width(width))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_hold_one_two_or_four_cards() {
        let layout = LayoutConfig::default();
        for (width, compact, wide) in [
            (391.0, 1, 1),
            (392.0, 2, 1),
            (799.0, 2, 1),
            (800.0, 4, 2),
            (1600.0, 4, 2),
            (1616.0, 4, 4),
        ] {
            assert_eq!(layout.card_columns(CardSize::Compact, width), compact);
            assert_eq!(layout.card_columns(CardSize::Wide, width), wide);
        }
    }

    #[test]
    fn a_scaled_window_keeps_the_columns_of_its_standard_width() {
        let layout = LayoutConfig::default();
        for scale in [1.0_f32, 1.1, 1.25, 1.5] {
            for (standard, columns) in [(391.0, 1), (392.0, 2), (799.0, 2), (800.0, 4)] {
                let on_screen = (standard * scale).round();
                assert_eq!(
                    layout.card_columns(CardSize::Compact, on_screen / scale),
                    columns,
                    "{standard}px at {scale}"
                );
            }
        }
    }

    #[test]
    fn gutter_follows_the_window_within_its_limits() {
        let layout = LayoutConfig::default();
        assert_eq!(layout.gutter(400.0), 16.0);
        assert_eq!(layout.gutter(1000.0), 30.0);
        assert_eq!(layout.gutter(4000.0), 56.0);
    }

    #[test]
    fn modals_take_their_size_unless_the_window_is_narrower() {
        let layout = LayoutConfig::default();
        for (size, width) in [
            (ModalSize::Sm, 480.0),
            (ModalSize::Md, 640.0),
            (ModalSize::Lg, 800.0),
            (ModalSize::Xl, 960.0),
        ] {
            assert_eq!(layout.modal_width(size, 1280.0), width);
            assert_eq!(layout.modal_width(size, width + 40.0), width);
            assert_eq!(layout.modal_width(size, width + 39.0), width - 1.0);
        }
        assert_eq!(layout.modal_max_height(840.0), 704.0);
        assert_eq!(layout.modal_width(ModalSize::Sm, 10.0), 0.0);
        assert_eq!(layout.modal_max_height(10.0), 0.0);
    }

    #[test]
    fn sidebar_width_is_restored_within_its_limits() {
        let layout = LayoutConfig::default();
        let (min, max) = (layout.sidebar_min_width, layout.sidebar_max_width);
        for (saved, expected) in [
            (None, layout.sidebar_width),
            (Some(""), layout.sidebar_width),
            (Some("null"), layout.sidebar_width),
            (Some("\"240\""), layout.sidebar_width),
            (Some("NaN"), layout.sidebar_width),
            (Some("240"), 240.0),
            (Some(" 240.4 "), 240.0),
            (Some("-1"), min),
            (Some("1"), min),
            (Some("9999"), max),
        ] {
            assert_eq!(layout.saved_sidebar_width(saved), expected, "{saved:?}");
        }
        assert_eq!(layout.clamp_sidebar_width(min - 1.0), min);
        assert_eq!(layout.clamp_sidebar_width(max + 1.0), max);
    }
}
