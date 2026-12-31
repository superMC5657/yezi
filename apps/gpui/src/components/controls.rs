//! 行内按钮与无框输入区，设置页、「我的应用」和收录页共用。

use crate::assets::YeziIcon;
use crate::components::{copy_icon, status_icon, RevealOnFocus as _};
use crate::i18n::{t, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, transparent_black, AnyElement, App, ClickEvent,
    ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::{Scrollbar, ScrollbarMode};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, Icon, Selectable, Sizable as _};

/// 表单里输入框与下拉的统一高度，标准像素。
pub(crate) const FORM_CONTROL_HEIGHT: f32 = 34.0;

/// 勾选标记仅负责绘制，焦点、选择状态与点击事件由整行承载。
pub(crate) fn selection_checkbox(checked: bool, disabled: bool, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    h_flex()
        .w(px(15.0))
        .h(px(15.0))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.radii.xs)
        .border_1()
        .border_color(if checked && !disabled {
            palette.brand_primary
        } else {
            palette.border_default
        })
        .bg(if checked && !disabled {
            palette.brand_primary
        } else if checked {
            palette.bg_fill_control
        } else {
            palette.bg_input
        })
        .when(checked, |b| {
            b.child(
                Icon::new(YeziIcon::Check)
                    .size(px(10.0))
                    .text_color(if disabled {
                        palette.text_tertiary
                    } else {
                        palette.btn_primary_text
                    }),
            )
        })
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonTone {
    Fill,
    Primary,
    Warning,
    Danger,
    Ghost,
}

/// 按钮高度跟随所在位置：输入框内 24px，行内 28px，弹窗底部 30px。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonSize {
    InField,
    Inline,
    Dialog,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 按钮，默认 28px 高。主要动作用文字按钮，次要动作用只有图标的按钮。
#[derive(IntoElement)]
pub(crate) struct ActionButton {
    id: ElementId,
    label: SharedString,
    accessibility_label: Option<SharedString>,
    icon: Option<YeziIcon>,
    icon_color: Option<gpui::Hsla>,
    tile: Option<gpui::Hsla>,
    trailing_icon: Option<YeziIcon>,
    copied: bool,
    tone: ButtonTone,
    icon_only: bool,
    size: ButtonSize,
    tooltip: Option<SharedString>,
    expanded: Option<bool>,
    held: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
    focus_handle: Option<gpui::FocusHandle>,
}

