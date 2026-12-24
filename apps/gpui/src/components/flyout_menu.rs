//! 浮层：下拉菜单、内容自定的面板，以及它们共用的外观。

use crate::assets::YeziIcon;
use crate::components::CountBadge;
use crate::theme::motion::{EnterExt as _, ENTER_MENU};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, Anchor, AnyElement, App, AppContext as _, BoxShadow,
    ClickEvent, Context, DismissEvent, Div, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render,
    RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, StyleRefinement,
    Styled, Toggled, Window,
};
use gpui_base::actions::{Cancel, Confirm, SelectDown, SelectUp};
use gpui_component::button::Button;
use gpui_component::popover::{Popover, PopoverState};
use gpui_component::{h_flex, v_flex, Icon, Selectable};
use std::cell::Cell;
use std::rc::Rc;

type ClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type OpenChangeCallback = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type PopoverContentFn =
    Rc<dyn Fn(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> AnyElement>;

/// 沿用组件库给菜单绑定的按键：上下、回车、Esc。
const MENU_KEY_CONTEXT: &str = "PopupMenu";
/// 浮层与触发元素的间距。
const FLYOUT_OFFSET: Pixels = px(6.0);
/// 菜单的内边距。加上菜单项的圆角即外框的圆角，两者同心。
const MENU_PADDING: Pixels = px(4.0);
const MENU_MAX_HEIGHT: f32 = 400.0;
const MENU_MAX_WIDTH: f32 = 480.0;

/// 浮层外观：底色比卡片亮一档，轮廓靠 1px 环线与投影，不加描边。
pub(crate) trait FloatingSurface: Styled + Sized {
    fn floating_surface(self, theme: &YeziTheme) -> Self {
        let palette = &theme.palette;
        // 与 `--shadow-popover` 同形；GPUI 的模糊值是标准差，取 CSS 的一半。
        let ring =
            BoxShadow::new(px(0.0), px(0.0), palette.shadow_modal_ring).spread_radius(px(1.0));
        let drop = BoxShadow::new(px(0.0), px(12.0), palette.shadow_popover)
            .blur_radius(px(16.0))
            .spread_radius(px(-8.0));
        self.bg(palette.bg_popover)
            .text_color(palette.text_primary)
            .rounded(theme.radii.xl)
            .shadow(vec![ring, drop])
    }
}

impl<E: Styled> FloatingSurface for E {}

/// 浮层里可点选的一行：28px 高，圆角与浮层外框同心。
pub(crate) fn flyout_row(theme: &YeziTheme) -> Div {
    h_flex()
        .h(theme.control(28.0))
        .flex_shrink_0()
        .px(px(8.0))
        .gap(px(8.0))
        .items_center()
        .rounded(theme.radii.lg)
        .text_size(theme.typography.base)
}

/// 浮层内的分隔线，两端与行文字对齐。
pub(crate) fn flyout_divider(theme: &YeziTheme) -> Div {
    div()
        .h(px(1.0))
        .flex_shrink_0()
        .mx(px(8.0))
        .my(px(4.0))
        .bg(theme.palette.border_default)
}

/// 行尾的勾选标记。未选中时保留位置，前面的内容才能对齐成一列。
pub(crate) fn flyout_check(checked: bool, theme: &YeziTheme) -> Div {
    let size = theme.space(14.0);
    div().size(size).flex_shrink_0().when(checked, |slot| {
        slot.child(
            Icon::new(YeziIcon::Check)
                .size(size)
                .text_color(theme.palette.brand_primary),
        )
    })
}

/// `FlyoutMenu` 菜单项描述。
#[derive(Clone)]
pub enum FlyoutMenuItem {
    Action {
        label: SharedString,
        icon: Option<YeziIcon>,
        disabled: bool,
        danger: bool,
        checked: bool,
        badge: Option<SharedString>,
        count: Option<usize>,
        on_click: ClickCallback,
    },
    Separator,
    Label(SharedString),
}

impl FlyoutMenuItem {
    pub fn action(
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::Action {
            label: label.into(),
            icon: None,
            disabled: false,
            danger: false,
            checked: false,
            badge: None,
            count: None,
            on_click: Rc::new(on_click),
        }
    }

    pub fn separator() -> Self {
        Self::Separator
    }

    pub fn label(label: impl Into<SharedString>) -> Self {
        Self::Label(label.into())
    }

    fn is_enabled(&self) -> bool {
        matches!(
            self,
            Self::Action {
                disabled: false,
                ..
            }
        )
    }

    fn is_checked(&self) -> bool {
        matches!(self, Self::Action { checked: true, .. })
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        if let Self::Action { icon: slot, .. } = &mut self {
            *slot = Some(icon);
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        if let Self::Action { disabled: slot, .. } = &mut self {
            *slot = disabled;
        }
        self
    }

    pub fn danger(mut self) -> Self {
        if let Self::Action { danger: slot, .. } = &mut self {
            *slot = true;
        }
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        if let Self::Action { checked: slot, .. } = &mut self {
            *slot = checked;
        }
        self
    }

    /// 菜单项右侧微型徽章（如 `locked` / `hidden`）。
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        if let Self::Action { badge: slot, .. } = &mut self {
            *slot = Some(badge.into());
        }
        self
    }

    /// 菜单项右侧计数徽章（> 0 时展示 `<CountBadge>`）。
    pub fn count(mut self, count: usize) -> Self {
        if let Self::Action { count: slot, .. } = &mut self {
            *slot = (count > 0).then_some(count);
        }
        self
    }
}

/// 菜单面板。指针与键盘共用一个高亮项。
struct MenuPanel {
    focus_handle: FocusHandle,
    items: Vec<FlyoutMenuItem>,
    min_width: Pixels,
    highlighted: Option<usize>,
    scroll: ScrollHandle,
}

impl EventEmitter<DismissEvent> for MenuPanel {}

impl Focusable for MenuPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MenuPanel {
    /// 有已选项时从它开始移动，并滚动到可见。
    fn new(items: Vec<FlyoutMenuItem>, min_width: Pixels, cx: &mut Context<Self>) -> Self {
        let highlighted = items.iter().position(FlyoutMenuItem::is_checked);
        let scroll = ScrollHandle::new();
        if let Some(ix) = highlighted {
            scroll.scroll_to_item(ix);
        }
        Self {
            focus_handle: cx.focus_handle(),
            items,
            min_width,
            highlighted,
            scroll,
        }
    }

    /// 高亮移到下一个可选项，到头后从另一端继续。
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let len = self.items.len();
        if len == 0 {
            return;
        }
        let from = self
            .highlighted
            .unwrap_or(if forward { len - 1 } else { 0 });
        let next = (1..=len)
            .map(|n| (from + if forward { n } else { len - n }) % len)
            .find(|&ix| self.items[ix].is_enabled());
        if let Some(ix) = next {
            self.highlighted = Some(ix);
            self.scroll.scroll_to_item(ix);
            cx.notify();
        }
    }

    fn activate(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FlyoutMenuItem::Action {
            on_click,
            disabled: false,
            ..
        }) = self.highlighted.and_then(|ix| self.items.get(ix))
        else {
            return;
        };
        let on_click = Rc::clone(on_click);
        on_click(event, window, cx);
        cx.emit(DismissEvent);
    }

    fn render_action(&self, ix: usize, theme: &YeziTheme, cx: &Context<Self>) -> AnyElement {
        let FlyoutMenuItem::Action {
            label,
            icon,
            disabled,
            danger,
            checked,
            badge,
            count,
            ..
        } = &self.items[ix]
        else {
            unreachable!("only actions reach here");
        };
        let palette = &theme.palette;
        let highlighted = self.highlighted == Some(ix) && !disabled;
        let selectable = self.items.iter().any(FlyoutMenuItem::is_checked);
        let (text, icon_color, highlight) = if *danger {
            (
                palette.status_danger,
                palette.status_danger,
                palette.status_danger_bg,
            )
        } else {
            (
                palette.text_primary,
                if highlighted {
                    palette.text_primary
                } else {
                    palette.text_secondary
                },
                palette.bg_fill_control_hover,
            )
        };

        flyout_row(theme)
            .id(ix)
            .debug_selector(move || format!("flyout-item-{ix}"))
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .aria_selected(highlighted)
            .when(selectable, |row| {
                row.aria_toggled(if *checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
            })
            .text_color(text)
            .map(|row| {
                if *disabled {
                    row.opacity(0.5)
                } else {
                    row.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, event, window, cx| {
                            cx.stop_propagation();
                            this.highlighted = Some(ix);
                            this.activate(event, window, cx);
                        }))
                }
            })
            .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                let next = if *hovered {
                    this.items[ix].is_enabled().then_some(ix)
                } else if this.highlighted == Some(ix) && !window.last_input_was_keyboard() {
                    None
                } else {
                    // 键盘已把高亮移走，静止的指针不再影响它
                    return;
                };
                this.highlighted = next;
                cx.notify();
            }))
            .when(highlighted, |row| row.bg(highlight))
            .when_some(*icon, |row, icon| {
                row.child(
                    Icon::new(icon)
                        .size(theme.space(14.0))
                        .flex_shrink_0()
                        .text_color(icon_color),
                )
            })
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .when_some(*count, |row, count| {
                row.child(CountBadge::new(count).hide_zero(true))
            })
            .when_some(badge.clone(), |row, badge| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(theme.radii.xs)
                        .bg(palette.bg_fill_control)
                        .text_size(theme.typography.xs)
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .text_color(palette.text_tertiary)
                        .child(badge),
                )
            })
            .when(selectable, |row| row.child(flyout_check(*checked, theme)))
            .into_any_element()
    }
}

