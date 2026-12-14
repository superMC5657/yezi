//! 分段选择器原语（`SegmentedControl`）：支持标准 34px / 紧凑 30px 与 Default / Inset 外观。

use crate::assets::YeziIcon;
use crate::components::CountLabel;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, transparent_black, App, ElementId,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, Icon};
use std::rc::Rc;

/// 分段控件尺寸档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SegmentedSize {
    /// 34px 轨道高度（标准页面切换）。
    #[default]
    Default,
    /// 30px 轨道高度（对齐 30px 搜索框）。
    Compact,
}

/// 分段控件外观变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SegmentedVariant {
    /// 描边轨道 + 浮起的选中项。
    #[default]
    Default,
    /// 无描边浅色轨道 + 卡片底色选中项（设置页行内选择）。
    Inset,
}

/// 分段控件选项。
#[derive(Clone)]
pub struct SegmentedOption<T> {
    pub value: T,
    pub label: SharedString,
    pub icon: Option<YeziIcon>,
    pub count: Option<usize>,
    pub title: Option<SharedString>,
    pub disabled: bool,
}

impl<T> SegmentedOption<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            count: None,
            title: None,
            disabled: false,
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

type SegmentedChangeCallback<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// 分段切换控件。
#[derive(IntoElement)]
pub struct SegmentedControl<T: PartialEq + Clone + 'static> {
    id: ElementId,
    value: T,
    options: Vec<SegmentedOption<T>>,
    size: SegmentedSize,
    variant: SegmentedVariant,
    on_change: SegmentedChangeCallback<T>,
}

impl<T: PartialEq + Clone + 'static> SegmentedControl<T> {
    pub fn new(
        id: impl Into<ElementId>,
        value: T,
        options: Vec<SegmentedOption<T>>,
        on_change: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            value,
            options,
            size: SegmentedSize::Default,
            variant: SegmentedVariant::Default,
            on_change: Rc::new(on_change),
        }
    }

    pub fn size(mut self, size: SegmentedSize) -> Self {
        self.size = size;
        self
    }

    pub fn variant(mut self, variant: SegmentedVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl<T: PartialEq + Clone + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let is_inset = self.variant == SegmentedVariant::Inset;
        let track_pad = if is_inset {
            px(4.0)
        } else {
            match self.size {
                SegmentedSize::Default => px(2.0),
                SegmentedSize::Compact => px(1.0),
            }
        };
        let (item_h, item_px) = match self.size {
            SegmentedSize::Default => (theme.space(28.0), px(12.0)),
            SegmentedSize::Compact => (theme.space(26.0), px(8.0)),
        };
        let (track_bg, track_border, track_radius) = match self.variant {
            SegmentedVariant::Default => (
                if theme.is_dark() {
                    palette.bg_fill_control
                } else {
                    palette.bg_input
                },
                palette.border_subtle,
                theme.radii.md,
            ),
            SegmentedVariant::Inset => {
                (palette.bg_fill_control, transparent_black(), theme.radii.lg)
            }
        };

        let on_change = self.on_change;
        let current_value = self.value;

        h_flex()
            .id(self.id.clone())
            .items_center()
            .flex_shrink_0()
            .p(track_pad)
            .gap(px(if is_inset { 0.0 } else { 2.0 }))
            .rounded(track_radius)
            .bg(track_bg)
            .when(!is_inset, |this| this.border_1().border_color(track_border))
            .children(self.options.into_iter().enumerate().map(|(idx, opt)| {
                let is_active = opt.value == current_value;
                let disabled = opt.disabled;
                let accessible_label = opt.label.clone();
                let value_for_click = opt.value.clone();
                let on_change = Rc::clone(&on_change);

                let (item_bg, item_border, item_text) = if is_active {
                    match self.variant {
                        SegmentedVariant::Default => (
                            if theme.is_dark() {
                                palette.bg_fill_control_hover
                            } else {
                                palette.bg_card
                            },
                            palette.border_subtle,
                            palette.text_primary,
                        ),
                        SegmentedVariant::Inset => (
                            palette.bg_card,
                            if theme.is_dark() {
                                transparent_black()
                            } else {
                                palette.border_subtle
                            },
                            palette.text_primary,
                        ),
                    }
                } else {
                    (
                        transparent_black(),
                        transparent_black(),
                        palette.text_secondary,
                    )
                };

                let hover_bg = if is_active || disabled {
                    item_bg
                } else if is_inset {
                    transparent_black()
                } else {
                    palette.bg_hover
                };

                let content = if let Some(count) = opt.count {
                    let mut label = CountLabel::new(opt.label, count).active(is_active);
                    if let Some(icon) = opt.icon {
                        label = label.icon(icon);
                    }
                    label.into_any_element()
                } else {
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .when_some(opt.icon, |this, icon| {
                            this.child(Icon::new(icon).size(px(13.0)))
                        })
                        .child(div().child(opt.label))
                        .into_any_element()
                };

                h_flex()
                    .id((SharedString::from(format!("{}-item", self.id)), idx))
                    .role(gpui::Role::Tab)
                    .aria_selected(is_active)
                    .aria_label(accessible_label)
                    .items_center()
                    .justify_center()
                    .h(item_h)
                    .px(item_px)
                    .rounded(theme.radii.sm)
                    .border_1()
                    .border_color(item_border)
                    .bg(item_bg)
                    .text_color(item_text)
                    .text_size(theme.typography.sm)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .whitespace_nowrap()
                    .when(is_active && !(theme.is_dark() && is_inset), |this| {
                        this.shadow_2xs()
                    })
                    .when(disabled, |this| this.opacity(0.45))
                    .when(!disabled, |this| {
                        this.tab_index(0)
                            .focus_visible(|style| style.border_color(palette.brand_primary))
                            .cursor_pointer()
                            .hover(|style| style.bg(hover_bg).text_color(palette.text_primary))
                            .on_click(move |_, window, cx| {
                                (on_change)(&value_for_click, window, cx);
                            })
                    })
                    .when_some(opt.title, |this, title| {
                        this.tooltip(move |window, cx| {
                            Tooltip::new(title.clone()).build(window, cx)
                        })
                    })
                    .child(content)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::app_card::press_card_key;
    use gpui::{AppContext as _, Context, Render, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::cell::RefCell;

    #[gpui::test]
    fn round_two_segmented_controls_skip_disabled_options_and_activate_once(
        cx: &mut TestAppContext,
    ) {
        struct TestOptions(Rc<RefCell<Vec<&'static str>>>);
        impl Render for TestOptions {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let events = self.0.clone();
                SegmentedControl::new(
                    "settings-style-test",
                    "system",
                    vec![
                        SegmentedOption::new("system", "System"),
                        SegmentedOption::new("disabled", "Disabled").disabled(true),
                        SegmentedOption::new("dark", "Dark"),
                    ],
                    move |value, _, _| events.borrow_mut().push(*value),
                )
                .variant(SegmentedVariant::Inset)
            }
        }
        let events = Rc::new(RefCell::new(Vec::new()));
        let handle = cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            cx.open_window(Default::default(), |window, cx| {
                let v = cx.new(|_| TestOptions(events.clone()));
                cx.new(|cx| Root::new(v, window, cx))
            })
            .unwrap()
        });
        let mut window = VisualTestContext::from_window(handle.into(), cx);
        window.update(|window, cx| window.draw(cx).clear(cx));
        for (navigation, key) in [("tab", "enter"), ("tab", "space"), ("shift-tab", "space")] {
            press_card_key(&mut window, navigation);
            press_card_key(&mut window, key);
        }
        assert_eq!(*events.borrow(), ["system", "dark", "system"]);
    }
}
