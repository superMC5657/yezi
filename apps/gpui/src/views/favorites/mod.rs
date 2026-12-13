//! 星标视图（`FavoritesView`）：
//! 聚合「收藏」「关注」「Star 同步」三页签，统一页内搜索、`UncatalogedJoin` 水合、
//! `WatchReleasesPanel` 新版本提醒面板、`StarredFeed` 会话流，
//! 以及随当前激活页签实时切换的侧边栏平台分布汇报。

pub mod starred_feed;
pub mod uncataloged_join;
pub mod watch_releases_panel;

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppCard, AppCardVariant, EmptyState, FilterEmptyState, SegmentedControl, SegmentedOption,
    SegmentedSize,
};
use crate::i18n::{t, Locale};
use crate::stores::{
    build_apps_by_id, match_platform_set_with_loading, select_platform_counts, AppEvent, AppStore,
    OpenModal, PlatformCounts, ViewType,
};
use crate::theme::YeziTheme;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use starred_feed::StarredFeed;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uncataloged_join::{
    find_missing_uncataloged_ids, hydrate_uncataloged_union, make_favorite_placeholder_summary,
};
use watch_releases_panel::{filter_visible_watch_notifications, render_watch_releases_panel};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FavoritesTab {
    Local,
    Watched,
    Starred,
}

impl FavoritesTab {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Watched => "watched",
            Self::Starred => "starred",
        }
    }

    pub fn parse_tab(value: &str) -> Self {
        match value.trim() {
            "watched" => Self::Watched,
            "starred" => Self::Starred,
            _ => Self::Local,
        }
    }
}

/// 按收藏/关注 ID 列表与目录/未收录水合池组装完整应用摘要（兜底创建占位卡）。
pub fn build_favorite_pool_apps(
    ids: &[String],
    catalog_apps: &[AppSummary],
    extra_apps: &[AppSummary],
) -> Vec<AppSummary> {
    let mut by_id = build_apps_by_id(catalog_apps);
    for extra in extra_apps {
        let key = canonical_lookup_id(&extra.core.id);
        if !key.is_empty() {
            by_id.entry(key).or_insert_with(|| extra.clone());
        }
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw_id in ids {
        let key = canonical_lookup_id(raw_id);
        if key.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        if let Some(found) = by_id.get(&key) {
            out.push(found.clone());
        } else {
            out.push(make_favorite_placeholder_summary(raw_id, false));
        }
    }
    out
}

pub fn matches_favorites_search(app: &AppSummary, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let id = app.core.id.to_lowercase();
    let name = app.core.name.to_lowercase();
    let owner = app.core.owner.to_lowercase();
    let repo = app.core.repo.to_lowercase();
    let desc = app.core.description.to_lowercase();
    let desc_en = app
        .core
        .description_en
        .as_deref()
        .unwrap_or("")
        .to_lowercase();
    id.contains(&q)
        || name.contains(&q)
        || owner.contains(&q)
        || repo.contains(&q)
        || desc.contains(&q)
        || desc_en.contains(&q)
}

/// 收藏/关注页签列表区在可见结果为空时应渲染的空态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolEmptyKind {
    /// 有可见卡片（无需空态）。
    None,
    /// 平台全不选（0/6）或平台筛选筛空：渲染重置平台的 `FilterEmptyState`。
    PlatformFilter,
    /// 原始池为空：渲染引导 `EmptyState`。
    PoolEmpty,
    /// 页内搜索词筛空：渲染清空搜索的 `FilterEmptyState`。
    SearchMiss,
}

/// 判定收藏/关注页签空态：0/6 优先于池空，确保平台全不选时恒给出重置入口。
pub fn resolve_pool_empty_kind(
    visible_count: usize,
    pool_count: usize,
    platform_empty: bool,
    has_query: bool,
) -> PoolEmptyKind {
    if visible_count > 0 {
        PoolEmptyKind::None
    } else if platform_empty {
        PoolEmptyKind::PlatformFilter
    } else if pool_count == 0 {
        PoolEmptyKind::PoolEmpty
    } else if has_query {
        PoolEmptyKind::SearchMiss
    } else {
        PoolEmptyKind::PlatformFilter
    }
}

