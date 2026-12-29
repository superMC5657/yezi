//! 设置页与收录页共用的行与控件：一行一个标题配一组控件，说明收进提示图标，明细收进展开区。
//! 布局规则见 `docs/adr/0040-neutral-flat-interface.md`，与 Tauri 端 `SettingsRow.tsx` 一致。

use crate::assets::YeziIcon;
use crate::components::controls::FORM_CONTROL_HEIGHT;
use crate::components::flyout_menu::FloatingSurface as _;
use crate::components::{
    bare_input, ActionButton, CountBadge, FlyoutMenu, FlyoutMenuItem, InlineNotice,
    RevealOnFocus as _,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    anchored, canvas, deferred, div, point, prelude::FluentBuilder as _, px, size,
    transparent_black, Anchor, AnyElement, App, AvailableSpace, Div, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_component::input::InputState;
use gpui_component::switch::Switch;
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, FocusableExt as _, Icon, Sizable as _};
use std::rc::Rc;

/// 卡片左右内边距，标题、行文字与分隔线都以此对齐。
pub(crate) const INSET: f32 = 16.0;
/// 说明文字超过此宽度时换行。
const HINT_MAX_WIDTH: f32 = 300.0;

/// 承载若干行的无描边卡片。
pub(crate) fn settings_card(theme: &YeziTheme) -> Div {
    v_flex()
        .relative()
        .w_full()
        .rounded(theme.radii.xl)
        .bg(theme.palette.bg_card)
}

/// 设置分组：卡片外的小标题加一张无描边卡片。`highlighted` 用于深链定位后的描边提示。
pub(crate) fn settings_section(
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
            settings_card(theme)
                .when(highlighted, |card| card.child(highlight_ring(theme)))
                .child(rows),
        )
        .into_any_element()
}

/// 深链目标的描边，浮在内容下方，不改变行的尺寸。父元素须为 `relative`。
pub(crate) fn highlight_ring(theme: &YeziTheme) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(theme.radii.xl)
        .border_1()
        .border_color(theme.palette.border_nav_active)
}

/// 卡片底部的操作结果。
pub(crate) fn settings_notice(tone: NoticeTone, text: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .px(px(INSET))
        .pt(px(2.0))
        .pb(px(10.0))
        .child(InlineNotice::new(tone, text))
}

/// 明细区的次要文字。
pub(crate) fn settings_note(text: impl Into<SharedString>, theme: &YeziTheme) -> Div {
    div()
        .text_size(theme.typography.sm)
        .text_color(theme.palette.text_secondary)
        .child(text.into())
}

/// 明细区末尾靠右的一排按钮。
pub(crate) fn settings_actions() -> Div {
    h_flex().w_full().flex_wrap().justify_end().gap(px(8.0))
}

/// 设置行。卡片内除首行外，顶部都有一条与文字对齐的分隔线。
#[derive(IntoElement)]
pub(crate) struct SettingsRow {
    title: SharedString,
    hint: Option<SharedString>,
    count: usize,
    first: bool,
    status: Vec<AnyElement>,
    controls: Vec<(bool, AnyElement)>,
    details: Vec<AnyElement>,
}

