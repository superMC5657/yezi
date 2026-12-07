//! 主窗口视图路由注册表与 [`ViewShell`] 容器（Group 3 / 4 各视图实现后在此注册替换占位面板）。

pub mod categories;
pub mod favorites;
pub mod featured;
pub mod installed;
pub mod latest;
pub mod launchpad;
pub mod pending;
pub mod search;
pub mod settings;
pub mod trends;
pub mod view_shell;

pub use view_shell::{ViewScrollMemory, ViewShell, CONTENT_MAX_WIDTH};

use crate::assets::YeziIcon;
use crate::components::{
    AppCard, AppCardVariant, CountBadge, FeaturedCardGrid, FilterEmptyState, StatusTag,
};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, ViewFocus, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
};
use gpui_component::{h_flex, v_flex, Icon};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// 视图路由槽位：将 `Home` 细分为精选主页与搜索结果态，其余一一对应 9 个一级视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewRoute {
    Featured,
    HomeSearch,
    Latest,
    Categories,
    Trends,
    Launchpad,
    Pending,
    Installed,
    Favorites,
    Settings,
}

impl ViewRoute {
    pub fn from_store(store: &AppStore) -> Self {
        match store.current_view() {
            ViewType::Home => {
                if store.catalog.search_query.trim().is_empty() {
                    Self::Featured
                } else {
                    Self::HomeSearch
                }
            }
            ViewType::Latest => Self::Latest,
            ViewType::Categories => Self::Categories,
            ViewType::Trends => Self::Trends,
            ViewType::Launchpad => Self::Launchpad,
            ViewType::Pending => Self::Pending,
            ViewType::Installed => Self::Installed,
            ViewType::Favorites => Self::Favorites,
            ViewType::Settings => Self::Settings,
        }
    }

    pub const fn view_type(self) -> ViewType {
        match self {
            Self::Featured | Self::HomeSearch => ViewType::Home,
            Self::Latest => ViewType::Latest,
            Self::Categories => ViewType::Categories,
            Self::Trends => ViewType::Trends,
            Self::Launchpad => ViewType::Launchpad,
            Self::Pending => ViewType::Pending,
            Self::Installed => ViewType::Installed,
            Self::Favorites => ViewType::Favorites,
            Self::Settings => ViewType::Settings,
        }
    }
}

pub type ViewBuilderFn = Rc<dyn Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement>;

/// 集中视图路由器：支持按 [`ViewRoute`] 注册实际视图构建器，未注册路由回退到对应占位面板。
#[derive(Clone, Default)]
pub struct ViewRouter {
    builders: HashMap<ViewRoute, ViewBuilderFn>,
}