impl Render for MenuPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let max_height = theme
            .space(MENU_MAX_HEIGHT)
            .min(window.viewport_size().height * 0.5);
        let rows: Vec<AnyElement> = self
            .items
            .iter()
            .enumerate()
            .map(|(ix, item)| match item {
                FlyoutMenuItem::Action { .. } => self.render_action(ix, theme, cx),
                FlyoutMenuItem::Separator => flyout_divider(theme).into_any_element(),
                FlyoutMenuItem::Label(text) => div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_size(theme.typography.sm)
                    .text_color(theme.palette.text_tertiary)
                    .child(text.clone())
                    .into_any_element(),
            })
            .collect();

        div()
            .id("flyout-menu")
            .debug_selector(|| "flyout-menu".into())
            .role(Role::Menu)
            .key_context(MENU_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                this.activate(&ClickEvent::default(), window, cx)
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(DismissEvent)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
            .occlude()
            .floating_surface(theme)
            .child(
                v_flex()
                    .id("flyout-menu-items")
                    .p(MENU_PADDING)
                    .gap(px(2.0))
                    .min_w(self.min_width)
                    .max_w(theme.space(MENU_MAX_WIDTH).max(self.min_width))
                    .max_h(max_height)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
    }
}

/// 进场的起始偏移：从触发元素一侧滑出。
fn enter_offset(anchor: Anchor) -> Pixels {
    match anchor {
        Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => px(4.0),
        _ => px(-4.0),
    }
}

