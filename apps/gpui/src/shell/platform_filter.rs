//! 侧栏底部的平台筛选：平时收成一行，点开才列出各平台。
//!
//! 筛选会改变每一页的内容，生效时这一行写出选中的平台并加底色。

use crate::assets::YeziIcon;
use crate::components::{CountBadge, FlyoutPopover};
use crate::i18n::{t, t_static, Locale};
use crate::shell::sidebar::{sidebar_row, SIDEBAR_EXPANDED_WIDTH};
use crate::stores::{AppStore, PlatformId, PLATFORM_IDS};
use crate::theme::YeziTheme;
use gpui::{
    div, prelude::FluentBuilder as _, px, transparent_black, Anchor, App, Div, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Toggled, Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon, Selectable};

/// 平台筛选行，连同它的面板。
#[derive(IntoElement)]
pub(super) struct PlatformFilter {
    store: Entity<AppStore>,
    collapsed: bool,
    height: f32,
}

impl PlatformFilter {
    pub(super) fn new(store: &Entity<AppStore>, collapsed: bool, height: f32) -> Self {
        Self {
            store: store.clone(),
            collapsed,
            height,
        }
    }
}

impl RenderOnce for PlatformFilter {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = Locale::current(cx);
        let selected = &self.store.read(cx).platform_filter.selected_platforms;
        let chosen: Vec<PlatformId> = PLATFORM_IDS
            .into_iter()
            .filter(|id| selected.contains(id))
            .collect();
        let is_all = chosen.len() == PLATFORM_IDS.len();
        let summary: SharedString = if is_all {
            t_static(locale, "nav.platforms_show_all")
        } else if chosen.is_empty() {
            t_static(locale, "nav.platforms_none")
        } else {
            let labels: Vec<String> = chosen.iter().map(|id| id.label(locale)).collect();
            labels.join(", ").into()
        };
        let trigger = PlatformTrigger {
            icon: match chosen[..] {
                [only] => YeziIcon::for_platform(only.as_str()),
                _ => YeziIcon::MonitorSmartphone,
            },
            name: format!("{}: {summary}", t(locale, "nav.groups.platforms")).into(),
            summary,
            filtered: !is_all,
            collapsed: self.collapsed,
            height: self.height,
            open: false,
        };

        let theme = YeziTheme::global(cx);
        let store = self.store;
        div()
            .map(|slot| {
                if self.collapsed {
                    slot.w(theme.space(44.0)).mx_auto()
                } else {
                    slot.w_full()
                }
            })
            .child(
                FlyoutPopover::new("sidebar-platform-popover", trigger, move |_, _, cx| {
                    platform_panel(&store, cx)
                })
                .anchor(Anchor::BottomLeft)
                .full_width(),
            )
    }
}

/// 收起时显示的一行。
#[derive(IntoElement)]
struct PlatformTrigger {
    icon: YeziIcon,
    summary: SharedString,
    /// 「平台: 摘要」，用于读屏与悬停提示。
    name: SharedString,
    filtered: bool,
    collapsed: bool,
    height: f32,
    open: bool,
}