impl ActionButton {
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            accessibility_label: None,
            icon: None,
            icon_color: None,
            tile: None,
            trailing_icon: None,
            copied: false,
            tone: ButtonTone::Fill,
            icon_only: false,
            size: ButtonSize::Inline,
            tooltip: None,
            expanded: None,
            held: false,
            disabled: false,
            on_click: None,
            focus_handle: None,
        }
    }

    /// 只显示图标的按钮，名称在悬停时给出。
    pub(crate) fn icon_only(
        id: impl Into<ElementId>,
        icon: YeziIcon,
        label: impl Into<SharedString>,
    ) -> Self {
        let label = label.into();
        let mut button = Self::new(id, label.clone())
            .icon(icon)
            .ghost()
            .tooltip(label);
        button.icon_only = true;
        button
    }

    /// 展开或收起明细。箭头方向已经说明作用，名称只给读屏软件。
    pub(crate) fn disclosure(id: impl Into<ElementId>, open: bool, locale: Locale) -> Self {
        let (icon, label) = if open {
            (YeziIcon::ChevronUp, "common.collapse")
        } else {
            (YeziIcon::ChevronDown, "common.expand")
        };
        let mut button = Self::icon_only(id, icon, t(locale, label));
        button.tooltip = None;
        button.expanded = Some(open);
        button
    }

    /// 打开期间保持按下外观的开关，如更新日志。
    pub(crate) fn toggled(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self.held = open;
        self
    }

    pub(crate) fn track_focus(mut self, handle: &gpui::FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    pub(crate) fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// 放在输入框内：比输入框矮一圈，悬停底色不会盖住输入框的边缘。
    pub(crate) fn in_field(mut self) -> Self {
        self.size = ButtonSize::InField;
        self
    }

    /// 放在弹窗底部。
    pub(crate) fn in_dialog(mut self) -> Self {
        self.size = ButtonSize::Dialog;
        self
    }

    /// 界面上只写动作名时，给读屏软件的完整名称。
    pub(crate) fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub(crate) fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 复制按钮：成功后图标换成对勾，配合 `CopyMark` 使用。
    pub(crate) fn copy(mut self, copied: bool, locale: Locale) -> Self {
        self.icon = Some(YeziIcon::Copy);
        self.copied = copied;
        if copied {
            self.accessibility_label = Some(t(locale, "common.copied").into());
        }
        self
    }

    /// 图标自身带状态时使用，例如已点亮的星标。
    pub(crate) fn icon_color(mut self, color: gpui::Hsla) -> Self {
        self.icon_color = Some(color);
        self
    }

    /// 图标画成插件的色块。颜色只标识插件，名称仍由文字给出。
    pub(crate) fn tile(mut self, color: gpui::Hsla) -> Self {
        self.tile = Some(color);
        self
    }

    pub(crate) fn trailing_icon(mut self, icon: YeziIcon) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    pub(crate) fn primary(mut self) -> Self {
        self.tone = ButtonTone::Primary;
        self
    }

    /// 确认退回一类可以重来的操作。
    pub(crate) fn warning(mut self) -> Self {
        self.tone = ButtonTone::Warning;
        self
    }

    pub(crate) fn danger(mut self) -> Self {
        self.tone = ButtonTone::Danger;
        self
    }

    pub(crate) fn ghost(mut self) -> Self {
        self.tone = ButtonTone::Ghost;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

/// 作为浮层的触发按钮时，浮层打开期间保持按下外观。
impl Selectable for ActionButton {
    fn selected(self, selected: bool) -> Self {
        self.toggled(selected)
    }

    fn is_selected(&self) -> bool {
        self.held
    }
}

impl RenderOnce for ActionButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (bg, text, hover_bg, hover_text) = match self.tone {
            ButtonTone::Fill => (
                palette.bg_fill_control,
                palette.text_secondary,
                palette.bg_fill_control_hover,
                palette.text_primary,
            ),
            ButtonTone::Primary => (
                palette.btn_primary_bg,
                palette.btn_primary_text,
                palette.btn_primary_hover,
                palette.btn_primary_text,
            ),
            ButtonTone::Warning => (
                palette.status_warning_bg,
                palette.status_warning,
                palette.status_warning_bg,
                palette.status_warning,
            ),
            ButtonTone::Danger => (
                palette.status_danger_bg,
                palette.status_danger,
                palette.status_danger_bg,
                palette.status_danger,
            ),
            ButtonTone::Ghost => (
                transparent_black(),
                palette.text_secondary,
                palette.bg_fill_control,
                palette.text_primary,
            ),
        };
        let (bg, text) = if self.held {
            (hover_bg, hover_text)
        } else {
            (bg, text)
        };
        let focus = palette.focus_ring;
        let (height, inset, font) = match self.size {
            ButtonSize::InField => (24.0, 8.0, theme.typography.sm),
            ButtonSize::Inline => (28.0, 8.0, theme.typography.sm),
            ButtonSize::Dialog => (30.0, 12.0, theme.typography.base),
        };
        let height = theme.control(height);
        let selector = self.id.to_string();
        let icon = self.icon.map(|icon| {
            if self.copied {
                copy_icon(true, icon, px(13.0), cx).into_any_element()
            } else if let Some(color) = self.tile {
                icon_tile(icon, Some(color), theme.space(18.0), px(12.0), theme).into_any_element()
            } else {
                status_icon(icon, px(13.0), self.icon_color)
            }
        });

        h_flex()
            .debug_selector(move || selector)
            .id(self.id)
            .role(gpui::Role::Button)
            .aria_label(
                self.accessibility_label
                    .unwrap_or_else(|| self.label.clone()),
            )
            .when_some(self.expanded, |button, open| button.aria_expanded(open))
            .flex_shrink_0()
            .h(height)
            .map(|button| {
                if self.icon_only {
                    button.w(height)
                } else {
                    button.px(px(inset)).gap(px(4.0))
                }
            })
            .justify_center()
            .rounded(theme.radii.sm)
            .bg(bg)
            .border_1()
            .border_color(transparent_black())
            .text_size(font)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .text_color(text)
            .whitespace_nowrap()
            // 点击后转为停用时焦点仍留在按钮上，否则 Esc 等按键送不到所在的弹窗
            .focusable()
            .when_some(self.focus_handle.as_ref(), |button, handle| {
                button.track_focus(handle)
            })
            .when(self.disabled, |button| button.tab_stop(false).opacity(0.45))
            .when(!self.disabled, |button| {
                button
                    .tab_index(0)
                    .focus_visible(move |style| style.border_color(focus))
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg).text_color(hover_text))
                    .when_some(self.on_click, |button, handler| button.on_click(handler))
            })
            .when_some(self.tooltip, |button, text| {
                button.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
            })
            .children(icon)
            .when(!self.icon_only, |button| button.child(self.label))
            .when_some(self.trailing_icon, |button, icon| {
                button.child(status_icon(icon, px(13.0), None))
            })
            .reveal_on_focus()
    }
}