/// 由 `Button` 触发的下拉菜单，选中一项、按 Esc 或点击别处后关闭。
#[derive(IntoElement)]
pub struct FlyoutMenu {
    trigger: Button,
    anchor: Anchor,
    min_width: Pixels,
    full_width: bool,
    items: Vec<FlyoutMenuItem>,
    on_open_change: Option<OpenChangeCallback>,
}

impl FlyoutMenu {
    pub fn new(trigger: Button) -> Self {
        Self {
            trigger,
            anchor: Anchor::TopLeft,
            min_width: px(160.0),
            full_width: false,
            items: Vec::new(),
            on_open_change: None,
        }
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn min_width(mut self, min_width: Pixels) -> Self {
        self.min_width = min_width;
        self
    }

    /// 触发按钮占满父容器的宽度，菜单与它同宽。
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn items(mut self, items: Vec<FlyoutMenuItem>) -> Self {
        self.items = items;
        self
    }

    pub fn item(mut self, item: FlyoutMenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }
}

impl RenderOnce for FlyoutMenu {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let trigger_id = self.trigger.interactivity().element_id.clone();
        let id = SharedString::from(format!("flyout-menu:{trigger_id:?}"));
        let items = self.items;
        let min_width = self.min_width;
        let open_menu: Entity<Option<Entity<MenuPanel>>> =
            window.use_keyed_state(id.clone(), cx, |_, _| None);
        let from = enter_offset(self.anchor);
        // 上次绘制时触发按钮的宽度，打开菜单时照此定宽。
        let trigger_width = window
            .use_keyed_state(
                SharedString::from(format!("{id}:trigger-width")),
                cx,
                |_, _| Rc::new(Cell::new(Pixels::ZERO)),
            )
            .read(cx)
            .clone();
        let menu_width = Rc::clone(&trigger_width);
        let full_width = self.full_width;

