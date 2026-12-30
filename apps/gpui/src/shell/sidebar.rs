//! 可折叠、可拖动调宽的全高侧边栏：品牌与折叠按钮、两组导航（严格遍历 `VIEW_TYPES`）、
//! 底部的平台筛选，以及共用一行的账号入口与设置。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{CachedAvatar, CountBadge};
use crate::i18n::{t, t_args, t_static, Locale};
use crate::shell::platform_filter::PlatformFilter;
use crate::shell::titlebar::TITLEBAR_HEIGHT;
use crate::shell::window_controls::NativeControls;
use crate::stores::{AppStore, ViewFocus, ViewType, VIEW_TYPES};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, img, prelude::FluentBuilder as _, px, AnyElement, Context, Div, ElementId, Entity,
    FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Toggled,
    Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon};
use yezi_core::config::get_project_config;
use yezi_core::db::UI_PREF_SIDEBAR_WIDTH;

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
    /// 底部账号入口右侧，只显示图标。
    Footer,
}

fn views_in(slot: NavSlot) -> impl Iterator<Item = ViewType> {
    VIEW_TYPES
        .into_iter()
        .filter(move |view| nav_slot_and_icon(*view).0 == slot)
}

/// 侧栏一行的外框，导航项、平台筛选与账号入口共用；底色与文字颜色由各行决定。
pub(super) fn sidebar_row(
    id: impl Into<ElementId>,
    label: SharedString,
    height: f32,
    collapsed: bool,
    theme: &YeziTheme,
) -> Stateful<Div> {
    let focus = theme.palette.focus_ring;
    h_flex()
        .id(id)
        .tab_index(0)
        .role(Role::Button)
        .aria_label(label)
        .focus_visible(move |s| s.border_color(focus))
        .h(theme.space(height))
        .flex_shrink_0()
        .map(|row| {
            if collapsed {
                row.w(theme.space(44.0)).mx_auto().justify_center()
            } else {
                row.w_full().px(px(7.0)).gap(px(8.0))
            }
        })
        .items_center()
        .rounded(theme.radii.sm)
        // 透明边框只供键盘焦点着色
        .border_1()
        .border_color(gpui::transparent_black())
        .text_size(theme.typography.base)
        .font_weight(FONT_WEIGHT_MEDIUM)
        .cursor_pointer()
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
        ViewType::Pending => (NavSlot::Assets, YeziIcon::Inbox, "nav.items.pending"),
        ViewType::Installed => (NavSlot::Assets, YeziIcon::Package, "nav.items.installed"),
        ViewType::Favorites => (NavSlot::Assets, YeziIcon::Star, "nav.items.favorites"),
        ViewType::Plugins => (NavSlot::Assets, YeziIcon::Puzzle, "nav.items.plugins"),
        ViewType::Settings => (NavSlot::Footer, YeziIcon::Settings, "nav.items.settings"),
    }
}

/// 一次拖动的起点：按下时的指针位置与侧栏宽度。
#[derive(Clone, Copy)]
struct ResizeStart {
    x: gpui::Pixels,
    width: f32,
}

/// 可折叠侧边导航栏视图。
pub struct Sidebar {
    app_store: Entity<AppStore>,
    is_collapsed: bool,
    /// 展开时的宽度，单位是标准像素（见 `docs/guides/layout.md`）。
    expanded_width: f32,
    resizing: Option<ResizeStart>,
    toggle_focus: FocusHandle,
    controls: NativeControls,
    _subscription: Subscription,
}

