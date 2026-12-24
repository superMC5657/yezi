//! 浮出菜单与右键菜单原语（封装 `gpui-component` `PopupMenu` / `Popover` / `ContextMenuExt`）。

use crate::assets::YeziIcon;
use crate::components::CountBadge;
use crate::theme::motion::{EnterExt as _, ENTER_MENU};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, Anchor, AnyElement, App, ClickEvent, Context,
    DismissEvent, ElementId, Entity, Focusable as _, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, StyleRefinement, Styled, Window,
};
use gpui_component::button::Button;
use gpui_component::menu::{ContextMenu, ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_component::popover::{Popover, PopoverState};
use gpui_component::{h_flex, Icon, Selectable, ThemeStyled as _};
use std::rc::Rc;

type ClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type OpenChangeCallback = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type MenuBuilderFn = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;
type PopoverContentFn =
    Rc<dyn Fn(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> AnyElement>;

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

/// 将 `FlyoutMenuItem` 列表写入 `gpui_component::menu::PopupMenu`。
pub fn apply_flyout_items(mut menu: PopupMenu, items: &[FlyoutMenuItem]) -> PopupMenu {
    for item in items {
        menu = match item {
            FlyoutMenuItem::Separator => menu.separator(),
            FlyoutMenuItem::Label(text) => menu.label(text.clone()),
            FlyoutMenuItem::Action {
                label,
                icon,
                disabled,
                danger,
                checked,
                badge,
                count,
                on_click,
            } => {
                let cb = Rc::clone(on_click);
                let mut pm = if badge.is_some() || count.is_some() {
                    let label_clone = label.clone();
                    let badge_clone = badge.clone();
                    let count_val = *count;
                    PopupMenuItem::element(move |_, cx| {
                        let theme = YeziTheme::global(cx);
                        let palette = &theme.palette;
                        let mut row = h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().truncate().child(label_clone.clone()));
                        if let Some(n) = count_val {
                            row = row.child(CountBadge::new(n).hide_zero(true));
                        } else if let Some(b) = badge_clone.as_ref() {
                            row = row.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(theme.radii.xs)
                                    .bg(palette.bg_fill_control)
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_tertiary)
                                    .child(b.clone()),
                            );
                        }
                        row
                    })
                    .accessibility_label(label.clone())
                    .disabled(*disabled)
                    .checked(*checked)
                    .on_click(move |ev, window, cx| (cb)(ev, window, cx))
                } else {
                    PopupMenuItem::new(label.clone())
                        .disabled(*disabled)
                        .checked(*checked)
                        .on_click(move |ev, window, cx| (cb)(ev, window, cx))
                };
                if let Some(icon) = *icon {
                    pm = pm.icon(Icon::new(icon));
                }
                if *danger {
                    pm = pm.danger();
                }
                menu.item(pm)
            }
        };
    }
    menu
}

/// 进场的起始偏移：从触发元素一侧滑出。
fn enter_offset(anchor: Anchor) -> Pixels {
    match anchor {
        Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => px(4.0),
        _ => px(-4.0),
    }
}

/// 浮出式菜单（由 `Button` 触发，ESC/点外自动关闭），打开时淡入并滑出。
///
/// 与 `gpui-component` 的 `DropdownMenu` 行为一致；它不提供进场动画，也不能从外部包裹菜单面板，
/// 因此这里直接组合 `Popover` 与 `PopupMenu`。
#[derive(IntoElement)]
pub struct FlyoutMenu {
    trigger: Button,
    anchor: Anchor,
    min_width: Option<Pixels>,
    items: Vec<FlyoutMenuItem>,
    custom_builder: Option<MenuBuilderFn>,
    on_open_change: Option<OpenChangeCallback>,
}