/// 插件图标：标识色的图形放在同色淡底的圆角方块上。没有标识色时整块为灰色，用于停用的插件。
pub(crate) fn icon_tile(
    icon: YeziIcon,
    tone: Option<gpui::Hsla>,
    side: gpui::Pixels,
    glyph: gpui::Pixels,
    theme: &YeziTheme,
) -> gpui::Div {
    let palette = &theme.palette;
    let (bg, color) = match tone {
        // 图形往正文色靠一点，深浅主题下都看得清
        Some(tone) => (
            tone.opacity(0.17),
            tone.blend(palette.text_primary.opacity(0.25)),
        ),
        None => (palette.bg_fill_control, palette.text_tertiary),
    };
    h_flex()
        .flex_shrink_0()
        .justify_center()
        .size(side)
        .rounded(side * 0.26)
        .bg(bg)
        .child(status_icon(icon, glyph, Some(color)))
}

/// 与 [`ActionButton`] 填充外观一致的菜单触发按钮；菜单组件只接受组件库的按钮。
pub(crate) fn fill_menu_trigger(
    id: &'static str,
    icon: YeziIcon,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let label = label.into();
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(palette.text_secondary)
                .hover_foreground(palette.text_primary)
                .hover(palette.bg_fill_control_hover)
                .active(palette.bg_fill_control_hover),
        )
        .h(theme.control(28.0))
        .px(px(8.0))
        .rounded(theme.radii.sm)
        .bg(palette.bg_fill_control)
        .border_1()
        .border_color(transparent_black())
        .small()
        .icon(Icon::new(icon).size(px(13.0)))
        .accessibility_label(label.clone())
        // 组件库的 `label` 固定用自己的字号，这里直接放文字
        .child(div().text_size(theme.typography.sm).child(label))
}

/// 常驻竖向滚动条浮层：内容放得下时不显示。放在滚动区域外、`relative` 的容器里。
pub(crate) fn render_vertical_scrollbar(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .child(
            Scrollbar::vertical(scroll_handle)
                .id(id)
                .mode(ScrollbarMode::Always)
                .viewport_from_layout()
                .styles(|styles| {
                    styles
                        .thumb(|s| s.radius(px(3.0)))
                        .thumb_hover(|s| s.radius(px(4.0)))
                        .thumb_active(|s| s.radius(px(4.0)))
                }),
        )
        .into_any_element()
}

/// 不带外框的输入区，内边距与底色由外层容器决定，字号与按钮一致。
pub(crate) fn bare_input(input: &Entity<InputState>, theme: &YeziTheme) -> Input {
    Input::new(input)
        .appearance(false)
        .cleanable(false)
        .px(px(0.0))
        .text_size(theme.typography.sm)
}
