//! 设置页的行与控件：一行一个标题配一组控件，说明收进提示图标，明细收进展开区。
//! 布局规则见 `docs/adr/0040-neutral-flat-interface.md`，与 Tauri 端 `SettingsRow.tsx` 一致。

use crate::assets::YeziIcon;
use crate::components::{
    apply_flyout_items, status_icon, CountBadge, FlyoutMenu, FlyoutMenuItem, InlineNotice,
};
use crate::i18n::{t, Locale};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, transparent_black, Anchor, AnyElement, App, ClickEvent,
    Div, ElementId, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_component::input::{Input, InputState};
use gpui_component::switch::Switch;
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Side, Sizable as _};
use std::rc::Rc;

/// 卡片左右内边距，标题、行文字与分隔线都以此对齐。
const INSET: f32 = 16.0;

/// 设置分组：卡片外的小标题加一张无描边卡片。`highlighted` 用于深链定位后的描边提示。
pub(super) fn settings_section(
    id: &'static str,
    title: impl Into<SharedString>,
    highlighted: bool,
    theme: &YeziTheme,
    rows: impl IntoElement,
) -> AnyElement {
    let palette = &theme.palette;
    v_flex()
        .id(id)
        .w_full()
        .gap(px(6.0))
        .child(
            div()
                .px(px(INSET))
                .text_size(theme.typography.sm)
                .font_weight(FONT_WEIGHT_MEDIUM)
                .text_color(palette.text_secondary)
                .child(title.into()),
        )
        .child(
            v_flex()
                .relative()
                .w_full()
                .rounded(theme.radii.xl)
                .bg(palette.bg_card)
                .when(highlighted, |card| card.child(highlight_ring(theme)))
                .child(rows),
        )
        .into_any_element()
}

/// 深链目标的描边，浮在内容下方，不改变行的尺寸。父元素须为 `relative`。
pub(super) fn highlight_ring(theme: &YeziTheme) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(theme.radii.xl)
        .border_1()
        .border_color(theme.palette.border_nav_active)
}

/// 卡片底部的操作结果。
pub(super) fn settings_notice(tone: NoticeTone, text: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .px(px(INSET))
        .pt(px(2.0))
        .pb(px(10.0))
        .child(InlineNotice::new(tone, text))
}

/// 明细区的次要文字。
pub(super) fn settings_note(text: impl Into<SharedString>, theme: &YeziTheme) -> Div {
    div()
        .text_size(theme.typography.sm)
        .text_color(theme.palette.text_secondary)
        .child(text.into())
}

/// 明细区末尾靠右的一排按钮。
pub(super) fn settings_actions() -> Div {
    h_flex().w_full().flex_wrap().justify_end().gap(px(8.0))
}

/// 设置行。卡片内除首行外，顶部都有一条与文字对齐的分隔线。
#[derive(IntoElement)]
pub(super) struct SettingsRow {
    title: SharedString,
    hint: Option<SharedString>,
    count: usize,
    first: bool,
    status: Vec<AnyElement>,
    controls: Vec<(bool, AnyElement)>,
    details: Vec<AnyElement>,
}

impl SettingsRow {
    pub(super) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            hint: None,
            count: 0,
            first: false,
            status: Vec::new(),
            controls: Vec::new(),
            details: Vec::new(),
        }
    }

    /// 卡片首行，不画分隔线。
    pub(super) fn first(mut self) -> Self {
        self.first = true;
        self
    }

    /// 补充说明，收在标题右侧的图标里，悬停时显示。
    pub(super) fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// 标题角标，为 0 时不显示。
    pub(super) fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    /// 标题下方的状态或操作结果。
    pub(super) fn status(mut self, status: impl IntoElement) -> Self {
        self.status.push(status.into_any_element());
        self
    }

    /// 右侧控件。
    pub(super) fn control(mut self, control: impl IntoElement) -> Self {
        self.controls.push((false, control.into_any_element()));
        self
    }

    /// 右侧的图标按钮：相邻图标靠紧，行尾图标的图形与其他控件的右边缘对齐。
    pub(super) fn icon_button(mut self, button: SettingsButton) -> Self {
        self.controls.push((true, button.into_any_element()));
        self
    }

    /// 展开后的明细，另起一行并占满宽度。
    pub(super) fn details(mut self, details: impl IntoElement) -> Self {
        self.details.push(details.into_any_element());
        self
    }
}

