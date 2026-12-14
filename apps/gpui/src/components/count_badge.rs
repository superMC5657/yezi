//! 数量角标原语（规范：`docs/guides/count-display.md`）。
//!
//! 全站唯一合法的数量角标容器，严禁在视图内自造 `*-count` / `*-pill` 样式或括号计数。

use crate::assets::YeziIcon;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, relative, App, Empty, FontFeatures, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
};
use gpui_component::{h_flex, Icon};
use std::sync::Arc;

/// 超过该上限统一显示为 `"999+"`，防止角标被大数字撑宽。
pub const COUNT_BADGE_MAX: usize = 999;

/// 格式化数量角标文本（`> 999 => "999+"`）。
pub fn format_count(value: usize) -> String {
    if value > COUNT_BADGE_MAX {
        format!("{COUNT_BADGE_MAX}+")
    } else {
        value.to_string()
    }
}

/// 等宽数字字形特性（`tnum`），供计数类文本对齐。
pub(crate) fn tabular_nums() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".to_string(), 1)]))
}

/// 数量角标（18px 高、最小 18px 宽、左右 5px 内边距、`radius_xs`、`tabular-nums`）。
#[derive(IntoElement)]
pub struct CountBadge {
    value: usize,
    active: bool,
    hide_zero: bool,
}

impl CountBadge {
    pub fn new(value: usize) -> Self {
        Self {
            value,
            active: false,
            hide_zero: false,
        }
    }

    /// 所属导航项 / Tab / 分段处于选中态时置 `true`。
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 入口型位置（侧栏导航、按钮）传 `true`：值为 0 时不渲染。
    pub fn hide_zero(mut self, hide_zero: bool) -> Self {
        self.hide_zero = hide_zero;
        self
    }

    /// 按 `hide_zero` 与数值判定当前是否应渲染角标。
    pub fn should_render(&self) -> bool {
        !(self.hide_zero && self.value == 0)
    }

    pub fn value(&self) -> usize {
        self.value
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl RenderOnce for CountBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.should_render() {
            return Empty.into_any_element();
        }

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (bg, border, text_color) = if self.active {
            (
                palette.brand_subtle,
                palette.border_nav_active,
                palette.color_nav_active,
            )
        } else {
            (
                palette.bg_hover,
                palette.border_subtle,
                palette.text_tertiary,
            )
        };

        h_flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .debug_selector(|| format!("badge-{}", self.value))
            .h(theme.control(18.0))
            .min_w(theme.control(18.0))
            .px(theme.space(4.0))
            .rounded(theme.radii.xs)
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(text_color)
            .text_size(theme.typography.xs)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .font_features(tabular_nums())
            .line_height(relative(1.0))
            .whitespace_nowrap()
            .child(format_count(self.value))
            .into_any_element()
    }
}

/// Tab / 分段选项的标准标签封装：可选图标 + 文本 + 6px 间距 + `CountBadge`。
#[derive(IntoElement)]
pub struct CountLabel {
    icon: Option<YeziIcon>,
    label: SharedString,
    count: usize,
    active: bool,
    hide_zero: bool,
}

impl CountLabel {
    pub fn new(label: impl Into<SharedString>, count: usize) -> Self {
        Self {
            icon: None,
            label: label.into(),
            count,
            active: false,
            hide_zero: false,
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn hide_zero(mut self, hide_zero: bool) -> Self {
        self.hide_zero = hide_zero;
        self
    }
}

impl RenderOnce for CountLabel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let text_color = if self.active {
            theme.palette.text_primary
        } else {
            theme.palette.text_secondary
        };

        h_flex()
            .items_center()
            .gap(theme.space(6.0))
            .when_some(self.icon, |this, icon| {
                this.child(
                    Icon::new(icon)
                        .size(theme.space(13.0))
                        .text_color(text_color),
                )
            })
            .child(div().child(self.label))
            .child(
                CountBadge::new(self.count)
                    .active(self.active)
                    .hide_zero(self.hide_zero),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_count_caps_at_999_plus() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(1), "1");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "999+");
        assert_eq!(format_count(42_000), "999+");
    }

    #[test]
    fn count_badge_hide_zero_controls_rendering() {
        let hidden_zero = CountBadge::new(0).hide_zero(true);
        assert!(!hidden_zero.should_render());

        let shown_zero = CountBadge::new(0).hide_zero(false);
        assert!(shown_zero.should_render());

        let hidden_nonzero = CountBadge::new(3).hide_zero(true).active(true);
        assert!(hidden_nonzero.should_render());
        assert_eq!(hidden_nonzero.value(), 3);
        assert!(hidden_nonzero.is_active());
    }
}
