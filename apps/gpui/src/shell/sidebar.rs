//! 可折叠侧边栏：
//! 发现 / 管理 / 平台三分组（严格遍历 `VIEW_TYPES`）、`hide_zero` `CountBadge`、3×2 平台筛选芯片与底部账号胶囊。

use crate::assets::YeziIcon;
use crate::components::{CachedAvatar, CountBadge};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, PlatformId, ViewFocus, ViewType, PLATFORM_IDS, VIEW_TYPES};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon};

/// 侧栏展开宽度（px）。
pub const SIDEBAR_EXPANDED_WIDTH: f32 = 220.0;
/// 侧栏折叠宽度（px）。
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 56.0;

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

    fn render_nav_item(
        &self,
        view: ViewType,
        current_view: ViewType,
        badge: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (_, icon, i18n_key) = nav_slot_and_icon(view);
        let label: SharedString = t(locale, i18n_key).to_string().into();
        let is_selected = current_view == view;
        let collapsed = self.is_collapsed;
        let icon_color = if is_selected {
            palette.text_primary
        } else {
            palette.text_secondary
        };

        h_flex()
            .id(SharedString::from(format!("sidebar-nav-{}", view.as_str())))
            .h(theme.control(if collapsed { 32.0 } else { 30.0 }))
            .flex_shrink_0()
            .when(collapsed, |this| {
                this.w(px(40.0)).mx_auto().justify_center()
            })
            .when(!collapsed, |this| this.w_full().px(px(8.0)).gap(px(8.0)))
            .items_center()
            .rounded(theme.radii.sm)
            .border_1()
            .border_color(if is_selected {
                palette.border_nav_active
            } else {
                gpui::transparent_black()
            })
            .bg(if is_selected {
                palette.bg_nav_active
            } else {
                gpui::transparent_black()
            })
            .text_color(if is_selected {
                palette.text_primary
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
                    .size(theme.space(18.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(icon)
                            .size(theme.space(15.0))
                            .text_color(icon_color),
                    ),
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
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let collapsed = self.is_collapsed;

        let label = if pid == PlatformId::Other {
            t(locale, "nav.platforms_other").to_string()
        } else {
            pid.default_label().to_string()
        };
        let tip: SharedString = if collapsed {
            label.into()
        } else {
            format!("{label} · {count}").into()
        };

        let (bg, border, fg) = if is_checked {
            (
                palette.bg_nav_active,
                palette.border_nav_active,
                palette.text_primary,
            )
        } else {
            (
                gpui::transparent_black(),
                palette.border_subtle,
                palette.text_tertiary,
            )
        };

        v_flex()
            .id(SharedString::from(format!("sidebar-plat-{}", pid.as_str())))
            .flex_1()
            .min_w_0()
            .py(px(if collapsed { 5.0 } else { 4.0 }))
            .px(px(4.0))
            .gap(px(2.0))
            .items_center()
            .justify_center()
            .rounded(theme.radii.sm)
            .border_1()
            .border_color(border)
            .bg(bg)
            .when(!is_checked, |this| this.opacity(0.65))
            .cursor_pointer()
            .hover(|s| {
                s.bg(palette.bg_hover)
                    .border_color(palette.border_highlight)
            })
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.app_store.update(cx, |store, cx| {
                    store.toggle_platform(pid, cx);
                });
            }))
            .child(
                Icon::new(YeziIcon::for_platform(pid.as_str()))
                    .size(px(13.0))
                    .text_color(fg),
            )
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .text_color(if is_checked {
                            palette.text_secondary
                        } else {
                            palette.text_tertiary
                        })
                        .text_size(theme.typography.xs)
                        .font_features(crate::components::count_badge::tabular_nums())
                        .line_height(relative(1.1))
                        .child(count.to_string()),
                )
            })
    }

    fn render_account_capsule(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
            .h(theme.control(if collapsed { 32.0 } else { 30.0 }))
            .flex_shrink_0()
            .when(collapsed, |this| {
                this.w(px(40.0)).mx_auto().justify_center()
            })
            .when(!collapsed, |this| this.w_full().px(px(8.0)).gap(px(8.0)))
            .items_center()
            .rounded(theme.radii.sm)
            .border_1()
            .border_color(if is_expired {
                palette.status_warning
            } else {
                palette.border_subtle
            })
            .bg(if is_expired {
                palette.status_warning_bg
            } else {
                palette.bg_card
            })
            .text_color(if is_expired {
                palette.status_warning
            } else {
                palette.text_secondary
            })
            .text_size(theme.typography.sm)
            .cursor_pointer()
            .hover(|s| {
                s.bg(palette.bg_hover)
                    .border_color(palette.border_highlight)
                    .text_color(palette.text_primary)
            })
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
                        t(locale, "sidebar.account_expired_tag").to_string()
                    } else {
                        truncate_login(&user.login)
                    };
                    this.child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .child(
                                CachedAvatar::new(user.login.clone(), px(18.0))
                                    .src_url(user.avatar_url.clone())
                                    .dimmed(user.is_expired),
                            )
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
                        Icon::new(YeziIcon::ForgeGithub)
                            .size(px(14.0))
                            .text_color(palette.text_secondary),
                    )
                    .when(!collapsed, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(t(locale, "sidebar.account_login_btn").to_string()),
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
        let width = self.width() * YeziTheme::global(cx).ui_scale.factor();

        let row_chunks: Vec<&[PlatformId]> = if collapsed {
            PLATFORM_IDS.chunks(2).collect()
        } else {
            PLATFORM_IDS.chunks(3).collect()
        };

        let discovery_items: Vec<_> = discovery_views
            .into_iter()
            .map(|v| self.render_nav_item(v, current_view, badge_of(v), cx))
            .collect();
        let asset_items: Vec<_> = asset_views
            .into_iter()
            .map(|v| self.render_nav_item(v, current_view, badge_of(v), cx))
            .collect();
        let footer_items: Vec<_> = footer_views
            .into_iter()
            .map(|v| self.render_nav_item(v, current_view, badge_of(v), cx))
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
                            cx,
                        )
                    })
                    .collect();
                h_flex().w_full().gap(px(4.0)).children(chips)
            })
            .collect();
        let account_capsule = self.render_account_capsule(cx);

        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        v_flex()
            .id("yezi-sidebar")
            .overflow_y_scroll()
            .w(width)
            .min_w(width)
            .max_w(width)
            .h_full()
            .flex_shrink_0()
            .bg(palette.bg_panel)
            .border_r_1()
            .border_color(palette.border_subtle)
            .px(px(if collapsed { 4.0 } else { 8.0 }))
            .py(px(8.0))
            .gap(px(2.0))
            // 发现
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .px(px(8.0))
                        .pt(px(2.0))
                        .pb(px(2.0))
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.sm)
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .child(t(locale, "nav.groups.discovery").to_string()),
                )
            })
            .children(discovery_items)
            .child(
                div()
                    .h(px(1.0))
                    .my(px(4.0))
                    .mx(px(if collapsed { 8.0 } else { 6.0 }))
                    .bg(palette.border_subtle),
            )
            // 管理
            .when(!collapsed, |this| {
                this.child(
                    div()
                        .px(px(8.0))
                        .pt(px(2.0))
                        .pb(px(2.0))
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.sm)
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .child(t(locale, "nav.groups.assets").to_string()),
                )
            })
            .children(asset_items)
            .child(
                div()
                    .h(px(1.0))
                    .my(px(4.0))
                    .mx(px(if collapsed { 8.0 } else { 6.0 }))
                    .bg(palette.border_subtle),
            )
            // 平台
            .when(!collapsed, |this| {
                let all_tip: SharedString = t(locale, "nav.platforms_show_all").into();
                this.child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(8.0))
                        .py(px(2.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_MEDIUM)
                                .child(t(locale, "nav.groups.platforms").to_string()),
                        )
                        .child(
                            div()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.xs)
                                .font_features(crate::components::count_badge::tabular_nums())
                                .child(format!("{selected_count}/{}", PLATFORM_IDS.len())),
                        )
                        .child(
                            div()
                                .id("sidebar-platform-reset")
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(theme.radii.xs)
                                .border_1()
                                .border_color(if is_all_platforms {
                                    palette.border_subtle
                                } else {
                                    palette.brand_primary
                                })
                                .bg(if is_all_platforms {
                                    gpui::transparent_black()
                                } else {
                                    palette.brand_subtle
                                })
                                .text_color(if is_all_platforms {
                                    palette.text_tertiary
                                } else {
                                    palette.brand_primary
                                })
                                .text_size(theme.typography.xs)
                                .font_weight(if is_all_platforms {
                                    FONT_WEIGHT_MEDIUM
                                } else {
                                    FONT_WEIGHT_SEMIBOLD
                                })
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(palette.bg_hover)
                                        .text_color(palette.text_primary)
                                        .border_color(palette.border_highlight)
                                })
                                .tooltip(move |window, cx| {
                                    Tooltip::new(all_tip.clone()).build(window, cx)
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app_store.update(cx, |store, cx| {
                                        store.reset_platform_filter(cx);
                                    });
                                }))
                                .child(t(locale, "nav.platforms_show_all").to_string()),
                        ),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .px(px(if collapsed { 2.0 } else { 4.0 }))
                    .py(px(2.0))
                    .gap(px(4.0))
                    .children(platform_rows),
            )
            // Fixed Footer: Settings + AccountCapsule
            .child(
                v_flex()
                    .mt_auto()
                    .pt(px(6.0))
                    .gap(px(4.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .children(footer_items)
                    .child(account_capsule),
            )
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
    fn sidebar_badges_follow_hide_zero_and_platform_chips_filter_and_reset(
        cx: &mut TestAppContext,
    ) {
        let (store, sidebar, handle) = cx.update(|cx| {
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

            let mut sb_entity = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let sb = cx.new(|cx| Sidebar::new(st_win, cx));
                    sb_entity = Some(sb.clone());
                    cx.new(|cx| Root::new(sb, window, cx))
                })
                .unwrap();
            (store, sb_entity.unwrap(), handle)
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

        // Collapse and expand renders cleanly.
        sidebar.update(&mut vcx, |sb, cx| {
            assert!(sb.toggle_collapsed(cx));
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}