impl Selectable for PlatformTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for PlatformTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (bg, hover_bg) = if self.filtered {
            (palette.bg_fill_control, palette.bg_fill_control_hover)
        } else if self.open {
            (palette.bg_hover, palette.bg_hover)
        } else {
            (transparent_black(), palette.bg_hover)
        };
        let text = if self.filtered || self.open {
            palette.text_primary
        } else {
            palette.text_tertiary
        };
        let hover_text = palette.text_primary;
        let tip = self.name.clone();

        sidebar_row(
            "sidebar-platform-filter",
            self.name,
            self.height,
            self.collapsed,
            theme,
        )
        .debug_selector(|| "sidebar-platform-filter".into())
        .aria_expanded(self.open)
        .bg(bg)
        .text_color(text)
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        .when(!self.open && (self.collapsed || self.filtered), |row| {
            row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
        .child(
            div()
                .size(theme.space(20.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(self.icon).size(theme.space(16.0))),
        )
        .when(!self.collapsed, |row| {
            row.child(div().flex_1().min_w_0().truncate().child(self.summary))
                .child(
                    Icon::new(YeziIcon::ChevronsUpDown)
                        .size(theme.space(14.0))
                        .text_color(palette.text_tertiary),
                )
        })
    }
}

/// 展开后的面板：恢复全选，以及各平台的勾选与数量。
fn platform_panel(store: &Entity<AppStore>, cx: &App) -> impl IntoElement {
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let state = store.read(cx);
    let selected = &state.platform_filter.selected_platforms;
    let counts = state.sidebar_platform_counts();
    let is_all = PLATFORM_IDS.iter().all(|id| selected.contains(id));
    let all_label = t_static(locale, "nav.platforms_show_all");
    let hint = t_static(locale, "nav.platforms_counts_hint");

    let reset = store.clone();
    let all = panel_row("all", all_label, YeziIcon::MonitorSmartphone, theme)
        .role(Role::Button)
        .aria_toggled(toggled(is_all))
        .on_click(move |_, _, cx| reset.update(cx, |store, cx| store.reset_platform_filter(cx)))
        .child(check_slot(is_all, theme));

    let rows = PLATFORM_IDS.map(|id| {
        let checked = selected.contains(&id);
        let count = counts.get(id);
        let label: SharedString = id.label(locale).into();
        let (store, hint) = (store.clone(), hint.clone());
        panel_row(
            id.as_str(),
            label.clone(),
            YeziIcon::for_platform(id.as_str()),
            theme,
        )
        .role(Role::CheckBox)
        .aria_label(format!("{label} {count}"))
        .aria_toggled(toggled(checked))
        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
        .on_click(move |_, _, cx| store.update(cx, |store, cx| store.toggle_platform(id, cx)))
        .child(CountBadge::new(count))
        .child(check_slot(checked, theme))
    });

    v_flex()
        .id("sidebar-platform-panel")
        .debug_selector(|| "sidebar-platform-panel".into())
        .role(Role::Group)
        .aria_label(t_static(locale, "nav.groups.platforms"))
        // 展开的侧栏里与触发行同宽：两侧各 8px 边距与 1px 分隔线，再减去面板自身的内边距
        .w(theme.space(SIDEBAR_EXPANDED_WIDTH) - px(25.0))
        .gap(px(2.0))
        .child(all)
        .child(div().h(px(1.0)).m(px(4.0)).bg(theme.palette.border_subtle))
        .children(rows)
}

fn toggled(on: bool) -> Toggled {
    if on {
        Toggled::True
    } else {
        Toggled::False
    }
}

fn panel_row(
    key: &'static str,
    label: SharedString,
    icon: YeziIcon,
    theme: &YeziTheme,
) -> Stateful<Div> {
    let palette = &theme.palette;
    let (hover, focus) = (palette.bg_hover, palette.brand_primary);
    h_flex()
        .id(SharedString::from(format!("sidebar-plat-{key}")))
        .tab_index(0)
        .aria_label(label.clone())
        .h(theme.control(28.0))
        .px(px(7.0))
        .gap(px(8.0))
        .items_center()
        .rounded(theme.radii.sm)
        // 透明边框只供键盘焦点着色
        .border_1()
        .border_color(transparent_black())
        .text_size(theme.typography.base)
        .text_color(palette.text_primary)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .focus_visible(move |s| s.border_color(focus))
        .child(
            Icon::new(icon)
                .size(theme.space(14.0))
                .text_color(palette.text_tertiary),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
}

/// 勾选标记。未选中时保留位置，数量角标才能对齐成一列。
fn check_slot(visible: bool, theme: &YeziTheme) -> Div {
    let size = theme.space(13.0);
    div().size(size).flex_shrink_0().when(visible, |slot| {
        slot.child(Icon::new(YeziIcon::Check).size(size))
    })
}