impl RenderOnce for SettingsRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let ends_with_icon = self.controls.last().is_some_and(|(is_icon, _)| *is_icon);
        let mut controls = h_flex()
            .min_w_0()
            .justify_end()
            .when(ends_with_icon, |row| row.mr(px(-7.0)));
        let mut previous = None;
        for (is_icon, control) in self.controls {
            let gap = match previous {
                None => 0.0,
                Some(true) if is_icon => 2.0,
                Some(_) => 8.0,
            };
            previous = Some(is_icon);
            controls = controls.child(div().min_w_0().ml(px(gap)).child(control));
        }

        v_flex()
            .relative()
            .w_full()
            .min_h(theme.control(44.0))
            .px(px(INSET))
            .py(px(6.0))
            .justify_center()
            .when(!self.first, |row| {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(INSET))
                        .right(px(INSET))
                        .h(px(1.0))
                        .bg(palette.border_subtle),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .min_h(theme.control(32.0))
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(120.0))
                            .gap(px(2.0))
                            .child(
                                h_flex()
                                    .gap(px(6.0))
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child(self.title)
                                    .child(CountBadge::new(self.count).hide_zero(true))
                                    .when_some(self.hint, |row, hint| {
                                        row.child(settings_hint(hint, theme))
                                    }),
                            )
                            .children(self.status),
                    )
                    .child(controls),
            )
            .when(!self.details.is_empty(), |row| {
                row.child(
                    v_flex()
                        .w_full()
                        .gap(px(8.0))
                        .pt(px(2.0))
                        .pb(px(6.0))
                        .children(self.details),
                )
            })
    }
}

fn settings_hint(text: SharedString, theme: &YeziTheme) -> impl IntoElement {
    let palette = &theme.palette;
    let hover = palette.text_primary;
    div()
        .id("settings-hint")
        .role(gpui::Role::Note)
        .aria_label(text.clone())
        .text_color(palette.text_tertiary)
        .hover(move |style| style.text_color(hover))
        .tooltip(move |window, cx| {
            Tooltip::new(text.clone())
                .max_w(px(300.0))
                .build(window, cx)
        })
        .child(Icon::new(YeziIcon::Info).size(px(13.0)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonTone {
    Fill,
    Primary,
    Danger,
    Ghost,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 设置行的按钮，28px 高。主要动作用文字按钮，次要动作用只有图标的按钮。
#[derive(IntoElement)]
pub(super) struct SettingsButton {
    id: ElementId,
    label: SharedString,
    accessibility_label: Option<SharedString>,
    icon: Option<YeziIcon>,
    trailing_icon: Option<YeziIcon>,
    tone: ButtonTone,
    icon_only: bool,
    in_field: bool,
    expanded: Option<bool>,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl SettingsButton {
    pub(super) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            accessibility_label: None,
            icon: None,
            trailing_icon: None,
            tone: ButtonTone::Fill,
            icon_only: false,
            in_field: false,
            expanded: None,
            disabled: false,
            on_click: None,
        }
    }

    /// 只显示图标的按钮，名称在悬停时给出。
    pub(super) fn icon_only(
        id: impl Into<ElementId>,
        icon: YeziIcon,
        label: impl Into<SharedString>,
    ) -> Self {
        let mut button = Self::new(id, label).icon(icon).ghost();
        button.icon_only = true;
        button
    }

    /// 展开或收起明细。
    pub(super) fn disclosure(id: impl Into<ElementId>, open: bool, locale: Locale) -> Self {
        let (icon, label) = if open {
            (YeziIcon::ChevronUp, "common.collapse")
        } else {
            (YeziIcon::ChevronDown, "common.expand")
        };
        let mut button = Self::icon_only(id, icon, t(locale, label));
        button.expanded = Some(open);
        button
    }

    /// 界面上只写动作名时，给读屏软件的完整名称。
    pub(super) fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub(super) fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(super) fn trailing_icon(mut self, icon: YeziIcon) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    pub(super) fn primary(mut self) -> Self {
        self.tone = ButtonTone::Primary;
        self
    }

    pub(super) fn danger(mut self) -> Self {
        self.tone = ButtonTone::Danger;
        self
    }

    pub(super) fn ghost(mut self) -> Self {
        self.tone = ButtonTone::Ghost;
        self
    }

    pub(super) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(super) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for SettingsButton {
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
        let focus = palette.brand_primary;
        // 输入框内的按钮比输入框矮一圈，悬停底色不会盖住输入框的边缘。
        let height = theme.control(if self.in_field { 24.0 } else { 28.0 });
        let selector = self.id.to_string();
        // 展开箭头不需要提示：方向已经说明了作用，展开状态由读屏标签给出。
        let tooltip = (self.icon_only && self.expanded.is_none()).then(|| self.label.clone());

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
                    button.px(px(8.0)).gap(px(4.0))
                }
            })
            .justify_center()
            .rounded(theme.radii.sm)
            .bg(bg)
            .border_1()
            .border_color(transparent_black())
            .text_size(theme.typography.sm)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .text_color(text)
            .whitespace_nowrap()
            .when(self.disabled, |button| button.opacity(0.45))
            .when(!self.disabled, |button| {
                button
                    .tab_index(0)
                    .focus_visible(move |style| style.border_color(focus))
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg).text_color(hover_text))
                    .when_some(self.on_click, |button, handler| button.on_click(handler))
            })
            .when_some(tooltip, |button, text| {
                button.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
            })
            .when_some(self.icon, |button, icon| {
                button.child(status_icon(icon, px(13.0), None))
            })
            .when(!self.icon_only, |button| button.child(self.label))
            .when_some(self.trailing_icon, |button, icon| {
                button.child(status_icon(icon, px(13.0), None))
            })
    }
}