impl SettingsRow {
    pub(crate) fn new(title: impl Into<SharedString>) -> Self {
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
    pub(crate) fn first(mut self) -> Self {
        self.first = true;
        self
    }

    /// 补充说明，收在标题右侧的图标里，悬停或键盘聚焦时显示。
    pub(crate) fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// 标题角标，为 0 时不显示。
    pub(crate) fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    /// 标题下方的状态或操作结果。
    pub(crate) fn status(mut self, status: impl IntoElement) -> Self {
        self.status.push(status.into_any_element());
        self
    }

    /// 右侧控件。
    pub(crate) fn control(mut self, control: impl IntoElement) -> Self {
        self.controls.push((false, control.into_any_element()));
        self
    }

    /// 右侧的图标按钮：相邻图标靠紧，行尾图标的图形与其他控件的右边缘对齐。
    pub(crate) fn icon_button(mut self, button: ActionButton) -> Self {
        self.controls.push((true, button.into_any_element()));
        self
    }

    /// 展开后的明细，另起一行并占满宽度。
    pub(crate) fn details(mut self, details: impl IntoElement) -> Self {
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
                                        row.child(SettingsHint::new(hint))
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

/// 圆形控件外的焦点圈，与控件隔开 1px，底色再深也看得清。放在 `relative` 的容器里。
fn focus_halo(theme: &YeziTheme) -> Div {
    div()
        .absolute()
        .inset(px(-2.0))
        .rounded_full()
        .border_1()
        .border_color(theme.palette.focus_ring)
}

/// 标题旁的说明图标，悬停或键盘聚焦时显示文字。
#[derive(IntoElement)]
pub(crate) struct SettingsHint {
    text: SharedString,
}

impl SettingsHint {
    pub(crate) fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for SettingsHint {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // 同一页有多个说明图标，用文字区分各自的焦点
        let id = SharedString::from(format!("settings-hint:{}", self.text));
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_index(0).tab_stop(true)
            })
            .read(cx)
            .clone();
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let hover = palette.text_primary;
        let text = self.text.clone();
        div()
            .id(id)
            .debug_selector(|| "settings-hint".into())
            .track_focus(&focus)
            .role(gpui::Role::Note)
            .aria_label(self.text.clone())
            .relative()
            .text_color(if focused {
                palette.text_primary
            } else {
                palette.text_tertiary
            })
            .hover(move |style| style.text_color(hover))
            .tooltip(move |window, cx| {
                Tooltip::new(text.clone())
                    .max_w(px(HINT_MAX_WIDTH))
                    .build(window, cx)
            })
            .child(Icon::new(YeziIcon::Info).size(px(13.0)))
            .when(focused, |hint| {
                hint.child(focus_halo(theme)).child(hint_bubble(
                    div()
                        .debug_selector(|| "settings-hint-bubble".into())
                        .floating_surface(theme)
                        .max_w(px(HINT_MAX_WIDTH))
                        .px(px(10.0))
                        .py(px(6.0))
                        .text_size(theme.typography.sm)
                        .whitespace_normal()
                        .child(self.text),
                ))
            })
            .reveal_on_focus()
    }
}

/// 悬停提示只响应指针，键盘聚焦时由它显示。图标滚出可见区后不显示，免得气泡脱离图标贴在窗口边上。
fn hint_bubble(bubble: Div) -> impl IntoElement {
    canvas(
        move |icon, window, cx| {
            window.content_mask().bounds.intersects(&icon).then(|| {
                let mut bubble = deferred(
                    anchored()
                        .anchor(Anchor::BottomLeft)
                        .offset(point(px(-10.0), px(-6.0)))
                        .child(bubble),
                )
                .into_any_element();
                let space = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
                bubble.prepaint_as_root(icon.origin, space, window, cx);
                bubble
            })
        },
        |_, bubble, window, cx| {
            if let Some(mut bubble) = bubble {
                bubble.paint(window, cx);
            }
        },
    )
    .absolute()
    .size_full()
}

/// 开关：用于只有开和关两种取值的设置。
pub(crate) fn settings_switch(
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    theme: &YeziTheme,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    SwitchFrame {
        id,
        switch: Switch::new(id)
            .checked(checked)
            .disabled(disabled)
            .color(theme.palette.brand_primary)
            .accessibility_label(label)
            .focus_ring(false)
            .on_change(on_change),
    }
}

/// 组件库把焦点色画在开关自己的边上，会融进开启时的品牌色，所以改在外面画一圈。
#[derive(IntoElement)]
struct SwitchFrame {
    id: &'static str,
    switch: Switch,
}

impl RenderOnce for SwitchFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let focus = window
            .use_keyed_state(SharedString::from(format!("{id}-frame")), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let focused = focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        div()
            .debug_selector(move || id.into())
            .track_focus(&focus)
            .relative()
            .child(self.switch)
            .when(focused, |frame| {
                frame.child(
                    focus_halo(YeziTheme::global(cx))
                        .debug_selector(move || format!("{id}-focus-halo")),
                )
            })
    }
}

/// 下拉选项：取值、名称与可选图标。
pub(crate) type SelectOption<T = &'static str> = (T, SharedString, Option<YeziIcon>);

type SelectHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// 下拉选择：平时只显示当前值，点开才列出全部选项。
#[derive(IntoElement)]
pub(crate) struct SettingsSelect<T: Clone + PartialEq + 'static = &'static str> {
    id: &'static str,
    label: SharedString,
    active: T,
    placeholder: SharedString,
    disabled: bool,
    form: bool,
    options: Vec<SelectOption<T>>,
    on_select: SelectHandler<T>,
}

