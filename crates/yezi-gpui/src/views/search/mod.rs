//! 搜索结果页（`SearchResultsView`）：本地精选+本地库即时检索（含开源平替匹配）、
//! 显式触发在线 GitHub 搜索、分页加载更多与侧栏平台分布上报。

pub mod online_section;
pub mod search_controller;

pub use online_section::{render_online_section, OnlineSectionProps};
pub use search_controller::{
    load_more_online, match_alternative_hint, queue_row_icons, trigger_online_search,
    ONLINE_PULL_COOLDOWN_MS, SEARCH_LOCAL_PAGE,
};

use crate::assets::YeziIcon;
use crate::components::{AppCard, AppCardVariant, CountBadge, FilterEmptyState, StatusTag};
use crate::i18n::{t, Locale};
use crate::stores::{AppEvent, AppStore, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::time::{Duration, Instant};

/// 搜索结果视图实体。
pub struct SearchResultsView {
    app_store: Entity<AppStore>,
    local_visible_count: usize,
    last_query: String,
    last_pull_at: Option<Instant>,
    _subscriptions: Vec<Subscription>,
}

impl SearchResultsView {
    pub fn new(app_store: Entity<AppStore>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_query = app_store.read(cx).catalog.search_query.clone();
        let sub = cx.observe(&app_store, |this, store, cx| {
            this.on_store_changed(store, cx);
        });
        let sub_ev = cx.subscribe(&app_store, |this, store, event: &AppEvent, cx| {
            if let AppEvent::ViewNearBottom { view } = event {
                if *view == ViewType::Home {
                    let s = store.read(cx);
                    if !s.catalog.search_query.trim().is_empty() {
                        let total_local = s.search_platform_filtered_apps().len();
                        this.on_near_bottom(total_local, cx);
                    }
                }
            }
        });
        Self {
            app_store,
            local_visible_count: SEARCH_LOCAL_PAGE,
            last_query: initial_query,
            last_pull_at: None,
            _subscriptions: vec![sub, sub_ev],
        }
    }

    fn on_store_changed(&mut self, store: Entity<AppStore>, cx: &mut Context<Self>) {
        let s = store.read(cx);
        let q = s.catalog.search_query.clone();
        if q != self.last_query {
            self.last_query = q;
            self.local_visible_count = SEARCH_LOCAL_PAGE;
        }
        if s.current_view() == ViewType::Home && !s.catalog.search_query.trim().is_empty() {
            let local_slice: Vec<_> = s
                .search_platform_filtered_apps()
                .into_iter()
                .take(self.local_visible_count)
                .collect();
            if !local_slice.is_empty() {
                let store_c = store.clone();
                cx.defer(move |cx| {
                    queue_row_icons(&store_c, &local_slice, cx);
                });
            }
        }
        cx.notify();
    }

    /// 供外层滚动容器接近底部时调用：先扩本地分片，在线活跃时带冷却防连发续拉下一页。
    pub fn on_near_bottom(&mut self, total_local: usize, cx: &mut Context<Self>) {
        if self.local_visible_count < total_local {
            self.local_visible_count += SEARCH_LOCAL_PAGE;
            cx.notify();
        }
        let can_pull = {
            let s = self.app_store.read(cx);
            s.search.online_has_more
                && !s.search.is_searching_online
                && !s.search.is_loading_online_more
        };
        if can_pull {
            let cooled = self
                .last_pull_at
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(ONLINE_PULL_COOLDOWN_MS));
            if cooled {
                self.last_pull_at = Some(Instant::now());
                let store = self.app_store.clone();
                load_more_online(&store, cx);
            }
        }
    }
}