/// 进入星标视图且用户尚未手动选签时，有新版本提醒则自动落「关注」签。
pub fn should_auto_open_watched(
    user_picked_tab: bool,
    active_tab: FavoritesTab,
    notification_count: usize,
) -> bool {
    !user_picked_tab && active_tab == FavoritesTab::Local && notification_count > 0
}

/// 计算当前星标视图各子页签应向侧边栏汇报的平台统计。
pub fn compute_tab_platform_counts(
    tab: FavoritesTab,
    fav_pool: &[AppSummary],
    watch_pool: &[AppSummary],
    starred_counts: Option<PlatformCounts>,
    resolved_other_ids: &HashSet<String>,
) -> Option<PlatformCounts> {
    match tab {
        FavoritesTab::Local => Some(select_platform_counts(fav_pool, resolved_other_ids)),
        FavoritesTab::Watched => Some(select_platform_counts(watch_pool, resolved_other_ids)),
        FavoritesTab::Starred => starred_counts,
    }
}

use std::rc::Rc;

struct Pools {
    query: String,
    favorites: Vec<AppSummary>,
    watched: Vec<AppSummary>,
    visible_favs: Rc<Vec<AppSummary>>,
    visible_watched: Rc<Vec<AppSummary>>,
}

pub struct FavoritesView {
    pools: Option<Rc<Pools>>,
    app_store: Entity<AppStore>,
    starred_feed: Entity<StarredFeed>,
    active_tab: FavoritesTab,
    search_query: String,
    search_input: Entity<InputState>,
    hydrated_sig: String,
    /// 本次进入视图内用户是否手动切过页签（离页复位）；手动选签后不再自动落「关注」签。
    user_picked_tab: bool,
    last_reported_counts: Option<PlatformCounts>,
    _subscriptions: Vec<Subscription>,
}

