//! 可折叠的全高侧边栏：
//! 品牌与折叠按钮头部、发现 / 管理 / 平台三分组（严格遍历 `VIEW_TYPES`）、`hide_zero` `CountBadge`、3×2 平台筛选芯片与底部账号胶囊。

use crate::assets::YeziIcon;
use crate::components::{CachedAvatar, CountBadge};
use crate::i18n::{t, t_args, t_static, Locale};
use crate::shell::titlebar::TITLEBAR_HEIGHT;
use crate::shell::window_controls::NativeControls;
use crate::stores::{AppStore, PlatformId, ViewFocus, ViewType, PLATFORM_IDS, VIEW_TYPES};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_REGULAR, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, img, prelude::FluentBuilder as _, px, relative, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Toggled, Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon};

/// 侧栏展开宽度（px，与 Tauri `layout-sidebar.css` 220px 对齐）。
pub const SIDEBAR_EXPANDED_WIDTH: f32 = 220.0;
/// 侧栏折叠宽度（px，与 Tauri `layout-sidebar.css` 60px 对齐）；macOS 上加宽，使交通灯不压到右侧边线。
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = if cfg!(target_os = "macos") {
    76.0
} else {
    60.0
};
/// macOS 交通灯避让占位宽度（自侧栏左边算起）。
const MACOS_TRAFFIC_LIGHT_SPACER_WIDTH: f32 = 72.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavSlot {
    Discovery,
    Assets,
    Footer,
}

fn nav_slot_and_icon(view: ViewType) -> (NavSlot, YeziIcon, &'static str) {
    match view {
        ViewType::Home => (NavSlot::Discovery, YeziIcon::House, "nav.items.home"),
        ViewType::Latest => (NavSlot::Discovery, YeziIcon::Sparkles, "nav.items.latest"),
        ViewType::Categories => (
            NavSlot::Discovery,
            YeziIcon::LayoutGrid,
            "nav.items.categories",
        ),
        ViewType::Trends => (NavSlot::Discovery, YeziIcon::Rocket, "nav.items.trends"),
        ViewType::Launchpad => (
            NavSlot::Discovery,
            YeziIcon::Megaphone,
            "nav.items.launchpad",
        ),
        ViewType::Pending => (NavSlot::Discovery, YeziIcon::Inbox, "nav.items.pending"),
        ViewType::Installed => (NavSlot::Assets, YeziIcon::Package, "nav.items.installed"),
        ViewType::Favorites => (NavSlot::Assets, YeziIcon::Star, "nav.items.favorites"),
        ViewType::Settings => (NavSlot::Footer, YeziIcon::Settings, "nav.items.settings"),
    }
}

fn truncate_login(login: &str) -> String {
    let chars: Vec<char> = login.chars().collect();
    if chars.len() > 14 {
        let prefix: String = chars[..13].iter().collect();
        format!("{prefix}…")
    } else {
        login.to_string()
    }
}

/// 可折叠侧边导航栏视图。
pub struct Sidebar {
    app_store: Entity<AppStore>,
    is_collapsed: bool,
    toggle_focus: FocusHandle,
    first_platform_focus: FocusHandle,
    controls: NativeControls,
    _subscription: Subscription,
}