impl Sidebar {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&app_store, |_, _, cx| {
            crate::frame_trace::count("observe.sidebar");
            cx.notify();
        });
        let saved_width =
            YeziGlobal::try_global(cx).and_then(|global| global.ui_pref(UI_PREF_SIDEBAR_WIDTH));
        Self {
            app_store,
            is_collapsed: false,
            expanded_width: get_project_config()
                .layout
                .saved_sidebar_width(saved_width.as_deref()),
            resizing: None,
            toggle_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            controls: NativeControls::default(),
            _subscription: subscription,
        }
    }

    pub(super) fn width(&self) -> gpui::Pixels {
        px(if self.is_collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            self.expanded_width
        })
    }

    pub(super) fn expanded_width(&self) -> f32 {
        self.expanded_width
    }

    pub(super) fn is_resizing(&self) -> bool {
        self.resizing.is_some()
    }

    pub(super) fn begin_resize(&mut self, x: gpui::Pixels, cx: &mut Context<Self>) {
        self.resizing = Some(ResizeStart {
            x,
            width: self.expanded_width,
        });
        cx.notify();
    }

    /// 宽度跟随指针；松手前不保存。
    pub(super) fn resize_to(&mut self, x: gpui::Pixels, cx: &mut Context<Self>) {
        let Some(start) = self.resizing else {
            return;
        };
        let moved = YeziTheme::global(cx).standard(x - start.x);
        self.set_width(start.width + moved, cx);
    }

    pub(super) fn end_resize(&mut self, cx: &mut Context<Self>) {
        let Some(start) = self.resizing.take() else {
            return;
        };
        if start.width != self.expanded_width {
            self.save_width(cx);
        }
        cx.notify();
    }

    pub(super) fn reset_width(&mut self, cx: &mut Context<Self>) {
        if self.set_width(get_project_config().layout.sidebar_width, cx) {
            self.save_width(cx);
        }
    }

    pub(super) fn nudge_width(&mut self, step: f32, cx: &mut Context<Self>) {
        if self.set_width(self.expanded_width + step, cx) {
            self.save_width(cx);
        }
    }

    /// 限制在上下限内；返回宽度是否有变化。
    fn set_width(&mut self, width: f32, cx: &mut Context<Self>) -> bool {
        let width = get_project_config().layout.clamp_sidebar_width(width);
        let changed = width != self.expanded_width;
        if changed {
            self.expanded_width = width;
            cx.notify();
        }
        changed
    }

    fn save_width(&self, cx: &Context<Self>) {
        if let Some(global) = YeziGlobal::try_global(cx) {
            drop(global.set_ui_pref(cx, UI_PREF_SIDEBAR_WIDTH, self.expanded_width.to_string()));
        }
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
            .focus_visible(|s| s.border_color(palette.focus_ring))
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
        let (slot, icon, i18n_key) = nav_slot_and_icon(view);
        let label: SharedString = t_static(locale, i18n_key);
        let is_selected = current_view == view;
        let collapsed = self.is_collapsed;
        let icon_only = collapsed || slot == NavSlot::Footer;
        let id = SharedString::from(format!("sidebar-nav-{}", view.as_str()));

        sidebar_row(id, label.clone(), item_height, collapsed, theme)
            .aria_toggled(if is_selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .when(collapsed, |this| this.my(px(1.0)))
            .when(icon_only && !collapsed, |this| {
                this.w(theme.space(30.0)).px(px(0.0)).justify_center()
            })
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
            .hover(|s| {
                s.bg(if is_selected {
                    palette.bg_nav_active
                } else {
                    palette.bg_hover
                })
                .text_color(palette.text_primary)
            })
            .when(icon_only, |this| {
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
            .when(!icon_only, |this| {
                this.child(div().flex_1().min_w_0().truncate().child(label))
                    .when_some(badge, |this, count| {
                        this.child(CountBadge::new(count).active(is_selected).hide_zero(true))
                    })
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

        sidebar_row(
            "sidebar-account-capsule",
            tooltip_text.clone(),
            item_height,
            collapsed,
            theme,
        )
        // 与设置共用一行，占满剩余宽度
        .when(!collapsed, |this| this.flex_1().min_w_0())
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
                    user.login.clone().into()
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

        let (current_view, updates_count, favorites_count, pending_count, plugins_count) = {
            let store = self.app_store.read(cx);
            (
                store.current_view(),
                store.sidebar_updates_count(),
                store.sidebar_favorites_count(),
                store.sidebar_pending_count(),
                store.plugins.as_ref().map_or(0, |s| s.updates.len()),
            )
        };

        let badge_of = |view: ViewType| -> Option<usize> {
            match view {
                ViewType::Installed => Some(updates_count),
                ViewType::Favorites => Some(favorites_count),
                ViewType::Pending => Some(pending_count),
                ViewType::Plugins => Some(plugins_count),
                _ => None,
            }
        };

        let scale = YeziTheme::global(cx).ui_scale.factor();
        let width = self.width() * scale;
        // 视口紧凑挡位（对齐 `layout-sidebar.css` @container max-height: 570px / 500px）
        let window_h = f32::from(window.viewport_size().height) / scale;
        let (nav_h, pad_bottom, item_gap, group_gap) = if window_h <= 500.0 {
            (if collapsed { 29.0 } else { 26.0 }, 4.0, 0.0, 6.0)
        } else if window_h <= 570.0 {
            (if collapsed { 29.0 } else { 28.0 }, 6.0, 1.0, 10.0)
        } else {
            (if collapsed { 32.0 } else { 30.0 }, 8.0, 2.0, 16.0)
        };

        let mut nav_items = |slot| -> Vec<_> {
            views_in(slot)
                .map(|v| {
                    self.render_nav_item(v, current_view, badge_of(v), nav_h, cx)
                        .into_any_element()
                })
                .collect()
        };
        let discovery_items = nav_items(NavSlot::Discovery);
        let asset_items = nav_items(NavSlot::Assets);
        let footer_items = nav_items(NavSlot::Footer);
        let account_capsule = self.render_account_capsule(nav_h, cx);
        self.controls.clear();
        let header = self.render_header(cx);

        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        // 组名只给读屏软件，组间用留白区分；折叠态图标密集，改画一条短线
        let nav_group = |key: &'static str, items: Vec<AnyElement>| {
            v_flex()
                .id(key)
                .role(Role::Group)
                .aria_label(t_static(locale, key))
                .w_full()
                .flex_shrink_0()
                .gap(px(item_gap))
                .children(items)
        };
        let group_divider = if collapsed {
            div()
                .h(px(1.0))
                .w(px(32.0))
                .my(px(6.0))
                .mx_auto()
                .bg(palette.border_default)
        } else {
            div().h(px(group_gap))
        };

        let nav = v_flex()
            .id("yezi-sidebar-nav")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(if collapsed { 0.0 } else { 8.0 }))
            .pt(px(4.0))
            .pb(px(pad_bottom))
            .child(nav_group("nav.groups.discovery", discovery_items))
            .child(group_divider.flex_shrink_0())
            .child(nav_group("nav.groups.assets", asset_items))
            // 底部：平台筛选一行，账号与设置共用一行
            .child(
                v_flex()
                    .w_full()
                    .mt_auto()
                    .pt(px(8.0))
                    .gap(px(2.0))
                    .child(PlatformFilter::new(
                        &self.app_store,
                        collapsed,
                        nav_h,
                        self.expanded_width,
                    ))
                    .child(
                        div()
                            .flex()
                            .when(collapsed, |row| row.flex_col())
                            .w_full()
                            .items_center()
                            .gap(px(2.0))
                            .child(account_capsule)
                            .children(footer_items),
                    ),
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
            // 底色与右侧分隔线由主壳层绘制，随外框一起滑动
            .pr(px(1.0))
            .child(header)
            .child(nav)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::{PlatformId, PLATFORM_IDS};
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
        assert_eq!(seen.len(), 10);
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

            // The platforms stay folded until the row is opened from the keyboard.
            let selected = |vcx: &VisualTestContext| {
                store.read_with(vcx, |s, _| s.platform_filter.selected_platforms.clone())
            };
            press_card_key(&mut vcx, "tab");
            assert!(vcx.debug_bounds("sidebar-platform-panel").is_none());
            press_card_key(&mut vcx, "enter");
            assert!(vcx.debug_bounds("sidebar-platform-panel").is_some());
            press_card_key(&mut vcx, "tab");
            for platform in &PLATFORM_IDS {
                press_card_key(&mut vcx, "tab");
                press_card_key(&mut vcx, "space");
                assert!(!selected(&vcx).contains(platform));
            }
            assert!(selected(&vcx).is_empty());
            for _ in PLATFORM_IDS {
                press_card_key(&mut vcx, "shift-tab");
            }
            press_card_key(&mut vcx, "enter");
            assert_eq!(selected(&vcx), PlatformId::all_set());

            // Escape folds it again and returns to the row, before the account and settings.
            press_card_key(&mut vcx, "escape");
            assert!(vcx.debug_bounds("sidebar-platform-panel").is_none());
            press_card_key(&mut vcx, "tab");
            press_card_key(&mut vcx, "space");
            assert_eq!(
                store.read_with(&vcx, |s, _| s.navigation.view_focus),
                Some(ViewFocus::SettingsAccount),
            );
            store.update(&mut vcx, |s, cx| s.navigate(ViewType::Home, cx));
            press_card_key(&mut vcx, "tab");
            press_card_key(&mut vcx, "enter");
            assert_eq!(
                store.read_with(&vcx, |s, _| s.current_view()),
                ViewType::Settings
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
                    s.library.replace_updates(vec![UpdateItem {
                        release_target: None,
                        app_id: "acme/win".to_string(),
                        app_name: "Win".to_string(),
                        current_version: "1.0.0".to_string(),
                        latest_version: "2.0.0".to_string(),
                        changelog: String::new(),
                        icon: None,
                        icon_bg: None,
                    }
                    .into()]);
                    // Favorites count = 0 initially, pending count = 1.
                    s.library.set_custom_app_entries(vec![CustomAppEntry {
                        can_delete_archive: false,
                        version_token: "version".into(),
                        id: "acme/draft".to_string(),
                        status: "draft".to_string(),
                        pr_url: None,
                        archived: false,
                        created_at: 1,
                        updated_at: 1,
                        item: CatalogItem {
                            release_repo: None,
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