        let popover = Popover::new(SharedString::from(format!("{id}:popover")))
            .appearance(false)
            // 点外关闭由菜单面板处理
            .overlay_closable(false)
            .trigger(self.trigger)
            .anchor(self.anchor)
            .offset(FLYOUT_OFFSET)
            .when(full_width, |popover| {
                popover.trigger_style(StyleRefinement::default().w_full())
            })
            .when_some(self.on_open_change, |this, on_open_change| {
                this.on_open_change(move |open, window, cx| on_open_change(open, window, cx))
            })
            .content(move |_, window, cx| {
                // 打开期间每次渲染都会走到这里；菜单只在打开时构建一次。
                let menu = open_menu.read(cx).clone().unwrap_or_else(|| {
                    let min_width = if full_width {
                        min_width.max(menu_width.get())
                    } else {
                        min_width
                    };
                    let menu = cx.new(|cx| MenuPanel::new(items.clone(), min_width, cx));
                    menu.focus_handle(cx).focus(window, cx);
                    // 订阅随菜单存活，两端都用弱引用，避免与 `open_menu` 成环。
                    let popover = cx.entity().downgrade();
                    let slot = open_menu.downgrade();
                    window
                        .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                            let _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                            let _ = slot.update(cx, |slot, _| *slot = None);
                        })
                        .detach();
                    open_menu.update(cx, |slot, _| *slot = Some(menu.clone()));
                    menu
                });

                div()
                    .child(menu)
                    .slide_in("flyout-menu-enter", ENTER_MENU, from)
            });
        if !full_width {
            return popover.into_any_element();
        }
        div()
            .w_full()
            .on_children_prepainted(move |children, _, _| {
                if let Some(trigger) = children.first() {
                    trigger_width.set(trigger.size.width);
                }
            })
            .child(popover)
            .into_any_element()
    }
}

/// 内容自定的浮层，外观与动效同 [`FlyoutMenu`]。选中其中的项不会关闭它，适合多选。
#[derive(IntoElement)]
pub struct FlyoutPopover<T: Selectable + IntoElement + 'static> {
    id: ElementId,
    trigger: T,
    anchor: Anchor,
    offset: Pixels,
    full_width: bool,
    content: PopoverContentFn,
    on_open_change: Option<OpenChangeCallback>,
}

impl<T: Selectable + IntoElement + 'static> FlyoutPopover<T> {
    pub fn new<E>(
        id: impl Into<ElementId>,
        trigger: T,
        content: impl Fn(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> E + 'static,
    ) -> Self
    where
        E: IntoElement,
    {
        Self {
            id: id.into(),
            trigger,
            anchor: Anchor::TopLeft,
            offset: FLYOUT_OFFSET,
            full_width: false,
            content: Rc::new(move |state, window, cx| {
                content(state, window, cx).into_any_element()
            }),
            on_open_change: None,
        }
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn offset(mut self, offset: Pixels) -> Self {
        self.offset = offset;
        self
    }

    /// 触发元素占满父容器的宽度。
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }
}