impl ViewRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 预注册全量主窗口视图（Group 3 六大发现/内容视图 + Group 4 四大管理/设置视图），均按首次访问惰性创建。
    pub fn with_all_routes() -> Self {
        let installed: Rc<RefCell<Option<Entity<installed::InstalledView>>>> =
            Rc::new(RefCell::new(None));
        let favorites: Rc<RefCell<Option<Entity<favorites::FavoritesView>>>> =
            Rc::new(RefCell::new(None));
        let pending: Rc<RefCell<Option<Entity<pending::PendingView>>>> =
            Rc::new(RefCell::new(None));
        let settings: Rc<RefCell<Option<Entity<settings::SettingsView>>>> =
            Rc::new(RefCell::new(None));

        Self::with_discovery_routes()
            .with_route(ViewRoute::Installed, move |store, window, cx| {
                let entity = installed
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| installed::InstalledView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::Favorites, move |store, window, cx| {
                let entity = favorites
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| favorites::FavoritesView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::Pending, move |store, window, cx| {
                let entity = pending
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| pending::PendingView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::Settings, move |store, window, cx| {
                let entity = settings
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| settings::SettingsView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
    }

    /// 预注册 Group 3 六大发现与内容视图（精选、搜索结果、最新入库、分类、趋势榜、广场），均按首次访问惰性创建，确保 `Launchpad` 等按需视图不在启动阶段发起请求。
    pub fn with_discovery_routes() -> Self {
        let featured: Rc<RefCell<Option<Entity<featured::FeaturedView>>>> =
            Rc::new(RefCell::new(None));
        let search: Rc<RefCell<Option<Entity<search::SearchResultsView>>>> =
            Rc::new(RefCell::new(None));
        let latest: Rc<RefCell<Option<Entity<latest::LatestView>>>> = Rc::new(RefCell::new(None));
        let categories: Rc<RefCell<Option<Entity<categories::CategoriesView>>>> =
            Rc::new(RefCell::new(None));
        let trends: Rc<RefCell<Option<Entity<trends::TrendsView>>>> = Rc::new(RefCell::new(None));
        let launchpad: Rc<RefCell<Option<Entity<launchpad::LaunchpadView>>>> =
            Rc::new(RefCell::new(None));

        Self::new()
            .with_route(ViewRoute::Featured, move |store, window, cx| {
                let entity = featured
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| featured::FeaturedView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::HomeSearch, move |store, window, cx| {
                let entity = search
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| search::SearchResultsView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::Latest, move |store, window, cx| {
                let entity = latest
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| latest::LatestView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::Categories, move |store, window, cx| {
                let entity = categories
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| categories::CategoriesView::new(store.clone(), window, cx))
                    })
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::Trends, move |store, _window, cx| {
                let entity = trends
                    .borrow_mut()
                    .get_or_insert_with(|| cx.new(|cx| trends::TrendsView::new(store.clone(), cx)))
                    .clone();
                entity.into_any_element()
            })
            .with_route(ViewRoute::Launchpad, move |store, _window, cx| {
                let entity = launchpad
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| launchpad::LaunchpadView::new(store.clone(), cx))
                    })
                    .clone();
                entity.into_any_element()
            })
    }

    /// 注册或替换某个视图路由的渲染构建器（供 Group 3 / 4 接入）。
    pub fn register(
        &mut self,
        route: ViewRoute,
        builder: impl Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement + 'static,
    ) {
        self.builders.insert(route, Rc::new(builder));
    }

    pub fn with_route(
        mut self,
        route: ViewRoute,
        builder: impl Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.register(route, builder);
        self
    }

    pub fn render_active(
        &self,
        app_store: &Entity<AppStore>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let route = ViewRoute::from_store(app_store.read(cx));
        if let Some(builder) = self.builders.get(&route) {
            return builder(app_store, window, cx);
        }
        render_placeholder_view(route, app_store, cx)
    }
}

fn view_icon(view: ViewType) -> YeziIcon {
    match view {
        ViewType::Home => YeziIcon::House,
        ViewType::Latest => YeziIcon::Sparkles,
        ViewType::Categories => YeziIcon::LayoutGrid,
        ViewType::Trends => YeziIcon::Rocket,
        ViewType::Launchpad => YeziIcon::Megaphone,
        ViewType::Pending => YeziIcon::Inbox,
        ViewType::Installed => YeziIcon::Package,
        ViewType::Favorites => YeziIcon::Star,
        ViewType::Settings => YeziIcon::Settings,
    }
}

fn view_title_key(view: ViewType) -> &'static str {
    match view {
        ViewType::Home => "nav.items.home",
        ViewType::Latest => "nav.items.latest",
        ViewType::Categories => "nav.items.categories",
        ViewType::Trends => "nav.items.trends",
        ViewType::Launchpad => "nav.items.launchpad",
        ViewType::Pending => "nav.items.pending",
        ViewType::Installed => "nav.items.installed",
        ViewType::Favorites => "nav.items.favorites",
        ViewType::Settings => "nav.items.settings",
    }
}

/// 壳层占位视图（Group 3 / 4 实现前提供与 `AppStore` 状态一致的可交互预览面板）。
pub fn render_placeholder_view(
    route: ViewRoute,
    app_store: &Entity<AppStore>,
    cx: &App,
) -> AnyElement {
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let store = app_store.read(cx);
    let view = route.view_type();
    let title: SharedString = match route {
        ViewRoute::HomeSearch => t(locale, "search.local_results").into(),
        _ => t(locale, view_title_key(view)).into(),
    };

    if store.platform_filter.is_empty() && route != ViewRoute::Settings {
        let store_reset = app_store.clone();
        return v_flex()
            .w_full()
            .gap(px(16.0))
            .child(
                FilterEmptyState::new(
                    "shell-platform-empty-reset",
                    t(locale, "featured.empty_title").to_string(),
                    t(locale, "featured.reset_device_filter").to_string(),
                    move |_, _, cx| {
                        store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                    },
                )
                .icon(YeziIcon::Search)
                .description(t(locale, "featured.empty_desc").to_string()),
            )
            .into_any_element();
    }

    match route {
        ViewRoute::Featured => {
            let apps = store.catalog_platform_filtered_apps();
            let count = apps.len();
            let cards: Vec<AnyElement> = apps
                .into_iter()
                .take(8)
                .enumerate()
                .map(|(ix, app)| {
                    AppCard::new(
                        SharedString::from(format!("placeholder-feat-{ix}-{}", app.core.id)),
                        app,
                    )
                    .variant(AppCardVariant::FeaturedCard)
                    .bind_app_store(app_store.clone(), cx)
                    .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .gap(px(16.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Icon::new(YeziIcon::House)
                                .size(px(16.0))
                                .text_color(palette.text_primary),
                        )
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.lg)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(t(locale, "featured.hero_title").to_string()),
                        )
                        .child(CountBadge::new(count)),
                )
                .when(!cards.is_empty(), |this| {
                    this.child(FeaturedCardGrid::new("placeholder-featured-grid", cards))
                })
                .into_any_element()
        }
        ViewRoute::HomeSearch => {
            let query = store.catalog.search_query.clone();
            let apps = store.search_platform_filtered_apps();
            let count = apps.len();
            let cards: Vec<AnyElement> = apps
                .into_iter()
                .take(24)
                .enumerate()
                .map(|(ix, app)| {
                    AppCard::new(
                        SharedString::from(format!("placeholder-search-{ix}-{}", app.core.id)),
                        app,
                    )
                    .variant(AppCardVariant::CompactRow)
                    .bind_app_store(app_store.clone(), cx)
                    .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .gap(px(12.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Icon::new(YeziIcon::Search)
                                .size(px(15.0))
                                .text_color(palette.text_primary),
                        )
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.lg)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(title),
                        )
                        .child(CountBadge::new(count))
                        .when(!query.trim().is_empty(), |this| {
                            this.child(StatusTag::new(query).tone(NoticeTone::Info))
                        }),
                )
                .when(cards.is_empty(), |this| {
                    this.child(
                        div()
                            .p(px(20.0))
                            .rounded(theme.radii.lg)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .bg(palette.bg_card)
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.base)
                            .child(t(locale, "search.local_empty").to_string()),
                    )
                })
                .when(!cards.is_empty(), |this| {
                    this.child(v_flex().w_full().gap(px(4.0)).children(cards))
                })
                .into_any_element()
        }
        ViewRoute::Settings => {
            let account_focused = store.navigation.view_focus == Some(ViewFocus::SettingsAccount);
            v_flex()
                .w_full()
                .gap(px(14.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Icon::new(view_icon(view))
                                .size(px(16.0))
                                .text_color(palette.text_primary),
                        )
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.lg)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(title),
                        ),
                )
                .child(
                    v_flex()
                        .id("settings-account")
                        .p(px(14.0))
                        .gap(px(6.0))
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(if account_focused {
                            palette.brand_primary
                        } else {
                            palette.border_default
                        })
                        .bg(palette.bg_card)
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.base)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(t(locale, "oauth.title").to_string()),
                        )
                        .child(
                            div()
                                .text_color(palette.text_secondary)
                                .text_size(theme.typography.sm)
                                .child(match &store.library.oauth_user {
                                    Some(u) => u.login.clone(),
                                    None => t(locale, "sidebar.account_login_btn").to_string(),
                                }),
                        ),
                )
                .into_any_element()
        }
        _ => {
            let count = match route {
                ViewRoute::Latest | ViewRoute::Categories | ViewRoute::Trends => {
                    store.catalog_platform_filtered_apps().len()
                }
                ViewRoute::Pending => store.sidebar_pending_count(),
                ViewRoute::Installed => store.filtered_installed_apps().len(),
                ViewRoute::Favorites => store.sidebar_favorites_count(),
                ViewRoute::Launchpad => 0,
                ViewRoute::Featured | ViewRoute::HomeSearch | ViewRoute::Settings => 0,
            };

            v_flex()
                .w_full()
                .gap(px(12.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Icon::new(view_icon(view))
                                .size(px(16.0))
                                .text_color(palette.text_primary),
                        )
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.lg)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(title),
                        )
                        .child(CountBadge::new(count).hide_zero(route == ViewRoute::Launchpad)),
                )
                .into_any_element()
        }
    }
}