impl<T: Clone + PartialEq + 'static> SettingsSelect<T> {
    pub(crate) fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        active: T,
        options: Vec<SelectOption<T>>,
        on_select: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            active,
            placeholder: SharedString::default(),
            disabled: false,
            form: false,
            options,
            on_select: Rc::new(on_select),
        }
    }

    /// 当前值不在选项里时显示的文字。
    pub(crate) fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// 用在表单里：与输入框同高并占满整列，菜单与它同宽。
    pub(crate) fn form(mut self) -> Self {
        self.form = true;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for SettingsSelect<T> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (current, icon) = self
            .options
            .iter()
            .find(|(value, ..)| *value == self.active)
            .map(|(_, label, icon)| (label.clone(), *icon))
            .unwrap_or((self.placeholder, None));
        let trigger = Button::new(self.id)
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(palette.text_secondary)
                    .hover_foreground(palette.text_primary)
                    .hover(palette.bg_fill_control_hover)
                    .active(palette.bg_fill_control_hover),
            )
            .disabled(self.disabled)
            .xsmall()
            .map(|trigger| {
                if self.form {
                    trigger
                        .w_full()
                        .h(theme.control(FORM_CONTROL_HEIGHT))
                        .px(px(9.0))
                        .rounded(theme.radii.lg)
                } else {
                    trigger
                        .h(theme.control(28.0))
                        .px(px(8.0))
                        .rounded(theme.radii.sm)
                }
            })
            .bg(palette.bg_fill_control)
            // 透明边框只供键盘焦点着色
            .border_1()
            .border_color(transparent_black())
            .accessibility_label(format!("{}: {current}", self.label))
            .debug_selector(|| self.id.into())
            .child(
                h_flex()
                    .gap(px(4.0))
                    .map(|label| {
                        if self.form {
                            label
                                .w_full()
                                .justify_between()
                                .text_size(theme.typography.base)
                                .text_color(palette.text_primary)
                        } else {
                            label
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_MEDIUM)
                        }
                    })
                    .when_some(icon, |row, icon| row.child(Icon::new(icon).size(px(13.0))))
                    .child(div().min_w_0().truncate().child(current))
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
                let checked = value == active;
                let item = FlyoutMenuItem::action(label, move |_, window, cx| {
                    if !checked {
                        on_select(&value, window, cx);
                    }
                })
                .checked(checked);
                match icon {
                    Some(icon) => item.icon(icon),
                    None => item,
                }
            })
            .collect();
        FlyoutMenu::new(trigger)
            .anchor(Anchor::TopRight)
            .when(self.form, FlyoutMenu::full_width)
            .items(items)
    }
}

/// 输入控件的浅填充底，聚焦时描边。
pub(crate) fn field_surface(focused: bool, theme: &YeziTheme) -> Div {
    let palette = &theme.palette;
    let hover = palette.bg_fill_control_hover;
    h_flex()
        .rounded(theme.radii.sm)
        .bg(palette.bg_fill_control)
        .border_1()
        .border_color(if focused {
            palette.focus_ring
        } else {
            transparent_black()
        })
        .hover(move |style| style.bg(hover))
        .text_size(theme.typography.sm)
}

/// 输入框：输入区与图标动作共用一块浅填充底。
#[derive(IntoElement)]
pub(crate) struct SettingsField {
    input: Entity<InputState>,
    label: SharedString,
    disabled: bool,
    readonly: bool,
    full_width: bool,
    form: bool,
    icon: Option<YeziIcon>,
    actions: Vec<ActionButton>,
}

impl SettingsField {
    pub(crate) fn new(input: &Entity<InputState>, label: impl Into<SharedString>) -> Self {
        Self {
            input: input.clone(),
            label: label.into(),
            disabled: false,
            readonly: false,
            full_width: false,
            form: false,
            icon: None,
            actions: Vec::new(),
        }
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub(crate) fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// 用在表单里：更高、字号更大，并占满整列。
    pub(crate) fn form(mut self) -> Self {
        self.form = true;
        self
    }

    /// 输入框左侧的图标，用于搜索框。
    pub(crate) fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 输入框右侧的动作。
    pub(crate) fn action(mut self, button: ActionButton) -> Self {
        self.actions.push(button.in_field());
        self
    }
}

impl RenderOnce for SettingsField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let theme = YeziTheme::global(cx);
        let input = bare_input(&self.input, theme)
            .disabled(self.disabled)
            .readonly(self.readonly)
            .aria_label(self.label);
        let (height, inset, input) = if self.form {
            (
                FORM_CONTROL_HEIGHT,
                9.0,
                input.text_size(theme.typography.base),
            )
        } else {
            (28.0, 8.0, input)
        };
        field_surface(focused, theme)
            .h(theme.control(height))
            .when(self.form, |field| field.rounded(theme.radii.lg))
            .map(|field| {
                if self.full_width || self.form {
                    field.w_full()
                } else {
                    field.w(theme.space(300.0)).max_w_full()
                }
            })
            .when_some(self.icon, |field, icon| {
                field.child(
                    div().flex_shrink_0().pl(px(inset)).child(
                        Icon::new(icon)
                            .size(px(13.0))
                            .text_color(theme.palette.text_tertiary),
                    ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(if self.icon.is_some() { 6.0 } else { inset }))
                    .child(input),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .pr(px(if self.form { 4.0 } else { 1.0 }))
                    .children(self.actions),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::app_card::press_card_key;
    use crate::i18n::Locale;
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
                        ActionButton::new(id, id)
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
    fn each_hint_takes_keyboard_focus_and_shows_its_own_text(cx: &mut TestAppContext) {
        struct Rows;
        impl Render for Rows {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                v_flex().w(px(600.0)).pt(px(100.0)).children(
                    [("一", "短"), ("二", "明显更长的一段说明文字")].map(|(title, hint)| {
                        SettingsRow::new(title)
                            .hint(hint)
                            .control(ActionButton::new(title, title))
                    }),
                )
            }
        }
        let mut vcx = open(cx, Rows);
        let bubble = |vcx: &mut VisualTestContext| vcx.debug_bounds("settings-hint-bubble");
        assert!(bubble(&mut vcx).is_none());
        press_card_key(&mut vcx, "tab");
        let first = bubble(&mut vcx).expect("the first hint shows its text");
        press_card_key(&mut vcx, "tab");
        assert!(bubble(&mut vcx).is_none(), "the row's button has focus now");
        press_card_key(&mut vcx, "tab");
        let second = bubble(&mut vcx).expect("the second hint shows its text");
        assert!(second.top() > first.top() && second.size.width > first.size.width);
    }

    #[gpui::test]
    fn a_hint_scrolled_out_of_view_keeps_its_text_hidden(cx: &mut TestAppContext) {
        struct Clipped;
        impl Render for Clipped {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(600.0))
                    .h(px(100.0))
                    .overflow_hidden()
                    .child(
                        v_flex().children([("一", "可见"), ("二", "在裁剪区外")].map(
                            |(title, hint)| {
                                div()
                                    .h(px(200.0))
                                    .flex_shrink_0()
                                    .child(SettingsRow::new(title).hint(hint))
                            },
                        )),
                    )
            }
        }
        let mut vcx = open(cx, Clipped);
        press_card_key(&mut vcx, "tab");
        assert!(vcx.debug_bounds("settings-hint-bubble").is_some());
        press_card_key(&mut vcx, "tab");
        assert!(vcx.debug_bounds("settings-hint-bubble").is_none());
    }