impl FavoritesView {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "favorites.search_placeholder"))
        });
        let starred_feed = cx.new(|cx| StarredFeed::new(app_store.clone(), window, cx));

        let sub_input = cx.subscribe(&search_input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let next = state.read(cx).value().to_string();
                if this.search_query != next {
                    this.search_query = next;
                    cx.notify();
                }
            }
        });
        let sub_events = cx.subscribe_in(
            &app_store,
            window,
            |this, _, event: &AppEvent, window, cx| match event {
                AppEvent::ResetPlatformFilter => {
                    this.clear_search(window, cx);
                }
                AppEvent::DataImported | AppEvent::CustomAppsChanged { .. } => {
                    this.hydrated_sig.clear();
                    cx.notify();
                }
                _ => {}
            },
        );
        let sub_store = cx.observe(&app_store, |this, _, cx| {
            this.pools = None;
            this.sync_route_and_hydration(cx);
            cx.notify();
        });
        let sub_starred = cx.observe(&starred_feed, |this, _, cx| {
            this.sync_platform_counts(cx);
            cx.notify();
        });

        let mut view = Self {
            pools: None,
            app_store,
            starred_feed,
            active_tab: FavoritesTab::Local,
            search_query: String::new(),
            search_input,
            hydrated_sig: String::new(),
            user_picked_tab: false,
            last_reported_counts: None,
            _subscriptions: vec![sub_input, sub_events, sub_store, sub_starred],
        };
        view.sync_route_and_hydration(cx);
        view
    }

    pub fn active_tab(&self) -> FavoritesTab {
        self.active_tab
    }

    pub fn set_tab(&mut self, tab: FavoritesTab, cx: &mut Context<Self>) {
        self.user_picked_tab = true;
        self.apply_tab(tab, cx);
    }

    fn apply_tab(&mut self, tab: FavoritesTab, cx: &mut Context<Self>) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.sync_starred_activity(cx);
            self.sync_platform_counts(cx);
            cx.notify();
        }
    }

    /// 仅「Star 同步」签激活且视图在前台时允许 `StarredFeed` 响应滚底续拉（ADR-0019）。
    fn sync_starred_activity(&self, cx: &mut Context<Self>) {
        let active = self.active_tab == FavoritesTab::Starred
            && self.app_store.read(cx).navigation.current_view == ViewType::Favorites;
        self.starred_feed
            .update(cx, |feed, _| feed.set_active(active));
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_query.clear();
        self.search_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn feed(&self) -> Entity<StarredFeed> {
        self.starred_feed.clone()
    }

    fn pools(&mut self, cx: &App) -> Rc<Pools> {
        if let Some(p) = self.pools.as_ref().filter(|p| p.query == self.search_query) {
            return p.clone();
        }

        let store = self.app_store.read(cx);
        let fav_ids: Vec<String> = store.library.favorite_ids.iter().cloned().collect();
        let watch_ids: Vec<String> = store.library.watched_ids.iter().cloned().collect();
        let fav_pool = build_favorite_pool_apps(
            &fav_ids,
            &store.catalog.full_merged_catalog_apps,
            &store.catalog.uncataloged_extra_apps,
        );
        let watch_pool = build_favorite_pool_apps(
            &watch_ids,
            &store.catalog.full_merged_catalog_apps,
            &store.catalog.uncataloged_extra_apps,
        );
        let filter = &store.platform_filter;
        let visible = |pool: &[AppSummary]| {
            Rc::new(
                pool.iter()
                    .filter(|app| {
                        matches_favorites_search(app, &self.search_query)
                            && match_platform_set_with_loading(
                                Some(&app.core.id),
                                &app.core.platforms,
                                &filter.selected_platforms,
                                &filter.resolved_other_ids,
                            )
                    })
                    .cloned()
                    .collect(),
            )
        };
        let pools = Rc::new(Pools {
            query: self.search_query.clone(),
            visible_favs: visible(&fav_pool),
            visible_watched: visible(&watch_pool),
            favorites: fav_pool,
            watched: watch_pool,
        });
        self.pools = Some(pools.clone());
        pools
    }

    fn sync_route_and_hydration(&mut self, cx: &mut Context<Self>) {
        let current_view = self.app_store.read(cx).navigation.current_view;
        if current_view != ViewType::Favorites {
            self.user_picked_tab = false;
            self.sync_starred_activity(cx);
            if self.last_reported_counts.is_some() {
                self.last_reported_counts = None;
                self.app_store.update(cx, |s, cx| {
                    s.report_view_platform_counts(ViewType::Favorites, None, cx);
                });
            }
            return;
        }

        let notification_count = self.app_store.read(cx).library.watch_notifications.len();
        if should_auto_open_watched(self.user_picked_tab, self.active_tab, notification_count) {
            self.user_picked_tab = true;
            self.apply_tab(FavoritesTab::Watched, cx);
        }
        self.sync_starred_activity(cx);
        self.maybe_hydrate_uncataloged(cx);
        self.sync_platform_counts(cx);
    }

    fn maybe_hydrate_uncataloged(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let (fav_ids, watch_ids, catalog_apps) = {
            let store = self.app_store.read(cx);
            (
                store.library.favorite_ids.clone(),
                store.library.watched_ids.clone(),
                store.catalog.full_merged_catalog_apps.clone(),
            )
        };
        let missing_ids = find_missing_uncataloged_ids(&fav_ids, &watch_ids, &catalog_apps);
        let mut sorted_missing = missing_ids.clone();
        sorted_missing.sort();
        let sig = format!("{}:{}", catalog_apps.len(), sorted_missing.join(","));
        if self.hydrated_sig == sig {
            return;
        }
        self.hydrated_sig = sig;
        if missing_ids.is_empty() {
            return;
        }

        spawn_core(
            cx,
            async move { hydrate_uncataloged_union(&core, missing_ids, catalog_apps).await },
            |this, rows, cx| {
                this.app_store.update(cx, |s, cx| {
                    let mut by_id: HashMap<String, AppSummary> = HashMap::new();
                    for item in s.catalog.uncataloged_extra_apps.iter().cloned() {
                        by_id.insert(canonical_lookup_id(&item.core.id), item);
                    }
                    for row in rows {
                        by_id.insert(canonical_lookup_id(&row.core.id), row);
                    }
                    s.set_uncataloged_extra_apps(by_id.into_values().collect(), cx);
                });
                this.sync_platform_counts(cx);
                cx.notify();
            },
        )
        .detach();
    }

    fn sync_platform_counts(&mut self, cx: &mut Context<Self>) {
        if self.app_store.read(cx).navigation.current_view != ViewType::Favorites {
            return;
        }
        let pools = self.pools(cx);
        let (fav_pool, watch_pool) = (&pools.favorites, &pools.watched);
        let starred_counts = self.starred_feed.read(cx).platform_counts(cx);
        let resolved_other = &self.app_store.read(cx).platform_filter.resolved_other_ids;
        let next = compute_tab_platform_counts(
            self.active_tab,
            fav_pool,
            watch_pool,
            starred_counts,
            resolved_other,
        );
        if self.last_reported_counts != next {
            self.last_reported_counts = next;
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Favorites, next, cx);
            });
        }
    }
}

