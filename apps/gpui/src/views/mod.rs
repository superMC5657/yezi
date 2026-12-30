//! 主窗口视图路由注册表与 [`ViewShell`] 容器。

pub mod categories;
pub mod favorites;
pub mod featured;
pub mod installed;
pub mod latest;
pub mod launchpad;
pub mod pending;
pub mod plugins;
pub mod search;
pub mod settings;
pub mod trends;
pub mod view_shell;
pub(crate) mod viewport;

pub(crate) use view_shell::content_gutter;
pub use view_shell::{ViewScrollMemory, ViewShell};

use crate::stores::{AppStore, ViewType};
use gpui::{div, AnyElement, App, AppContext as _, Entity, IntoElement, Window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// 视图路由槽位：将 `Home` 细分为精选主页与搜索结果态，其余一一对应剩余 9 个一级视图。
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
    Plugins,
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
            ViewType::Plugins => Self::Plugins,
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
            Self::Plugins => ViewType::Plugins,
            Self::Settings => ViewType::Settings,
        }
    }
}

/// 离屏时丢弃引用，重入直接读取最新候选，不逐条回放离屏期间的变更。
#[derive(Default)]
struct RouteCandidates {
    ids: Option<Rc<Vec<String>>>,
    platform_revision: u64,
}

enum RouteChange {
    Entered,
    Changed,
    CountsChanged,
    Unchanged,
    Left,
    Inactive,
}

impl RouteCandidates {
    fn lookup<'a>(
        &self,
        store: &'a AppStore,
        key: &str,
    ) -> Option<&'a yezi_core::models::AppSummary> {
        self.ids
            .as_ref()?
            .binary_search_by(|id| id.as_str().cmp(key))
            .ok()?;
        store.catalog.merged_by_key(key)
    }

    fn sync(&mut self, route: ViewRoute, store: &AppStore) -> RouteChange {
        if ViewRoute::from_store(store) != route {
            return if self.ids.take().is_some() {
                RouteChange::Left
            } else {
                RouteChange::Inactive
            };
        }
        let ids = store.allowed_catalog_ids();
        let counts_changed = self.platform_revision != store.catalog.platform_revision;
        self.platform_revision = store.catalog.platform_revision;
        match self.ids.replace(ids.clone()) {
            None => RouteChange::Entered,
            Some(prev) if !Rc::ptr_eq(&ids, &prev) => RouteChange::Changed,
            Some(_) if counts_changed => RouteChange::CountsChanged,
            Some(_) => RouteChange::Unchanged,
        }
    }
}

pub type ViewBuilderFn = Rc<dyn Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement>;

/// 集中视图路由器：按 [`ViewRoute`] 注册视图构建器，未注册路由渲染为空容器。
#[derive(Clone, Default)]
pub struct ViewRouter {
    builders: HashMap<ViewRoute, ViewBuilderFn>,
}

impl ViewRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 预注册全量主窗口视图（六个发现/内容视图 + 五个管理/设置视图），均按首次访问惰性创建。
    pub fn with_all_routes() -> Self {
        let installed: Rc<RefCell<Option<Entity<installed::InstalledView>>>> =
            Rc::new(RefCell::new(None));
        let favorites: Rc<RefCell<Option<Entity<favorites::FavoritesView>>>> =
            Rc::new(RefCell::new(None));
        let pending: Rc<RefCell<Option<Entity<pending::PendingView>>>> =
            Rc::new(RefCell::new(None));
        let plugins: Rc<RefCell<Option<Entity<plugins::PluginPanel>>>> =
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
            .with_route(ViewRoute::Plugins, move |store, window, cx| {
                let entity = plugins
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        cx.new(|cx| plugins::PluginPanel::page(store.clone(), window, cx))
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

    /// 预注册六个发现与内容视图（精选、搜索结果、最新入库、分类、趋势榜、广场），均按首次访问惰性创建，确保 `Launchpad` 等按需视图不在启动阶段发起请求。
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

    /// 注册或替换某个视图路由的渲染构建器。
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
        div().into_any_element()
    }
}