impl Sidebar {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&app_store, |_, _, cx| {
            crate::frame_trace::count("observe.sidebar");
            cx.notify();
        });
        Self {
            app_store,
            is_collapsed: false,
            toggle_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            first_platform_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            controls: NativeControls::default(),
            _subscription: subscription,
        }
    }

    pub(super) fn width(&self) -> gpui::Pixels {
        px(if self.is_collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            SIDEBAR_EXPANDED_WIDTH
        })
    }

    /// 供主壳层每帧登记的原生控制区。
    pub(super) fn window_controls(&self) -> &NativeControls {
        &self.controls
    }

    pub fn is_collapsed(&self) -> bool {
        self.is_collapsed
    }

    pub fn set_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.is_collapsed != collapsed {
            self.is_collapsed = collapsed;
            cx.notify();
        }
    }

    pub fn toggle_collapsed(&mut self, cx: &mut Context<Self>) -> bool {
        self.is_collapsed = !self.is_collapsed;
        cx.notify();
        self.is_collapsed
    }

    fn render_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let label = t_static(
            locale,
            if self.is_collapsed {
                "titlebar.nav_toggle_expand"
            } else {
                "titlebar.nav_toggle_collapse"
            },
        );
        let tip = label.clone();

        div()
            .id("sidebar-toggle")
            .debug_selector(|| "sidebar-toggle".into())
            .track_focus(&self.toggle_focus)
            .role(Role::Button)
            .aria_label(label)
            .focus_visible(|s| s.border_color(palette.brand_primary))
            .size(theme.space(28.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radii.sm)
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(palette.text_secondary)
            .cursor_pointer()
            .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_collapsed(cx);
            }))
            .child(Icon::new(YeziIcon::PanelLeft).size(theme.space(16.0)))
    }

    /// 头部：品牌 + 折叠按钮，与右侧标题栏等高，空白处可拖动窗口。
    /// macOS 的交通灯落在这一行；折叠后放不下按钮，按钮改到下一行。
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_macos = cfg!(target_os = "macos");
        let toggle = self.render_toggle(cx).into_any_element();
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let height = theme.space(TITLEBAR_HEIGHT);
        let row = h_flex().w_full().h(height).flex_shrink_0().items_center();

        if !self.is_collapsed {
            return row
                .pr(theme.space(8.0))
                .child(
                    self.controls.drag_area(
                        h_flex()
                            .id("sidebar-brand")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .items_center()
                            .gap(theme.space(8.0))
                            .pl(if is_macos {
                                px(MACOS_TRAFFIC_LIGHT_SPACER_WIDTH)
                            } else {
                                theme.space(16.0)
                            })
                            .child(
                                img(YeziIcon::BrandSprout.path())
                                    .size(theme.space(22.0))
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child("YeZi"),
                            ),
                    ),
                )
                .child(toggle);
        }
        if is_macos {
            return v_flex()
                .w_full()
                .flex_shrink_0()
                .items_center()
                .child(self.controls.drag_area(row.id("sidebar-traffic-lights")))
                .child(toggle);
        }
        row.justify_center().child(toggle)
    }

    fn render_nav_item(
        &self,
        view: ViewType,
        current_view: ViewType,
        badge: Option<usize>,
        item_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (_, icon, i18n_key) = nav_slot_and_icon(view);
        let label: SharedString = t_static(locale, i18n_key);
        let is_selected = current_view == view;
        let collapsed = self.is_collapsed;

        h_flex()
            .id(SharedString::from(format!("sidebar-nav-{}", view.as_str())))
            .tab_index(0)
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_toggled(if is_selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .focus_visible(|s| s.border_color(palette.brand_primary))
            .h(theme.space(item_height))
            .flex_shrink_0()
            .when(collapsed, |this| {
                this.w(theme.space(44.0))
                    .my(px(1.0))
                    .mx_auto()
                    .justify_center()
            })
            .when(!collapsed, |this| this.w_full().px(px(7.0)).gap(px(8.0)))
            .items_center()
            .rounded(theme.radii.sm)
            // 透明边框只供键盘焦点着色
            .border_1()
            .border_color(gpui::transparent_black())
            .bg(if is_selected {
                palette.bg_nav_active
            } else {
                gpui::transparent_black()
            })
            .text_color(if is_selected {
                palette.color_nav_active
            } else {
                palette.text_secondary
            })
            .text_size(theme.typography.base)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .cursor_pointer()
            .hover(|s| {
                s.bg(if is_selected {
                    palette.bg_nav_active
                } else {
                    palette.bg_hover
                })
                .text_color(palette.text_primary)
            })
            .when(collapsed, |this| {
                let tip = label.clone();
                this.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.app_store.update(cx, |store, cx| {
                    store.navigate(view, cx);
                });
            }))
            .child(
                div()
                    .size(theme.space(20.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icon).size(theme.space(16.0))),
            )
            .when(!collapsed, |this| {
                this.child(div().flex_1().min_w_0().truncate().child(label))
                    .when_some(badge, |this, count| {
                        this.child(CountBadge::new(count).active(is_selected).hide_zero(true))
                    })
            })
    }

    fn render_platform_chip(
        &self,
        pid: PlatformId,
        is_checked: bool,
        count: usize,
        chip_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let collapsed = self.is_collapsed;

        let label = if pid == PlatformId::Other {
            t_static(locale, "nav.platforms_other")
        } else {
            SharedString::new_static(pid.default_label())
        };
        let tip: SharedString = if collapsed {
            label.clone()
        } else {
            format!("{label} · {count}").into()
        };

        let (bg, fg) = if is_checked {
            (palette.bg_fill_control, palette.color_nav_active)
        } else {
            (gpui::transparent_black(), palette.text_tertiary)
        };

        v_flex()
            .id(SharedString::from(format!("sidebar-plat-{}", pid.as_str())))
            .when_else(
                pid == PLATFORM_IDS[0],
                |this| this.track_focus(&self.first_platform_focus),
                |this| this.tab_index(0),
            )
            .role(Role::CheckBox)
            .aria_label(tip.clone())
            .aria_toggled(if is_checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .focus_visible(|s| s.opacity(1.0).border_color(palette.brand_primary))
            .flex_1()
            .min_w_0()
            .h(theme.space(chip_height))
            .gap(px(1.0))
            .items_center()
            .justify_center()
            .rounded(theme.radii.sm)
            .border_1()
            .border_color(gpui::transparent_black())
            .bg(bg)
            .text_color(fg)
            .when(!is_checked, |this| this.opacity(0.45))
            .cursor_pointer()
            .hover(|s| {
                s.opacity(1.0)
                    .bg(if is_checked {
                        palette.bg_fill_control_hover
                    } else {
                        palette.bg_hover
                    })
                    .text_color(palette.text_primary)
            })
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.app_store.update(cx, |store, cx| {
                    store.toggle_platform(pid, cx);
                });
            }))
            .child(
                div()
                    .h(theme.space(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(YeziIcon::for_platform(pid.as_str())).size(theme.space(16.0))),
            )
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .text_size(px(10.0 * theme.ui_scale.factor()))
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .font_features(crate::components::count_badge::tabular_nums())
                        .line_height(relative(1.2))
                        .child(count.to_string()),
                )
            })
    }

    fn render_account_capsule(&self, item_height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let collapsed = self.is_collapsed;
        let oauth_user = self.app_store.read(cx).library.oauth_user.clone();

        let tooltip_text: SharedString = match &oauth_user {
            Some(u) if u.is_expired => t_args(
                locale,
                "sidebar.account_expired_tooltip",
                &[("user", u.login.as_str())],
            )
            .into(),
            Some(u) => t_args(
                locale,
                "sidebar.account_logged_tooltip",
                &[("user", u.login.as_str())],
            )
            .into(),
            None => t(locale, "sidebar.account_login_tooltip")
                .to_string()
                .into(),
        };

        let is_expired = oauth_user.as_ref().is_some_and(|u| u.is_expired);

        h_flex()
            .id("sidebar-account-capsule")
            .tab_index(0)
            .role(Role::Button)
            .aria_label(tooltip_text.clone())
            .focus_visible(|s| s.border_color(palette.brand_primary))
            .h(theme.space(item_height))
            .flex_shrink_0()
            .when(collapsed, |this| {
                this.w(theme.space(44.0)).mx_auto().justify_center()
            })
            .when(!collapsed, |this| this.w_full().px(px(7.0)).gap(px(8.0)))
            .items_center()
            .rounded(theme.radii.sm)
            .border_1()
            .border_color(if is_expired {
                palette.status_warning.alpha(0.40)
            } else {
                gpui::transparent_black()
            })
            .bg(if is_expired {
                palette.status_warning_bg
            } else {
                gpui::transparent_black()
            })
            .text_color(if is_expired {
                palette.status_warning
            } else {
                palette.text_secondary
            })
            .text_size(theme.typography.base)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .cursor_pointer()
            .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.app_store.update(cx, |store, cx| {
                    store.navigation.view_focus = Some(ViewFocus::SettingsAccount);
                    if !store.navigate(ViewType::Settings, cx) {
                        cx.notify();
                    }
                });
            }))
            .map(|this| match oauth_user {
                Some(user) => {
                    let display = if user.is_expired {
                        t_static(locale, "sidebar.account_expired_tag")
                    } else {
                        truncate_login(&user.login).into()
                    };
                    let has_avatar = !user.avatar_url.trim().is_empty();
                    this.child(
                        div()
                            .relative()
                            .size(theme.space(20.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(has_avatar, |d| {
                                d.child(
                                    CachedAvatar::new(user.login.clone(), px(18.0))
                                        .src_url(user.avatar_url.clone())
                                        .dimmed(user.is_expired),
                                )
                            })
                            .when(!has_avatar, |d| {
                                d.child(
                                    div()
                                        .size(px(6.0))
                                        .rounded_full()
                                        .bg(palette.status_success),
                                )
                            })
                            .when(user.is_expired, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .right(px(-2.0))
                                        .bottom(px(-2.0))
                                        .size(px(7.0))
                                        .rounded_full()
                                        .bg(palette.status_warning)
                                        .border_1()
                                        .border_color(palette.bg_panel),
                                )
                            }),
                    )
                    .when(!collapsed, |d| {
                        d.child(div().flex_1().min_w_0().truncate().child(display))
                    })
                }
                None => this
                    .child(
                        div()
                            .size(theme.space(20.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(YeziIcon::ForgeGithub).size(theme.space(16.0))),
                    )
                    .when(!collapsed, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(t_static(locale, "sidebar.account_login_btn")),
                        )
                    }),
            })
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app_store
            .read(cx)
            .track(crate::stores::Resource::Updates, window);
        crate::frame_trace::count("render.sidebar");
        let collapsed = self.is_collapsed;

        let (
            current_view,
            updates_count,
            favorites_count,
            pending_count,
            selected_platforms,
            platform_counts,
        ) = {
            let store = self.app_store.read(cx);
            (
                store.current_view(),
                store.sidebar_updates_count(),
                store.sidebar_favorites_count(),
                store.sidebar_pending_count(),
                store.platform_filter.selected_platforms.clone(),
                store.sidebar_platform_counts(),
            )
        };

        let badge_of = |view: ViewType| -> Option<usize> {
            match view {
                ViewType::Installed => Some(updates_count),
                ViewType::Favorites => Some(favorites_count),
                ViewType::Pending => Some(pending_count),
                _ => None,
            }
        };

        let discovery_views: Vec<ViewType> = VIEW_TYPES
            .iter()
            .copied()
            .filter(|v| nav_slot_and_icon(*v).0 == NavSlot::Discovery)
            .collect();
        let asset_views: Vec<ViewType> = VIEW_TYPES
            .iter()
            .copied()
            .filter(|v| nav_slot_and_icon(*v).0 == NavSlot::Assets)
            .collect();
        let footer_views: Vec<ViewType> = VIEW_TYPES
            .iter()
            .copied()
            .filter(|v| nav_slot_and_icon(*v).0 == NavSlot::Footer)
            .collect();

        let selected_count = PLATFORM_IDS
            .iter()
            .filter(|id| selected_platforms.contains(id))
            .count();
        let is_all_platforms = selected_count == PLATFORM_IDS.len();
        let scale = YeziTheme::global(cx).ui_scale.factor();
        let width = self.width() * scale;
        // 视口紧凑挡位（对齐 `layout-sidebar.css` @container max-height: 570px / 500px）
        let window_h = f32::from(window.viewport_size().height) / scale;
        let (nav_h, chip_h, pad_bottom, item_gap, group_gap) = if window_h <= 500.0 {
            (26.0, 26.0, 4.0, 0.0, 2.0)
        } else if window_h <= 570.0 {
            (
                if collapsed { 29.0 } else { 28.0 },
                if collapsed { 26.0 } else { 31.0 },
                6.0,
                1.0,
                6.0,
            )
        } else {
            (
                if collapsed { 32.0 } else { 30.0 },
                if collapsed { 28.0 } else { 34.0 },
                8.0,
                2.0,
                10.0,
            )
        };

        let row_chunks: Vec<&[PlatformId]> = if collapsed {
            PLATFORM_IDS.chunks(2).collect()
        } else {
            PLATFORM_IDS.chunks(3).collect()
        };

        let discovery_items: Vec<_> = discovery_views
            .into_iter()
            .map(|v| self.render_nav_item(v, current_view, badge_of(v), nav_h, cx))
            .collect();
        let asset_items: Vec<_> = asset_views
            .into_iter()
            .map(|v| self.render_nav_item(v, current_view, badge_of(v), nav_h, cx))
            .collect();
        let footer_items: Vec<_> = footer_views
            .into_iter()
            .map(|v| self.render_nav_item(v, current_view, badge_of(v), nav_h, cx))
            .collect();
        let platform_rows: Vec<_> = row_chunks
            .into_iter()
            .map(|chunk| {
                let chips: Vec<_> = chunk
                    .iter()
                    .map(|&pid| {
                        self.render_platform_chip(
                            pid,
                            selected_platforms.contains(&pid),
                            platform_counts.get(pid),
                            chip_h,
                            cx,
                        )
                    })
                    .collect();
                h_flex().w_full().gap(px(4.0)).children(chips)
            })
            .collect();
        let account_capsule = self.render_account_capsule(nav_h, cx);
        self.controls.clear();
        let header = self.render_header(cx);

        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        // 分组间隔：展开态由分组标题区分，只留白；折叠态没有标题，画一条短线
        let group_divider = || {
            if collapsed {
                div()
                    .h(px(1.0))
                    .w(px(32.0))
                    .my(px(6.0))
                    .mx_auto()
                    .bg(palette.border_default)
            } else {
                div().h(px(group_gap)).flex_shrink_0()
            }
        };

        let nav = v_flex()
            .id("yezi-sidebar-nav")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(if collapsed { 0.0 } else { 8.0 }))
            .pb(px(pad_bottom))
            .gap(px(item_gap))
            .when(collapsed, |this| this.items_center())
            // 发现
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .px(px(8.0))
                        .pt(px(4.0))
                        .pb(px(2.0))
                        .line_height(relative(1.3))
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.xs)
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .child(t_static(locale, "nav.groups.discovery")),
                )
            })
            .children(discovery_items)
            .child(group_divider())
            // 管理
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .px(px(8.0))
                        .pt(px(4.0))
                        .pb(px(2.0))
                        .line_height(relative(1.3))
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.xs)
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .child(t_static(locale, "nav.groups.assets")),
                )
            })
            .children(asset_items)
            .child(group_divider())
            // 平台
            .when(!collapsed, |this| {
                let all_tip: SharedString = t(locale, "nav.platforms_show_all").into();
                let counts_hint: SharedString = t(locale, "nav.platforms_counts_hint").into();
                this.child(
                    h_flex()
                        .id("sidebar-platform-head")
                        .items_center()
                        .gap(px(6.0))
                        .pl(px(8.0))
                        .pr(px(8.0))
                        .pt(px(4.0))
                        .pb(px(2.0))
                        .tooltip(move |window, cx| {
                            Tooltip::new(counts_hint.clone()).build(window, cx)
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .line_height(relative(1.3))
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.xs)
                                .font_weight(FONT_WEIGHT_MEDIUM)
                                .child(t_static(locale, "nav.groups.platforms")),
                        )
                        .child(
                            div()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.xs)
                                .font_features(crate::components::count_badge::tabular_nums())
                                .child(format!("{selected_count}/{}", PLATFORM_IDS.len())),
                        )
                        .when(!is_all_platforms, |d| {
                            d.child(
                                div()
                                    .id("sidebar-platform-reset")
                                    .tab_index(0)
                                    .role(Role::Button)
                                    .aria_label(all_tip.clone())
                                    .focus_visible(|s| s.border_color(palette.brand_primary))
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(theme.radii.xs)
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .bg(gpui::transparent_black())
                                    .text_color(palette.text_tertiary)
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_REGULAR)
                                    .line_height(relative(1.4))
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(palette.bg_hover)
                                            .text_color(palette.text_primary)
                                            .border_color(palette.border_highlight)
                                    })
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(all_tip.clone()).build(window, cx)
                                    })
                                    .on_click(cx.listener(
                                        |this, event: &gpui::ClickEvent, window, cx| {
                                            this.app_store.update(cx, |store, cx| {
                                                store.reset_platform_filter(cx);
                                            });
                                            // The reset button disappears; keep keyboard focus in the filters.
                                            if event.is_keyboard() {
                                                this.first_platform_focus.focus(window, cx);
                                            }
                                        },
                                    ))
                                    .child(t_static(locale, "nav.platforms_show_all")),
                            )
                        }),
                )
            })
            .child(
                v_flex()
                    .when(collapsed, |d| {
                        d.w(theme.space(44.0)).mx_auto().pt(px(2.0)).pb(px(4.0))
                    })
                    .when(!collapsed, |d| d.w_full().px(px(8.0)).py(px(2.0)))
                    .gap(px(4.0))
                    .children(platform_rows),
            )
            // Fixed Footer: Settings + AccountCapsule
            .child(
                v_flex()
                    .w_full()
                    .mt_auto()
                    .pt(px(8.0))
                    .gap(px(2.0))
                    .when(collapsed, |d| d.items_center())
                    .children(footer_items)
                    .child(account_capsule),
            );

        v_flex()
            .id("yezi-sidebar")
            .role(Role::Navigation)
            .aria_label(t(locale, "sidebar.main_nav_aria"))
            .w(width)
            .min_w(width)
            .max_w(width)
            .h_full()
            .flex_shrink_0()
            .bg(palette.bg_panel)
            .border_r_1()
            .border_color(palette.border_subtle)
            .child(header)
            .child(nav)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{size, AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::db::CustomAppEntry;
    use yezi_core::github::models::CatalogItem;
    use yezi_core::models::{AppCore, AppSummary, InstalledApp, UpdateItem, VersionSource};

    fn dummy_app(id: &str, platforms: Vec<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: id.to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "desc".to_string(),
                stars: 10,
                forks: 1,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "Dev".to_string(),
                is_verified: true,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: platforms.into_iter().map(str::to_string).collect(),
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[test]
    fn sidebar_covers_all_9_view_types_without_duplicates() {
        let mut seen = std::collections::HashSet::new();
        for &v in &VIEW_TYPES {
            assert!(seen.insert(v), "duplicate view type: {v:?}");
            let _ = nav_slot_and_icon(v);
        }
        assert_eq!(seen.len(), 9);
    }

    #[gpui::test]
    fn sidebar_keyboard_reaches_every_route_and_filter_with_either_width(cx: &mut TestAppContext) {
        use crate::components::app_card::press_card_key;

        for collapsed in [false, true] {
            let ((store, sidebar), window) =
                crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                    gpui_component::init(cx);
                    Locale::init(cx, Locale::EnUs);
                    theme::init(cx);
                    let store = AppStore::init(cx);
                    store.update(cx, |s, cx| {
                        s.navigate(ViewType::Settings, cx);
                        s.reset_platform_filter(cx);
                    });

                    let sidebar = cx.new(|cx| {
                        let mut sidebar = Sidebar::new(store.clone(), cx);
                        sidebar.set_collapsed(collapsed, cx);
                        sidebar
                    });

                    ((store, sidebar.clone()), Root::new(sidebar, window, cx))
                });
            let mut vcx = VisualTestContext::from_window(window.into(), cx);
            vcx.simulate_resize(size(px(1120.), px(720.)));
            vcx.update(|window, cx| {
                theme::set_ui_scale(theme::UiScale::Scale150, Some(window), cx);
                theme::set_font_scale(theme::FontScale::Large, Some(window), cx);
                window.draw(cx).clear(cx);
            });

            // The header toggle comes first; two presses leave the width as it was.
            let is_collapsed =
                |vcx: &VisualTestContext| sidebar.read_with(vcx, |s, _| s.is_collapsed());
            press_card_key(&mut vcx, "tab");
            press_card_key(&mut vcx, "enter");
            assert_eq!(is_collapsed(&vcx), !collapsed);
            press_card_key(&mut vcx, "space");
            assert_eq!(is_collapsed(&vcx), collapsed);

            for (index, &view) in VIEW_TYPES.iter().enumerate().take(VIEW_TYPES.len() - 1) {
                press_card_key(&mut vcx, "tab");
                press_card_key(&mut vcx, if index % 2 == 0 { "enter" } else { "space" });
                assert_eq!(store.read_with(&vcx, |s, _| s.current_view()), view);
            }
            for (index, platform) in PLATFORM_IDS.iter().enumerate() {
                press_card_key(&mut vcx, "tab");
                press_card_key(&mut vcx, "space");
                assert!(!store.read_with(&vcx, |s, _| {
                    s.platform_filter.selected_platforms.contains(platform)
                }));
                if index == 0 && !collapsed {
                    press_card_key(&mut vcx, "shift-tab");
                    press_card_key(&mut vcx, "enter");
                    assert_eq!(
                        store.read_with(&vcx, |s, _| s.platform_filter.selected_platforms.len()),
                        PLATFORM_IDS.len(),
                    );
                    // Once it hides, the reset action returns focus to the first platform.
                    press_card_key(&mut vcx, "space");
                    assert!(!store.read_with(&vcx, |s, _| {
                        s.platform_filter.selected_platforms.contains(platform)
                    }));
                }
            }

            press_card_key(&mut vcx, "tab");
            press_card_key(&mut vcx, "enter");
            assert_eq!(
                store.read_with(&vcx, |s, _| s.current_view()),
                ViewType::Settings
            );
            press_card_key(&mut vcx, "tab");
            press_card_key(&mut vcx, "space");
            assert_eq!(
                store.read_with(&vcx, |s, _| s.navigation.view_focus),
                Some(ViewFocus::SettingsAccount),
            );
        }
    }

    #[gpui::test]
    fn sidebar_badges_follow_hide_zero_and_platform_chips_filter_and_reset(
        cx: &mut TestAppContext,
    ) {
        let ((store, sidebar), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.catalog.set_full_catalog_apps(vec![
                        dummy_app("acme/win", vec!["windows"]),
                        dummy_app("acme/mac", vec!["macos", "linux"]),
                    ]);
                    s.library.set_installed_apps(vec![InstalledApp {
                        app_id: "acme/win".to_string(),
                        app_name: "Win".to_string(),
                        version: "1.0.0".to_string(),
                        version_source: VersionSource::Auto,
                        install_path: "C:/win".to_string(),
                        install_method: "msi".to_string(),
                        install_scope: None,
                        installed_at: 1,
                        asset_name: "win.msi".to_string(),
                        asset_sha256: "abc".to_string(),
                        uninstall_command: None,
                        icon: None,
                        icon_bg: None,
                    }]);
                    s.library.updates = vec![UpdateItem {
                        app_id: "acme/win".to_string(),
                        app_name: "Win".to_string(),
                        current_version: "1.0.0".to_string(),
                        latest_version: "2.0.0".to_string(),
                        changelog: String::new(),
                        icon: None,
                        icon_bg: None,
                    }];
                    // Favorites count = 0 initially, pending count = 1.
                    s.library.set_custom_app_entries(vec![CustomAppEntry {
                        id: "acme/draft".to_string(),
                        status: "draft".to_string(),
                        pr_url: None,
                        archived: false,
                        created_at: 1,
                        updated_at: 1,
                        item: CatalogItem {
                            id: "acme/draft".to_string(),
                            name: "Draft".to_string(),
                            owner: "acme".to_string(),
                            repo: "draft".to_string(),
                            icon: String::new(),
                            icon_bg: String::new(),
                            description: "d".to_string(),
                            description_en: None,
                            stars: 0,
                            forks: 0,
                            license: "MIT".to_string(),
                            default_version: "0.1.0".to_string(),
                            category: "dev".to_string(),
                            category_name: "Dev".to_string(),
                            aliases: Vec::new(),
                            platforms: vec!["windows".to_string()],
                            homepage: None,
                            added_at: None,
                            released_at: None,
                            alternatives: Vec::new(),
                            is_verified: false,
                            install_dirs: Vec::new(),
                            search_subdirs: Vec::new(),
                            publishers: Vec::new(),
                            identifiers: std::collections::HashMap::new(),
                        },
                    }]);
                    cx.notify();
                });

                let st_win = store.clone();

                let sb = cx.new(|cx| Sidebar::new(st_win, cx));

                ((store, sb.clone()), Root::new(sb, window, cx))
            });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(260.0), px(800.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.sidebar_updates_count(), 1);
            assert_eq!(s.sidebar_favorites_count(), 0);
            assert_eq!(s.sidebar_pending_count(), 1);
            assert!(!CountBadge::new(s.sidebar_favorites_count())
                .hide_zero(true)
                .should_render());
            assert!(CountBadge::new(s.sidebar_updates_count())
                .hide_zero(true)
                .should_render());
            assert!(CountBadge::new(s.sidebar_pending_count())
                .hide_zero(true)
                .should_render());
            let plat_counts = s.sidebar_platform_counts();
            assert_eq!(plat_counts.get(PlatformId::Windows), 1);
            assert_eq!(plat_counts.get(PlatformId::Macos), 1);
            assert_eq!(plat_counts.get(PlatformId::Linux), 1);
        });

        // Toggle Windows off -> updates count drops to 0, then reset restores all 6 platforms.
        store.update(&mut vcx, |s, cx| s.toggle_platform(PlatformId::Windows, cx));
        cx.read(|cx| {
            let s = store.read(cx);
            assert!(!s
                .platform_filter
                .selected_platforms
                .contains(&PlatformId::Windows));
            assert_eq!(s.sidebar_updates_count(), 0);
            assert!(!CountBadge::new(s.sidebar_updates_count())
                .hide_zero(true)
                .should_render());
        });

        store.update(&mut vcx, |s, cx| s.reset_platform_filter(cx));
        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.platform_filter.selected_platforms.len(), 6);
            assert_eq!(s.sidebar_updates_count(), 1);
        });

        // Collapsed state renders cleanly.
        sidebar.update(&mut vcx, |sb, cx| {
            assert!(sb.toggle_collapsed(cx));
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}