fn card_grid(
    apps: Rc<Vec<AppSummary>>,
    prefix: &'static str,
    store: Entity<AppStore>,
    starred: bool,
    cx: &App,
) -> AnyElement {
    let keys = apps.clone();
    let theme = YeziTheme::global(cx);
    let gap = theme.space(10.);
    crate::views::viewport::Viewport::new(
        prefix,
        apps.len(),
        theme.control(150.),
        move |start, columns, _, cx| {
            h_flex()
                .w_full()
                .gap(gap)
                .pb(gap)
                .children((start..start + columns).map(|ix| {
                    let slot = div().flex_1().min_w_0();
                    let Some(app) = apps.get(ix) else {
                        return slot;
                    };
                    let mut card = AppCard::new(
                        SharedString::from(format!(
                            "{prefix}-{}",
                            canonical_lookup_id(&app.core.id)
                        )),
                        app.clone(),
                    )
                    .variant(AppCardVariant::FeaturedCard)
                    .bind_app_store(store.clone(), cx);
                    if starred {
                        let store = store.clone();
                        card = card.on_move_in(move |summary, _, cx| {
                            store.update(cx, |s, cx| s.move_in_to_draft(summary.clone(), cx));
                        });
                    }
                    slot.child(card)
                }))
                .into_any_element()
        },
    )
    .grid()
    .keyed(move |ix| canonical_lookup_id(&keys[ix].core.id))
    .into_any_element()
}