impl<T: Selectable + IntoElement + 'static> RenderOnce for FlyoutPopover<T> {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let from = enter_offset(self.anchor);
        let content = self.content;
        let mut popover = Popover::new(self.id)
            .appearance(false)
            .trigger(self.trigger)
            .anchor(self.anchor)
            .offset(self.offset)
            .when(self.full_width, |popover| {
                popover.trigger_style(StyleRefinement::default().w_full())
            })
            .content(move |state, window, cx| {
                let content = (content)(state, window, cx);
                div()
                    .floating_surface(YeziTheme::global(cx))
                    .p(MENU_PADDING)
                    .child(content)
                    .slide_in("flyout-popover-enter", ENTER_MENU, from)
            });

        if let Some(cb) = self.on_open_change {
            popover = popover.on_open_change(move |open, window, cx| cb(open, window, cx));
        }
        popover
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, Modifiers, MouseButton, Render, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::cell::RefCell;

    type Events = Rc<RefCell<Vec<String>>>;

    struct Host {
        events: Events,
        items: Vec<FlyoutMenuItem>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let opened = self.events.clone();
            div().size_full().child(
                FlyoutMenu::new(Button::new("menu-trigger").label("Menu").w(px(80.0)))
                    .items(self.items.clone())
                    .on_open_change(move |open, _, _| {
                        opened.borrow_mut().push(format!("open={open}"))
                    }),
            )
        }
    }

    fn item(events: &Events, name: &'static str) -> FlyoutMenuItem {
        let events = events.clone();
        FlyoutMenuItem::action(name, move |_, _, _| events.borrow_mut().push(name.into()))
    }

    fn open_host(
        cx: &mut TestAppContext,
        items: impl FnOnce(&Events) -> Vec<FlyoutMenuItem>,
    ) -> (VisualTestContext, Events) {
        let events = Events::default();
        let host = Host {
            events: events.clone(),
            items: items(&events),
        };
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            let host = cx.new(|_| host);
            Root::new(host, window, cx)
        });
        let mut cx = VisualTestContext::from_window(handle.into(), cx);
        draw(&mut cx);
        (cx, events)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn press(cx: &mut VisualTestContext, x: f32, y: f32) {
        cx.simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
        draw(cx);
    }

    #[gpui::test]
    fn the_menu_reopens_after_a_choice_and_closes_on_an_outside_click(cx: &mut TestAppContext) {
        let (mut cx, events) = open_host(cx, |events| vec![item(events, "first")]);

        // 打开后焦点进入菜单，方向键与回车可选
        press(&mut cx, 10.0, 10.0);
        cx.simulate_keystrokes("down enter");
        draw(&mut cx);
        assert_eq!(*events.borrow(), ["open=true", "first", "open=false"]);

        events.borrow_mut().clear();
        press(&mut cx, 10.0, 10.0);
        press(&mut cx, 600.0, 500.0);
        assert_eq!(*events.borrow(), ["open=true", "open=false"]);
    }

    #[gpui::test]
    fn pressing_the_trigger_again_or_esc_closes_the_menu(cx: &mut TestAppContext) {
        let (mut cx, events) = open_host(cx, |events| vec![item(events, "first")]);
        press(&mut cx, 10.0, 10.0);
        assert!(cx.debug_bounds("flyout-menu").is_some());
        press(&mut cx, 10.0, 10.0);
        assert!(cx.debug_bounds("flyout-menu").is_none());
        assert_eq!(*events.borrow(), ["open=true", "open=false"]);

        events.borrow_mut().clear();
        press(&mut cx, 10.0, 10.0);
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
        assert!(cx.debug_bounds("flyout-menu").is_none());
        assert_eq!(*events.borrow(), ["open=true", "open=false"]);
    }

    #[gpui::test]
    fn keys_start_at_the_checked_item_skip_unusable_rows_and_wrap(cx: &mut TestAppContext) {
        let (mut cx, events) = open_host(cx, |events| {
            vec![
                FlyoutMenuItem::label("Group"),
                item(events, "first"),
                item(events, "current").checked(true),
                FlyoutMenuItem::separator(),
                item(events, "blocked").disabled(true),
                item(events, "last"),
            ]
        });
        for (keys, expected) in [
            ("enter", "current"),
            ("down enter", "last"),
            ("down down enter", "first"),
            ("up up enter", "last"),
        ] {
            events.borrow_mut().clear();
            press(&mut cx, 10.0, 10.0);
            cx.simulate_keystrokes(keys);
            draw(&mut cx);
            assert_eq!(
                *events.borrow(),
                ["open=true", expected, "open=false"],
                "{keys}"
            );
        }

        // 停用的项点了没有反应，菜单也不关
        events.borrow_mut().clear();
        press(&mut cx, 10.0, 10.0);
        let blocked = cx.debug_bounds("flyout-item-4").unwrap().center();
        press(&mut cx, blocked.x.as_f32(), blocked.y.as_f32());
        assert_eq!(*events.borrow(), ["open=true"]);
        assert!(cx.debug_bounds("flyout-menu").is_some());
    }
}
