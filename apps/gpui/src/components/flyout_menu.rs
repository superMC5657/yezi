//! 浮出菜单与右键菜单原语（封装 `gpui-component` `DropdownMenu` / `Popover` / `ContextMenuExt`）。

use crate::assets::YeziIcon;
use crate::components::CountBadge;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, px, Anchor, AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement,
    IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
};
use gpui_component::button::Button;
use gpui_component::menu::{
    ContextMenu, ContextMenuExt, DropdownMenu as _, PopupMenu, PopupMenuItem,
};
use gpui_component::popover::{Popover, PopoverState};
use gpui_component::{h_flex, Icon, Selectable};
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

/// 基于 `gpui-component` `DropdownMenu` 的浮出式菜单（由 `Button` 触发，ESC/点外自动关闭）。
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
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let items = self.items;
        let min_width = self.min_width;
        let custom_builder = self.custom_builder;

        let popover =
            self.trigger
                .dropdown_menu_with_anchor(self.anchor, move |mut menu, window, cx| {
                    if let Some(w) = min_width {
                        menu = menu.min_w(w);
                    }
                    if let Some(builder) = &custom_builder {
                        builder(menu, window, cx)
                    } else {
                        apply_flyout_items(menu, &items)
                    }
                });

        if let Some(on_open_change) = self.on_open_change {
            popover.on_open_change(move |open, window, cx| on_open_change(open, window, cx))
        } else {
            popover
        }
    }
}

/// 封装 `gpui-component` `Popover` 的自定义内容浮层气泡（遵循 D4 表面与圆角令牌）。
#[derive(IntoElement)]
pub struct FlyoutPopover<T: Selectable + IntoElement + 'static> {
    id: ElementId,
    trigger: T,
    anchor: Anchor,
    offset: Pixels,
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
        let theme = YeziTheme::global(cx);
        let content = self.content;
        let mut popover = Popover::new(self.id)
            .trigger(self.trigger)
            .anchor(self.anchor)
            .offset(self.offset)
            .rounded(theme.radii.lg)
            .bg(theme.palette.bg_card)
            .border_color(theme.palette.border_default)
            .content(move |state, window, cx| (content)(state, window, cx));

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