impl FlyoutMenu {
    pub fn new(trigger: Button) -> Self {
        Self {
            trigger,
            anchor: Anchor::TopLeft,
            min_width: Some(px(160.0)),
            items: Vec::new(),
            custom_builder: None,
            on_open_change: None,
        }
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn min_width(mut self, min_width: Pixels) -> Self {
        self.min_width = Some(min_width);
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

    pub fn builder(
        mut self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.custom_builder = Some(Rc::new(f));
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
        let custom_builder = self.custom_builder;
        let open_menu: Entity<Option<Entity<PopupMenu>>> =
            window.use_keyed_state(id.clone(), cx, |_, _| None);
        let from = enter_offset(self.anchor);

        Popover::new(SharedString::from(format!("{id}:popover")))
            .appearance(false)
            // 点外关闭由 PopupMenu 处理，子菜单里的点击不算点外
            .overlay_closable(false)
            .trigger(self.trigger)
            .anchor(self.anchor)
            .when_some(self.on_open_change, |this, on_open_change| {
                this.on_open_change(move |open, window, cx| on_open_change(open, window, cx))
            })
            .content(move |_, window, cx| {
                // 打开期间每次渲染都会走到这里；菜单只在打开时构建一次。
                let menu = open_menu.read(cx).clone().unwrap_or_else(|| {
                    let menu = PopupMenu::build(window, cx, |mut menu, window, cx| {
                        if let Some(w) = min_width {
                            menu = menu.min_w(w);
                        }
                        if let Some(builder) = &custom_builder {
                            builder(menu, window, cx)
                        } else {
                            apply_flyout_items(menu, &items)
                        }
                    });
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
            })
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
            offset: px(6.0),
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
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let radius = YeziTheme::global(cx).radii.lg;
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
                    .popover_style(cx)
                    .rounded(radius)
                    .p(px(4.0))
                    .child(content)
                    .slide_in("flyout-popover-enter", ENTER_MENU, from)
            });

        if let Some(cb) = self.on_open_change {
            popover = popover.on_open_change(move |open, window, cx| cb(open, window, cx));
        }
        popover
    }
}

/// 为任意交互元素挂载 YeZi 风格右键上下文菜单（委托 `gpui_component::menu::ContextMenuExt`）。
pub trait FlyoutContextMenuExt: InteractiveElement + ParentElement + Styled + Sized {
    #[track_caller]
    fn flyout_context_menu(
        self,
        f: impl Fn(&mut Window, &mut Context<PopupMenu>) -> Vec<FlyoutMenuItem> + 'static,
    ) -> ContextMenu<Self> {
        self.context_menu(move |menu, window, cx| {
            let items = f(window, cx);
            apply_flyout_items(menu.min_w(px(160.0)), &items)
        })
    }
}

impl<E: InteractiveElement + ParentElement + Styled + Sized> FlyoutContextMenuExt for E {}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        point, AppContext as _, Modifiers, MouseButton, Render, TestAppContext, VisualTestContext,
    };
    use gpui_component::Root;
    use std::cell::RefCell;

    struct Host(Rc<RefCell<Vec<String>>>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (picked, opened) = (self.0.clone(), self.0.clone());
            div().size_full().child(
                FlyoutMenu::new(Button::new("menu-trigger").label("Menu").w(px(80.0)))
                    .item(FlyoutMenuItem::action("First", move |_, _, _| {
                        picked.borrow_mut().push("first".into())
                    }))
                    .on_open_change(move |open, _, _| {
                        opened.borrow_mut().push(format!("open={open}"))
                    }),
            )
        }
    }

    #[gpui::test]
    fn the_menu_reopens_after_a_choice_and_closes_on_an_outside_click(cx: &mut TestAppContext) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let host_events = events.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            let host = cx.new(|_| Host(host_events));
            Root::new(host, window, cx)
        });
        let mut cx = VisualTestContext::from_window(handle.into(), cx);
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        let press = |cx: &mut VisualTestContext, x: f32, y: f32| {
            cx.simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
        };
        draw(&mut cx);

        // 打开后焦点进入菜单，方向键与回车可选
        press(&mut cx, 10.0, 10.0);
        draw(&mut cx);
        cx.simulate_keystrokes("down enter");
        draw(&mut cx);
        assert_eq!(*events.borrow(), ["open=true", "first", "open=false"]);

        events.borrow_mut().clear();
        press(&mut cx, 10.0, 10.0);
        draw(&mut cx);
        press(&mut cx, 600.0, 500.0);
        draw(&mut cx);
        assert_eq!(*events.borrow(), ["open=true", "open=false"]);
    }
}