    #[gpui::test]
    fn switch_focus_ring_keeps_a_gap_and_follows_the_keyboard(cx: &mut TestAppContext) {
        struct Switches;
        impl Render for Switches {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let theme = YeziTheme::global(cx);
                v_flex().p(px(20.0)).items_start().gap(px(20.0)).children(
                    ["one", "two"]
                        .map(|id| settings_switch(id, id, true, false, theme, |_, _, _| {})),
                )
            }
        }
        let mut vcx = open(cx, Switches);
        assert!(vcx.debug_bounds("one-focus-halo").is_none());
        press_card_key(&mut vcx, "tab");
        let (track, halo) = (
            vcx.debug_bounds("one").unwrap(),
            vcx.debug_bounds("one-focus-halo").unwrap(),
        );
        assert_eq!(halo.size.width - track.size.width, px(4.0));
        assert_eq!(halo.size.height - track.size.height, px(4.0));
        press_card_key(&mut vcx, "tab");
        assert!(vcx.debug_bounds("one-focus-halo").is_none());
        assert!(vcx.debug_bounds("two-focus-halo").is_some());
        let first = vcx.debug_bounds("one").unwrap().center();
        vcx.simulate_click(first, Modifiers::none());
        draw(&mut vcx);
        assert!(
            vcx.debug_bounds("one-focus-halo").is_none(),
            "a click shows no ring"
        );
    }

    #[gpui::test]
    fn form_select_fills_its_column_and_the_menu_matches_it(cx: &mut TestAppContext) {
        struct Column;
        impl Render for Column {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.0)).child(
                    SettingsSelect::new(
                        "select",
                        "分类",
                        "a",
                        vec![("a", "甲".into(), None), ("b", "乙".into(), None)],
                        |_, _, _| {},
                    )
                    .form(),
                )
            }
        }
        let mut vcx = open(cx, Column);
        let trigger = vcx.debug_bounds("select").unwrap();
        assert_eq!(trigger.size.width, px(320.0));
        assert_eq!(trigger.size.height, px(FORM_CONTROL_HEIGHT));
        vcx.simulate_click(trigger.center(), Modifiers::none());
        draw(&mut vcx);
        let menu = vcx.debug_bounds("flyout-menu").unwrap();
        assert_eq!(menu.size.width, trigger.size.width);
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
        // The menu opens on the active 乙; one Down wraps around to 甲.
        for (downs, expected) in [(0, &[][..]), (1, &["a"][..])] {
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
                            .control(ActionButton::new("text", "导出")),
                    )
                    .child(
                        SettingsRow::new("二")
                            .icon_button(ActionButton::icon_only("sync", YeziIcon::Zap, "同步"))
                            .icon_button(ActionButton::disclosure("open", false, Locale::ZhCn)),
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