impl Render for FavoritesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let pools = self.pools(cx);
        let (fav_pool, watch_pool) = (&pools.favorites, &pools.watched);
        let store = self.app_store.read(cx);
        let selected_platforms = store.platform_filter.selected_platforms.clone();
        let watch_notifications = &store.library.watch_notifications;
        let watch_refreshing = store.is_refreshing_watched;
        let visible_favs = pools.visible_favs.clone();
        let visible_watched = pools.visible_watched.clone();
        let visible_watch_notifications = filter_visible_watch_notifications(
            watch_notifications,
            watch_pool,
            &visible_watched,
            &self.search_query,
        );
        let tabs = vec![
            SegmentedOption::new("local", t(locale, "favorites.tab_local"))
                .count(visible_favs.len()),
            SegmentedOption::new("watched", t(locale, "favorites.tab_watched"))
                .count(visible_watched.len()),
            SegmentedOption::new("starred", t(locale, "favorites.tab_starred")),
        ];

        let has_query = !self.search_query.trim().is_empty();
        let platform_empty = selected_platforms.is_empty();
        let store_share = self.app_store.clone();
        let store_refresh = self.app_store.clone();
        let store_explore_fav = self.app_store.clone();
        let store_explore_watch = self.app_store.clone();
        let store_reset_fav = self.app_store.clone();
        let store_reset_watch = self.app_store.clone();
        let share_ids: Vec<String> = match self.active_tab {
            FavoritesTab::Local => fav_pool.iter().map(|a| a.core.id.clone()).collect(),
            FavoritesTab::Watched => watch_pool.iter().map(|a| a.core.id.clone()).collect(),
            FavoritesTab::Starred => Vec::new(),
        };

        let body: AnyElement = match self.active_tab {
            FavoritesTab::Local => match resolve_pool_empty_kind(
                visible_favs.len(),
                fav_pool.len(),
                platform_empty,
                has_query,
            ) {
                PoolEmptyKind::None => {
                    card_grid(visible_favs, "fav-card", self.app_store.clone(), false, cx)
                }
                PoolEmptyKind::PoolEmpty => EmptyState::new()
                    .icon(YeziIcon::Star)
                    .title(t(locale, "favorites.empty_fav_title"))
                    .description(t(locale, "favorites.empty_fav_desc"))
                    .action(
                        Button::new("fav-explore-home")
                            .primary()
                            .small()
                            .label(t(locale, "nav.items.home"))
                            .on_click(move |_, _, cx| {
                                store_explore_fav.update(cx, |s, cx| {
                                    s.navigate(ViewType::Home, cx);
                                });
                            }),
                    )
                    .into_any_element(),
                PoolEmptyKind::SearchMiss => FilterEmptyState::new(
                    "fav-clear-search",
                    t(locale, "favorites.no_match_fav"),
                    t(locale, "favorites.clear_search"),
                    cx.listener(|this, _, window, cx| {
                        this.clear_search(window, cx);
                    }),
                )
                .icon(YeziIcon::Search)
                .description(t(locale, "favorites.no_match_fav_desc"))
                .into_any_element(),
                PoolEmptyKind::PlatformFilter => FilterEmptyState::new(
                    "fav-reset-platform",
                    t(locale, "favorites.fav_filter_empty_title"),
                    t(locale, "favorites.reset_device_filter"),
                    move |_, _, cx| {
                        store_reset_fav.update(cx, |s, cx| {
                            s.reset_platform_filter(cx);
                        });
                    },
                )
                .icon(YeziIcon::Star)
                .description(t(locale, "favorites.filter_empty_desc"))
                .into_any_element(),
            },
            FavoritesTab::Watched => {
                let mut children: Vec<AnyElement> = Vec::new();
                if let Some(panel) = render_watch_releases_panel(
                    &visible_watch_notifications,
                    watch_pool,
                    &store.library,
                    self.app_store.clone(),
                    locale,
                    theme,
                ) {
                    children.push(panel);
                }
                let has_notices = !visible_watch_notifications.is_empty();
                let kind = resolve_pool_empty_kind(
                    visible_watched.len(),
                    watch_pool.len(),
                    platform_empty,
                    has_query,
                );
                match kind {
                    PoolEmptyKind::None => {
                        children.push(card_grid(
                            visible_watched,
                            "watch-card",
                            self.app_store.clone(),
                            false,
                            cx,
                        ));
                    }
                    PoolEmptyKind::PoolEmpty if !has_notices => children.push(
                        EmptyState::new()
                            .icon(YeziIcon::BellRing)
                            .title(t(locale, "favorites.empty_watch_title"))
                            .description(t(locale, "favorites.empty_watch_desc"))
                            .action(
                                Button::new("watch-explore-home")
                                    .primary()
                                    .small()
                                    .label(t(locale, "nav.items.home"))
                                    .on_click(move |_, _, cx| {
                                        store_explore_watch.update(cx, |s, cx| {
                                            s.navigate(ViewType::Home, cx);
                                        });
                                    }),
                            )
                            .into_any_element(),
                    ),
                    PoolEmptyKind::SearchMiss if !has_notices => children.push(
                        FilterEmptyState::new(
                            "watch-clear-search",
                            t(locale, "favorites.no_match_watch"),
                            t(locale, "favorites.clear_search"),
                            cx.listener(|this, _, window, cx| {
                                this.clear_search(window, cx);
                            }),
                        )
                        .icon(YeziIcon::Search)
                        .description(t(locale, "favorites.no_match_watch_desc"))
                        .into_any_element(),
                    ),
                    PoolEmptyKind::PlatformFilter if !has_notices => children.push(
                        FilterEmptyState::new(
                            "watch-reset-platform",
                            t(locale, "favorites.watch_filter_empty_title"),
                            t(locale, "favorites.reset_device_filter"),
                            move |_, _, cx| {
                                store_reset_watch.update(cx, |s, cx| {
                                    s.reset_platform_filter(cx);
                                });
                            },
                        )
                        .icon(YeziIcon::BellRing)
                        .description(t(locale, "favorites.filter_empty_desc"))
                        .into_any_element(),
                    ),
                    _ => {}
                }
                v_flex()
                    .w_full()
                    .gap(px(16.0))
                    .children(children)
                    .into_any_element()
            }
            FavoritesTab::Starred => self.starred_feed.clone().into_any_element(),
        };

        v_flex()
            .id("favorites-view")
            .w_full()
            .gap(px(16.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(12.0))
                    .pb(px(8.0))
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(
                        SegmentedControl::new(
                            "favorites-tabs",
                            self.active_tab.as_str(),
                            tabs,
                            cx.listener(|this, key: &&str, _, cx| {
                                this.set_tab(FavoritesTab::parse_tab(key), cx);
                            }),
                        )
                        .size(SegmentedSize::Compact),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!share_ids.is_empty(), |this| {
                                this.child(
                                    Button::new("fav-share-collection")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .icon(Icon::new(YeziIcon::Share2).size(px(13.0)))
                                        .label(t(locale, "favorites.share_collection"))
                                        .tooltip(t(locale, "favorites.share_collection_tooltip"))
                                        .on_click({
                                            let share_ids = share_ids.clone();
                                            move |_, _, cx| {
                                                let ids = share_ids.clone();
                                                store_share.update(cx, |s, cx| {
                                                    s.open_modal(
                                                        OpenModal::CollectionShare { app_ids: ids },
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                )
                            })
                            .when(matches!(self.active_tab, FavoritesTab::Watched), |this| {
                                this.child(
                                    Button::new("fav-refresh-watched")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .disabled(watch_refreshing)
                                        .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.0)))
                                        .label(if watch_refreshing {
                                            t(locale, "favorites.refreshing_watched")
                                        } else {
                                            t(locale, "favorites.refresh_watched")
                                        })
                                        .on_click(move |_, _, cx| {
                                            store_refresh.update(cx, |s, cx| {
                                                s.refresh_watched_updates(cx);
                                            });
                                        }),
                                )
                            })
                            .when(!matches!(self.active_tab, FavoritesTab::Starred), |this| {
                                this.child(
                                    div().w(px(220.0)).child(
                                        Input::new(&self.search_input).xsmall().cleanable(true),
                                    ),
                                )
                            }),
                    ),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::NavigationStore;
    use gpui::TestAppContext;
    use yezi_core::models::{AppCore, AppSummary};

    fn dummy_summary(id: &str, name: &str, platforms: &[&str]) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: name.to_string(),
                description_en: Some(String::new()),
                owner: "acme".to_string(),
                repo: name.to_lowercase(),
                icon: String::new(),
                icon_bg: crate::theme::DEFAULT_ICON_BG.to_string(),
                description: format!("Desc {name}"),
                stars: 10,
                forks: 0,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                is_verified: false,
                forge: None,
                forge_host: None,
                homepage: None,
                platforms: platforms.iter().map(|s| (*s).to_string()).collect(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[test]
    fn zero_of_six_platforms_always_renders_platform_reset_even_with_empty_pool() {
        assert_eq!(
            resolve_pool_empty_kind(0, 0, true, false),
            PoolEmptyKind::PlatformFilter
        );
        assert_eq!(
            resolve_pool_empty_kind(0, 3, true, true),
            PoolEmptyKind::PlatformFilter
        );
        assert_eq!(
            resolve_pool_empty_kind(0, 0, false, false),
            PoolEmptyKind::PoolEmpty
        );
        assert_eq!(
            resolve_pool_empty_kind(0, 2, false, true),
            PoolEmptyKind::SearchMiss
        );
        assert_eq!(
            resolve_pool_empty_kind(0, 2, false, false),
            PoolEmptyKind::PlatformFilter
        );
        assert_eq!(
            resolve_pool_empty_kind(1, 2, true, true),
            PoolEmptyKind::None
        );
    }

    #[test]
    fn pending_watch_notifications_auto_open_watched_tab_until_user_picks() {
        assert!(should_auto_open_watched(false, FavoritesTab::Local, 2));
        assert!(!should_auto_open_watched(true, FavoritesTab::Local, 2));
        assert!(!should_auto_open_watched(false, FavoritesTab::Local, 0));
        assert!(!should_auto_open_watched(false, FavoritesTab::Starred, 2));
    }

    #[gpui::test]
    fn switching_favorites_tabs_updates_sidebar_platform_counts_and_clears_on_leave(
        cx: &mut TestAppContext,
    ) {
        let store = cx.new(|cx| AppStore::new(cx));
        store.update(cx, |s, cx| {
            s.catalog.full_merged_catalog_apps = vec![
                dummy_summary("org/fav-win", "FavWin", &["windows"]),
                dummy_summary("org/watch-mac", "WatchMac", &["macos"]),
            ];
            s.library.favorite_ids.insert("org/fav-win".to_string());
            s.library.watched_ids.insert("org/watch-mac".to_string());
            s.navigation = NavigationStore::new();
            s.navigation.current_view = ViewType::Favorites;
            cx.notify();
        });

        let (fav_pool, watch_pool) = store.read_with(cx, |s, _| {
            let favs: Vec<String> = s.library.favorite_ids.iter().cloned().collect();
            let watched: Vec<String> = s.library.watched_ids.iter().cloned().collect();
            (
                build_favorite_pool_apps(&favs, &s.catalog.full_merged_catalog_apps, &[]),
                build_favorite_pool_apps(&watched, &s.catalog.full_merged_catalog_apps, &[]),
            )
        });

        let local_counts = compute_tab_platform_counts(
            FavoritesTab::Local,
            &fav_pool,
            &watch_pool,
            None,
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(local_counts.windows, 1);
        assert_eq!(local_counts.macos, 0);

        let watched_counts = compute_tab_platform_counts(
            FavoritesTab::Watched,
            &fav_pool,
            &watch_pool,
            None,
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(watched_counts.windows, 0);
        assert_eq!(watched_counts.macos, 1);

        let starred_empty = compute_tab_platform_counts(
            FavoritesTab::Starred,
            &fav_pool,
            &watch_pool,
            None,
            &HashSet::new(),
        );
        assert_eq!(starred_empty, None);

        store.update(cx, |s, cx| {
            s.report_view_platform_counts(ViewType::Favorites, Some(local_counts), cx);
        });
        assert_eq!(
            store.read_with(cx, |s, _| s.platform_filter.view_platform_counts),
            Some((ViewType::Favorites, local_counts))
        );

        store.update(cx, |s, cx| {
            s.navigate(ViewType::Home, cx);
        });
        assert_eq!(
            store.read_with(cx, |s, _| s.platform_filter.view_platform_counts),
            None
        );
    }
}