/// 开关：用于只有开和关两种取值的设置。
pub(super) fn settings_switch(
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    theme: &YeziTheme,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div().debug_selector(|| id.into()).child(
        Switch::new(id)
            .checked(checked)
            .disabled(disabled)
            .color(theme.palette.brand_primary)
            .accessibility_label(label)
            .on_change(on_change),
    )
}

/// 下拉选项：取值、名称与可选图标。
pub(super) type SelectOption = (&'static str, SharedString, Option<YeziIcon>);

type SelectHandler = Rc<dyn Fn(&&'static str, &mut Window, &mut App)>;

/// 下拉选择：平时只显示当前值，点开才列出全部选项。
#[derive(IntoElement)]
pub(super) struct SettingsSelect {
    id: &'static str,
    label: SharedString,
    active: &'static str,
    options: Vec<SelectOption>,
    on_select: SelectHandler,
}

impl SettingsSelect {
    pub(super) fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        active: &'static str,
        options: Vec<SelectOption>,
        on_select: impl Fn(&&'static str, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            active,
            options,
            on_select: Rc::new(on_select),
        }
    }
}

impl RenderOnce for SettingsSelect {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (current, icon) = self
            .options
            .iter()
            .find(|(value, ..)| *value == self.active)
            .map(|(_, label, icon)| (label.clone(), *icon))
            .unwrap_or_default();
        let trigger = Button::new(self.id)
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(palette.text_secondary)
                    .hover_foreground(palette.text_primary)
                    .hover(palette.bg_fill_control_hover)
                    .active(palette.bg_fill_control_hover),
            )
            .xsmall()
            .h(theme.control(28.0))
            .px(px(8.0))
            .rounded(theme.radii.sm)
            .bg(palette.bg_fill_control)
            .accessibility_label(format!("{}: {current}", self.label))
            .debug_selector(|| self.id.into())
            .child(
                h_flex()
                    .gap(px(4.0))
                    .text_size(theme.typography.sm)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .when_some(icon, |row, icon| row.child(Icon::new(icon).size(px(13.0))))
                    .child(current)
                    .child(
                        Icon::new(YeziIcon::ChevronDown)
                            .size(px(13.0))
                            .text_color(palette.text_tertiary),
                    ),
            );
        let active = self.active;
        let items: Vec<_> = self
            .options
            .into_iter()
            .map(|(value, label, icon)| {
                let on_select = Rc::clone(&self.on_select);
                let item = FlyoutMenuItem::action(label, move |_, window, cx| {
                    if value != active {
                        on_select(&value, window, cx);
                    }
                })
                .checked(value == active);
                match icon {
                    Some(icon) => item.icon(icon),
                    None => item,
                }
            })
            .collect();
        FlyoutMenu::new(trigger)
            .anchor(Anchor::TopRight)
            .builder(move |menu, _, _| apply_flyout_items(menu.check_side(Side::Right), &items))
    }
}

/// 不带外框的输入区，内边距与底色由外层容器决定，字号与按钮一致。
pub(super) fn bare_input(input: &Entity<InputState>, theme: &YeziTheme) -> Input {
    Input::new(input)
        .appearance(false)
        .cleanable(false)
        .px(px(0.0))
        .text_size(theme.typography.sm)
}

/// 输入框：输入区与图标动作共用一块浅填充底。
#[derive(IntoElement)]
pub(super) struct SettingsField {
    input: Entity<InputState>,
    label: SharedString,
    disabled: bool,
    full_width: bool,
    actions: Vec<SettingsButton>,
}

impl SettingsField {
    pub(super) fn new(input: &Entity<InputState>, label: impl Into<SharedString>) -> Self {
        Self {
            input: input.clone(),
            label: label.into(),
            disabled: false,
            full_width: false,
            actions: Vec::new(),
        }
    }