impl Render for SearchResultsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (
            query,
            platform_empty,
            local_filtered,
            online_filtered,
            raw_online_count,
            is_searching_local,
            is_searching_online,
            online_search_performed,
            online_has_more,
            is_loading_online_more,
            online_error,
        ) = {
            let s = self.app_store.read(cx);
            (
                s.catalog.search_query.clone(),
                s.platform_filter.is_empty(),
                s.search_platform_filtered_apps(),
                s.platform_filtered_online_apps(),
                s.catalog.online_apps.len(),
                s.search.is_searching_local,
                s.search.is_searching_online,
                s.search.online_search_performed,
                s.search.online_has_more,
                s.search.is_loading_online_more,
                s.search.online_error,
            )
        };

        if platform_empty {
            let store_reset = self.app_store.clone();
            return v_flex()
                .id("search-filter-empty")
                .w_full()
                .pt(px(24.0))
                .child(
                    FilterEmptyState::new(
                        "search-platform-reset",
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

        let local_total = local_filtered.len();
        let local_has_more = self.local_visible_count < local_total;
        let local_cards: Vec<AnyElement> = local_filtered
            .into_iter()
            .take(self.local_visible_count)
            .enumerate()
            .map(|(ix, app)| {
                let alt_hint = match_alternative_hint(&app, &query);
                let mut card = AppCard::new(
                    SharedString::from(format!("search-local-{ix}-{}", app.core.id)),
                    app,
                )
                .variant(AppCardVariant::CompactRow)
                .bind_app_store(self.app_store.clone(), cx);
                if let Some(target) = alt_hint {
                    card = card.alternative_hint(target);
                }
                card.into_any_element()
            })
            .collect();

        let online_el = render_online_section(
            OnlineSectionProps {
                app_store: &self.app_store,
                online_filtered_apps: &online_filtered,
                raw_online_count,
                is_searching_local,
                is_searching_online,
                online_search_performed,
                online_has_more,
                is_loading_online_more,
                online_error,
            },
            cx,
        );

        v_flex()
            .id("search-results-view")
            .w_full()
            .gap(px(12.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(YeziIcon::Package)
                            .size(px(15.0))
                            .text_color(palette.text_primary),
                    )
                    .child(
                        div()
                            .text_color(palette.text_primary)
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(t(locale, "search.local_results").to_string()),
                    )
                    .child(CountBadge::new(local_total))
                    .when(!query.trim().is_empty(), |this| {
                        this.child(StatusTag::new(query.trim().to_string()).tone(NoticeTone::Info))
                    }),
            )
            .when(local_cards.is_empty(), |this| {
                this.child(
                    div()
                        .id("search-local-empty")
                        .p(px(18.0))
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.base)
                        .child(t(locale, "search.local_empty").to_string()),
                )
            })
            .when(!local_cards.is_empty(), |this| {
                this.child(v_flex().w_full().gap(px(4.0)).children(local_cards))
            })
            .when(local_has_more, |this| {
                this.child(
                    div().w_full().flex().justify_center().py(px(6.0)).child(
                        Button::new("search-local-load-more")
                            .secondary()
                            .small()
                            .label(t(locale, "search.local_load_more").to_string())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.local_visible_count += SEARCH_LOCAL_PAGE;
                                cx.notify();
                            })),
                    ),
                )
            })
            .child(online_el)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{size, AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::collections::BTreeSet;
    use yezi_core::models::{AppCore, AppSummary};

    fn make_alt_app(id: &str, name: &str, alts: Vec<&str>, platforms: Vec<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: name.to_string(),
                description_en: Some(format!("{name} description")),
                owner: "acme".to_string(),
                repo: name.to_lowercase(),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("{name} 描述"),
                stars: 1000,
                forks: 50,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "graphics".to_string(),
                category_name: "图形设计".to_string(),
                is_verified: true,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: platforms.into_iter().map(str::to_string).collect(),
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                alternatives: alts.into_iter().map(str::to_string).collect(),
            },
        }
    }

    #[test]
    fn alternative_hint_matches_commercial_keywords_only_when_name_misses() {
        let gimp = make_alt_app("gnome/gimp", "GIMP", vec!["Photoshop"], vec!["windows"]);
        assert_eq!(
            match_alternative_hint(&gimp, "photoshop"),
            Some("Photoshop".to_string())
        );
        assert_eq!(match_alternative_hint(&gimp, "gimp"), None);
        assert_eq!(match_alternative_hint(&gimp, ""), None);
    }

    #[gpui::test]
    fn search_view_keeps_sidebar_counts_dedupes_local_union_online_and_renders_filter_empty(
        cx: &mut TestAppContext,
    ) {
        let (store, _view, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.catalog.set_full_catalog_apps(vec![
                    make_alt_app("acme/cat-a", "CatA", vec![], vec!["windows"]),
                    make_alt_app("acme/cat-b", "CatB", vec![], vec!["macos"]),
                ]);
                s.library
                    .set_favorites_from_raw(&["acme/cat-a".to_string()]);
                s.set_search_query("photoshop", cx);
                s.set_search_local_apps(
                    vec![make_alt_app(
                        "gnome/gimp",
                        "GIMP",
                        vec!["Photoshop"],
                        vec!["windows"],
                    )],
                    cx,
                );
                s.set_online_apps(
                    vec![
                        make_alt_app("gnome/gimp", "GIMP", vec![], vec!["linux"]),
                        make_alt_app("acme/krita", "Krita", vec![], vec!["macos", "windows"]),
                    ],
                    cx,
                );
                s.navigate(ViewType::Home, cx);
            });

            let mut slot = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let v = cx.new(|cx| SearchResultsView::new(st_win, window, cx));
                    slot = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
                .unwrap();
            (store, slot.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1000.0), px(720.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Sidebar favorites count stays untouched by search query;
        // Sidebar platform counts reflect deduplicated local ∪ online (gimp has windows+linux, krita has windows+macos).
        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.sidebar_favorites_count(), 1);
            let counts = s.sidebar_platform_counts();
            assert_eq!(counts.windows, 2);
            assert_eq!(counts.linux, 1);
            assert_eq!(counts.macos, 1);
        });

        // Empty platform selection renders FilterEmptyState cleanly
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}