    pub(super) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(super) fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// 输入框右侧的动作。
    pub(super) fn action(mut self, mut button: SettingsButton) -> Self {
        button.in_field = true;
        self.actions.push(button);
        self
    }
}

impl RenderOnce for SettingsField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let hover = palette.bg_fill_control_hover;
        h_flex()
            .h(theme.control(28.0))
            .map(|field| {
                if self.full_width {
                    field.w_full()
                } else {
                    field.w(theme.space(300.0)).max_w_full()
                }
            })
            .rounded(theme.radii.sm)
            .bg(palette.bg_fill_control)
            .border_1()
            .border_color(if focused {
                palette.brand_primary
            } else {
                transparent_black()
            })
            .hover(move |style| style.bg(hover))
            .text_size(theme.typography.sm)
            .child(
                div().flex_1().min_w_0().px(px(8.0)).child(
                    bare_input(&self.input, theme)
                        .disabled(self.disabled)
                        .aria_label(self.label),
                ),
            )
            .child(h_flex().flex_shrink_0().pr(px(1.0)).children(self.actions))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::app_card::press_card_key;
    use crate::theme;
    use gpui::{AppContext as _, Context, Modifiers, Render, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::cell::RefCell;

    type Log = Rc<RefCell<Vec<&'static str>>>;

    fn draw(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn open<V: Render>(cx: &mut TestAppContext, view: V) -> VisualTestContext {
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            let view = cx.new(|_| view);
            Root::new(view, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        draw(&mut vcx);
        vcx
    }

    #[gpui::test]
    fn buttons_take_keyboard_focus_and_skip_disabled(cx: &mut TestAppContext) {
        struct Buttons(Log);
        impl Render for Buttons {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                h_flex().children([("first", false), ("disabled", true), ("last", false)].map(
                    |(id, disabled)| {
                        let events = self.0.clone();
                        SettingsButton::new(id, id)
                            .disabled(disabled)
                            .on_click(move |_, _, _| events.borrow_mut().push(id))
                    },
                ))
            }
        }
        let events = Log::default();
        let mut vcx = open(cx, Buttons(events.clone()));
        for (navigation, key) in [("tab", "enter"), ("tab", "space"), ("shift-tab", "space")] {
            press_card_key(&mut vcx, navigation);
            press_card_key(&mut vcx, key);
        }
        assert_eq!(*events.borrow(), ["first", "last", "first"]);
    }

    #[gpui::test]
    fn select_reports_only_a_different_value(cx: &mut TestAppContext) {
        struct Select(Log);
        impl Render for Select {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let events = self.0.clone();
                SettingsSelect::new(
                    "select",
                    "字号",
                    "b",
                    vec![("a", "甲".into(), None), ("b", "乙".into(), None)],
                    move |value, _, _| events.borrow_mut().push(*value),
                )
            }
        }
        let events = Log::default();
        let mut vcx = open(cx, Select(events.clone()));
        // The menu opens on no item: the first Down lands on 甲, the second on the active 乙.
        for (downs, expected) in [(2, &[][..]), (1, &["a"][..])] {
            let trigger = vcx.debug_bounds("select").unwrap().center();
            vcx.simulate_click(trigger, Modifiers::none());
            draw(&mut vcx);
            for _ in 0..downs {
                press_card_key(&mut vcx, "down");
            }
            press_card_key(&mut vcx, "enter");
            draw(&mut vcx);
            assert_eq!(*events.borrow(), expected);
        }
    }

    #[gpui::test]
    fn trailing_icons_and_buttons_end_on_the_same_edge(cx: &mut TestAppContext) {
        struct Rows;
        impl Render for Rows {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                v_flex()
                    .w(px(600.0))
                    .child(
                        SettingsRow::new("一")
                            .first()
                            .control(SettingsButton::new("text", "导出")),
                    )
                    .child(
                        SettingsRow::new("二")
                            .icon_button(SettingsButton::icon_only("sync", YeziIcon::Zap, "同步"))
                            .icon_button(SettingsButton::disclosure("open", false, Locale::ZhCn)),
                    )
            }
        }
        let mut vcx = open(cx, Rows);
        let [text, sync, open] = ["text", "sync", "open"].map(|id| vcx.debug_bounds(id).unwrap());
        assert_eq!(text.right(), px(600.0 - INSET));
        // The 28px button overhangs so that its centered 13px glyph meets the edge.
        assert_eq!(open.right(), text.right() + px(7.0));
        assert_eq!(open.left() - sync.right(), px(2.0));
        assert!(open.top() > text.bottom());
    }
}
