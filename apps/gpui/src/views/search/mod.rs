//! 搜索结果页（`SearchResultsView`）：本地精选+本地库即时检索（含开源平替匹配）、
//! 显式触发在线 GitHub 搜索、分页加载更多与侧栏平台分布上报。

pub mod online_section;
pub mod search_controller;

pub use online_section::{render_online_section, OnlineSectionProps};
pub use search_controller::{
    load_more_online, match_alternative_hint, trigger_online_search, ONLINE_PULL_COOLDOWN_MS,
    SEARCH_LOCAL_PAGE,
};

use crate::assets::YeziIcon;
use crate::components::{AppCard, AppCardVariant, CountBadge, FilterEmptyState};
use crate::i18n::{t_static, Locale};
use crate::stores::{AppEvent, AppStore, ViewType};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::ViewRoute;
use gpui::{
    div, prelude::FluentBuilder as _, px, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PageIntent {
    Pull,
    Button,
    Retry,
}

/// 搜索结果视图实体。
pub struct SearchResultsView {
    app_store: Entity<AppStore>,
    local_visible_count: usize,
    last_query: String,
    was_active: bool,
    last_pull_at: Option<(u64, Instant)>,
    _subscriptions: Vec<Subscription>,
}

impl SearchResultsView {
    pub fn new(app_store: Entity<AppStore>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_query = app_store.read(cx).catalog.search_query.clone();
        let was_active = ViewRoute::from_store(app_store.read(cx)) == ViewRoute::HomeSearch;
        let reader = cx.entity_id();
        if was_active {
            app_store.update(cx, |s, _| s.track_search_reader(reader));
        }
        cx.on_release(move |this, cx| {
            if this.was_active {
                this.app_store
                    .update(cx, |s, cx| s.release_search_reader(reader, cx));
            }
        })
        .detach();
        let sub = cx.observe(&app_store, |this, store, cx| {
            this.on_store_changed(store, cx);
        });
        let sub_ev = cx.subscribe(&app_store, |this, store, event: &AppEvent, cx| {
            if let AppEvent::ViewNearBottom { view } = event {
                if *view == ViewType::Home {
                    let s = store.read(cx);
                    if ViewRoute::from_store(s) == ViewRoute::HomeSearch {
                        let total_local = s.search_projection().local.len();
                        this.on_near_bottom(total_local, cx);
                    }
                }
            }
        });
        Self::kick_pending_local_search(&app_store, cx);
        Self {
            app_store,
            local_visible_count: SEARCH_LOCAL_PAGE,
            last_query: initial_query,
            was_active,
            last_pull_at: None,
            _subscriptions: vec![sub, sub_ev],
        }
    }

    #[cfg(test)]
    pub(crate) fn expand_for_test(&mut self) {
        self.local_visible_count = usize::MAX;
    }

    /// 外部（如 `yezi://search?q=` 深链）仅改写 `catalog.search_query` 时，`begin_query` 会把本地检索
    /// 置为进行中但不会真正发起；在 `Home` 路由上补发一次 `submit_catalog_search` 完成本地检索。
    fn kick_pending_local_search(store: &Entity<AppStore>, cx: &mut Context<Self>) {
        let pending = {
            let s = store.read(cx);
            s.current_view() == ViewType::Home
                && s.search.is_searching_local
                && !s.catalog.search_query.trim().is_empty()
        };
        if !pending {
            return;
        }
        let store = store.clone();
        cx.defer(move |cx| {
            store.update(cx, |s, cx| {
                let q = s.catalog.search_query.clone();
                if s.search.is_searching_local && ViewRoute::from_store(s) == ViewRoute::HomeSearch
                {
                    s.submit_catalog_search(q, cx);
                }
            });
        });
    }

    fn on_store_changed(&mut self, store: Entity<AppStore>, cx: &mut Context<Self>) {
        let s = store.read(cx);
        let active = ViewRoute::from_store(s) == ViewRoute::HomeSearch;
        let was_active = std::mem::replace(&mut self.was_active, active);
        if !active {
            if s.catalog.search_query != self.last_query {
                self.last_query.clear();
            }
            if was_active {
                let reader = cx.entity_id();
                store.update(cx, |s, cx| s.release_search_reader(reader, cx));
            }
            return;
        }
        let query = &s.catalog.search_query;
        let query_changed = query != &self.last_query;
        if query_changed {
            self.last_query.clone_from(query);
        }
        if !was_active {
            let reader = cx.entity_id();
            store.update(cx, |s, _| s.track_search_reader(reader));
            if !query_changed {
                Self::kick_pending_local_search(&store, cx);
            }
        }
        if query_changed {
            self.local_visible_count = SEARCH_LOCAL_PAGE;
            self.last_pull_at = None;
            if let Some(shell) = crate::views::ViewShell::try_global(cx) {
                shell.update(cx, |v, cx| {
                    if v.memory().active_key() == (ViewType::Home, true) {
                        v.set_scroll_y(0.);
                        cx.notify();
                    }
                });
            }
            Self::kick_pending_local_search(&store, cx);
        }
        cx.notify();
    }

    /// 通用近底通知只扩展本地列表，不发起在线请求。
    pub fn on_near_bottom(&mut self, total_local: usize, cx: &mut Context<Self>) {
        if self.local_visible_count < total_local {
            self.local_visible_count += SEARCH_LOCAL_PAGE;
            cx.notify();
        }
    }

    fn request_more(&mut self, seq: u64, page: u32, intent: PageIntent, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        let search = &store.search;
        // 同一帧内按钮、滚轮可能先后命中；L1 命中会同步推进页码。
        if ViewRoute::from_store(store) != ViewRoute::HomeSearch
            || search.search_seq != seq
            || search.online_page != page
            || !search.online_has_more
            || search.is_searching_online
            || search.is_loading_online_more
            || search.online_more_error.is_some() != (intent == PageIntent::Retry)
        {
            return;
        }
        if intent == PageIntent::Pull
            && self.last_pull_at.is_some_and(|(last_seq, at)| {
                last_seq == seq && at.elapsed() < Duration::from_millis(ONLINE_PULL_COOLDOWN_MS)
            })
        {
            return;
        }
        self.last_pull_at = Some((seq, Instant::now()));
        load_more_online(&self.app_store, cx);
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
            local_unfiltered_count,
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
            let projection = s.search_projection();
            (
                s.catalog.search_query.clone(),
                s.platform_filter.is_empty(),
                projection.raw_local,
                projection.local.clone(),
                projection.online.clone(),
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
                        t_static(locale, "featured.empty_title"),
                        t_static(locale, "featured.reset_device_filter"),
                        move |_, _, cx| {
                            store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                        },
                    )
                    .icon(YeziIcon::Search)
                    .description(t_static(locale, "featured.empty_desc")),
                )
                .into_any_element();
        }

        let local_total = local_filtered.len();
        let local_filtered_out =
            !is_searching_local && local_total == 0 && local_unfiltered_count > 0;
        let store_reset_local = self.app_store.clone();
        let local_has_more = self.local_visible_count < local_total;
        let local_count = self.local_visible_count.min(local_total);
        let store = self.app_store.clone();
        let term = query.clone();
        let seq = self.app_store.read(cx).search.search_seq;
        let keys = local_filtered.clone();
        let local_cards =
            crate::components::AppRowList::new("search-local", local_count, move |ix, _, cx| {
                let app = local_filtered[ix].clone();
                let alt_hint = match_alternative_hint(&app, &term);
                let mut card = AppCard::new(
                    SharedString::from(format!(
                        "search-local-{}",
                        yezi_core::forge::canonical_lookup_id(&app.core.id)
                    )),
                    app,
                )
                .variant(AppCardVariant::CompactRow)
                .bind_app_store(store.clone(), cx);
                if let Some(target) = alt_hint {
                    card = card.alternative_hint(target);
                }
                card
            })
            .row_key(move |ix| yezi_core::forge::canonical_lookup_id(&keys[ix].core.id))
            .sizing_behavior(gpui::ListSizingBehavior::Infer);

        let online_el = render_online_section(
            OnlineSectionProps {
                app_store: &self.app_store,
                online_filtered_apps: online_filtered,
                view: cx.weak_entity(),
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
            .child(
                h_flex()
                    .mt(px(16.0))
                    .mb(px(8.0))
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Icon::new(YeziIcon::Package)
                            .size(px(16.0))
                            .text_color(palette.text_primary),
                    )
                    .child(
                        div()
                            .text_color(palette.text_primary)
                            .text_size(theme.typography.base)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(t_static(locale, "search.local_results")),
                    )
                    .when(!is_searching_local, |row| {
                        row.child(CountBadge::new(local_total))
                    }),
            )
            .when(local_filtered_out, |this| {
                this.child(
                    FilterEmptyState::new(
                        "search-local-filter-reset",
                        t_static(locale, "featured.empty_title"),
                        t_static(locale, "featured.reset_device_filter"),
                        move |_, _, cx| {
                            store_reset_local.update(cx, |s, cx| s.reset_platform_filter(cx));
                        },
                    )
                    .icon(YeziIcon::Search)
                    .description(t_static(locale, "featured.empty_desc")),
                )
            })
            .when(local_count == 0 && !local_filtered_out, |this| {
                this.child(
                    div()
                        .id("search-local-empty")
                        .w_full()
                        .pt(px(8.0))
                        .pb(px(28.0))
                        .text_center()
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.xs)
                        .child(t_static(locale, "search.local_empty")),
                )
            })
            .when(local_count > 0, |this| this.child(local_cards))
            .when(local_has_more, |this| {
                this.child(
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .pt(px(8.0))
                        .pb(px(24.0))
                        .child(
                            Button::new("search-local-load-more")
                                .secondary()
                                .h(theme.space(30.0))
                                .px(px(12.0))
                                .text_size(theme.typography.base)
                                .label(t_static(locale, "search.local_load_more"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.local_visible_count != local_count
                                        || this.app_store.read(cx).search.search_seq != seq
                                    {
                                        return;
                                    }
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
    use crate::test_support::wait_until;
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
                released_at: None,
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
        let ((store, _view), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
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

                let st_win = store.clone();

                let v = cx.new(|cx| SearchResultsView::new(st_win, window, cx));

                ((store, v.clone()), Root::new(v, window, cx))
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

        for (local, online, error, expected_local, expected_online) in [
            (true, false, false, false, false),
            (false, true, false, true, false),
            (false, false, true, true, false),
            (false, false, false, true, true),
        ] {
            store.update(&mut vcx, |s, cx| {
                s.search.is_searching_local = local;
                s.search.is_searching_online = online;
                s.search.online_search_performed = true;
                s.search.online_error =
                    error.then_some(crate::stores::OnlineSearchErrorKind::Network);
                cx.notify();
            });
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            assert_eq!(vcx.debug_bounds("badge-1").is_some(), expected_local);
            assert_eq!(vcx.debug_bounds("badge-2").is_some(), expected_online);
        }

        // Empty platform selection renders FilterEmptyState cleanly
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    #[gpui::test]
    fn account_switch_offscreen_forgets_private_results_and_rejects_late_pages(
        cx: &mut TestAppContext,
    ) {
        use yezi_core::{oauth::OAuthUser, runtime::RuntimeSnapshot};
        let snapshot = |login: &str| RuntimeSnapshot {
            downloads: vec![],
            generation: if login == "alice" { 1 } else { 2 },
            cached_updates: Some(vec![]),
            plugin_revision: 0,
            quota_revision: 0,
            host_quotas: Some(vec![]),
            oauth_user: Some(Some(OAuthUser {
                login: login.into(),
                avatar_url: String::new(),
                has_list_scope: true,
                has_org_scope: true,
                is_expired: false,
            })),
        };
        let store = cx.update(AppStore::init);
        let (seq, _) = store.update(cx, |s, cx| {
            s.handle_resync_snapshot(&snapshot("alice"), cx);
            s.set_search_query("demo", cx);
            let request = s.search.begin_online_search("demo", 1);
            let private = make_alt_app("alice/demo", "Demo", vec![], vec!["linux"]);
            s.enrich_cache
                .record_private_repos(std::slice::from_ref(&private.core.id));
            s.set_online_apps(vec![private], cx);
            s.navigate(ViewType::Settings, cx);
            request
        });
        store.update(cx, |s, cx| s.handle_resync_snapshot(&snapshot("bob"), cx));
        store.read_with(cx, |s, _| {
            assert!(s.catalog.online_apps.is_empty());
            assert!(!s.search.is_seq_current(seq));
            assert!(!s.search.is_searching_online);
            assert_eq!(s.catalog.search_query, "demo");
        });
    }

    #[gpui::test]
    fn external_search_query_rewrite_triggers_local_search(cx: &mut TestAppContext) {
        let (store, _handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.catalog.set_full_catalog_apps(vec![
                        make_alt_app("acme/krita", "Krita", vec![], vec!["windows"]),
                        make_alt_app("acme/other", "Other", vec![], vec!["windows"]),
                    ]);
                    s.navigate(ViewType::Home, cx);
                });
                let st_win = store.clone();

                let v = cx.new(|cx| SearchResultsView::new(st_win, window, cx));

                (store, Root::new(v, window, cx))
            });

        // 模拟深链：仅改写搜索词，不经过标题栏提交。
        store.update(cx, |s, cx| s.set_search_query("krita", cx));
        cx.run_until_parked();
        cx.read(|cx| {
            let s = store.read(cx);
            assert!(!s.search.is_searching_local);
            let ids: Vec<String> = s
                .search_platform_filtered_apps()
                .into_iter()
                .map(|a| a.core.id)
                .collect();
            assert_eq!(ids, vec!["acme/krita".to_string()]);
        });
        let _ = _handle;
    }

    /// 向内存 L1 搜索列表缓存写入一页在线结果（续拉命中后同步追加，无需核心运行时）。
    fn seed_l1_page(store: &mut AppStore, query: &str, page: u32, ids: &[&str], has_more: bool) {
        let rows: Vec<AppSummary> = ids
            .iter()
            .map(|id| make_alt_app(id, id.rsplit('/').next().unwrap(), vec![], vec!["windows"]))
            .collect();
        store.search.list_cache.write(
            &crate::stores::SearchPageWrite {
                query,
                page,
                per_page: crate::stores::DEFAULT_ONLINE_PER_PAGE,
                rows: &rows,
                has_more,
                has_private: false,
                now_ms: crate::utils::time::now_epoch_ms(),
            },
            &mut store.enrich_cache,
        );
    }

    /// 搭建已完成首页在线检索（`acme/one`，仍有下一页）的搜索态。
    fn init_online_page_one(cx: &mut TestAppContext) -> Entity<AppStore> {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        store.update(cx, |s, cx| {
            s.navigate(ViewType::Home, cx);
            s.set_search_query("editor", cx);
            s.set_search_local_apps(Vec::new(), cx);
            s.set_online_apps(
                vec![make_alt_app("acme/one", "One", vec![], vec!["windows"])],
                cx,
            );
            s.search.online_query = "editor".to_string();
            s.search.online_search_performed = true;
            s.search.online_page = 1;
            s.search.online_has_more = true;
        });
        store
    }

    fn online_ids(store: &Entity<AppStore>, cx: &mut TestAppContext) -> (u32, Vec<String>) {
        cx.read(|cx| {
            let s = store.read(cx);
            let ids = s
                .catalog
                .online_apps
                .iter()
                .map(|a| a.core.id.clone())
                .collect();
            (s.search.online_page, ids)
        })
    }

    #[gpui::test]
    fn confirmed_empty_release_wins_over_warm_platforms(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, cx| {
            let id = "acme/tool";
            for (version, stale, confirmed) in [
                ("latest", true, true),
                ("latest", false, false),
                ("latest", false, true),
                ("v2", false, true),
            ] {
                let mut old = make_alt_app(id, "Tool", vec![], vec!["linux"]);
                old.core.is_cataloged = Some(false);
                old.core.latest_version = "v1".into();
                let now = crate::utils::time::now_epoch_ms();
                s.enrich_cache.put_card(id, old.clone(), now);
                s.starred_session.write_page(
                    "user:alice",
                    1,
                    std::slice::from_ref(&old),
                    false,
                    now,
                );
                let mut row = old;
                row.core.platforms.clear();
                row.core.latest_version = version.into();
                let result = super::search_controller::show_first_online_page(
                    s,
                    yezi_core::services::OnlineSearchResult {
                        auth_generation: 0,
                        rows: vec![row],
                        sid: "list".into(),
                        has_more: false,
                        is_stale: stale,
                        stale_reason: None,
                        private_ids: vec![],
                        confirmed_other_ids: if confirmed { vec![id.into()] } else { vec![] },
                    },
                    cx,
                );
                let (restored, _, _) = s.starred_session.read_page("user:alice", 1, now).unwrap();
                assert_eq!(restored[0].core.platforms, result[0].core.platforms);
                assert_eq!(
                    restored[0].core.latest_version,
                    result[0].core.latest_version
                );
                if confirmed && !stale {
                    assert!(result[0].core.platforms.is_empty());
                    assert_eq!(result[0].core.latest_version, version);
                    assert!(s
                        .enrich_cache
                        .confirmed_other_fresh(id, crate::utils::time::now_epoch_ms()));
                } else {
                    assert_eq!(result[0].core.platforms, ["linux"]);
                }
            }
        });
    }

    #[gpui::test]
    fn disk_withdrawal_updates_both_warm_lists_without_extending_page_age(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, _| {
            let id = "acme/tool";
            let mut old = make_alt_app(id, "Tool", vec![], vec!["linux"]);
            old.core.is_cataloged = Some(false);
            old.core.latest_version = "v1".into();
            s.search.list_cache.write(
                &crate::stores::SearchPageWrite {
                    query: "tools",
                    page: 1,
                    per_page: 20,
                    rows: std::slice::from_ref(&old),
                    has_more: false,
                    has_private: false,
                    now_ms: 1000,
                },
                &mut s.enrich_cache,
            );
            s.starred_session
                .write_page("user:alice", 1, std::slice::from_ref(&old), false, 1000);
            let mut withdrawn = old.clone();
            withdrawn.core.platforms.clear();
            withdrawn.core.latest_version = "latest".into();
            let disk = |summary, updated_at, confirmed_other| yezi_core::models::HydratedRepoCard {
                summary,
                updated_at,
                confirmed_other,
                is_private: false,
            };
            s.restore_repo_card(disk(withdrawn, 2, true), 3000);
            s.restore_repo_card(disk(old, 1, false), 3000);
            let search = s.search.list_cache.read("tools", 1, 20, 3000).unwrap();
            let (stars, _, _) = s.starred_session.read_page("user:alice", 1, 3000).unwrap();
            for row in [&search.rows[0], &stars[0]] {
                assert_eq!(row.core.latest_version, "latest");
                assert!(row.core.platforms.is_empty());
            }
            assert!(s.enrich_cache.confirmed_other_fresh(id, 3000));
            let later = 1000 + crate::stores::SEARCH_LIST_FRESH_MS;
            assert!(
                !s.search
                    .list_cache
                    .read("tools", 1, 20, later)
                    .unwrap()
                    .is_fresh
            );
            assert!(
                !s.starred_session
                    .read_page("user:alice", 1, later)
                    .unwrap()
                    .2
            );
        });
    }

    #[gpui::test]
    fn mixed_search_page_propagates_only_private_ids_to_the_shared_pool(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, cx| {
            let page = yezi_core::services::OnlineSearchResult {
                auth_generation: 0,
                rows: vec![
                    make_alt_app("org/public", "Public", vec![], vec!["windows"]),
                    make_alt_app("org/secret", "Secret", vec![], vec!["linux"]),
                ],
                sid: "mixed".into(),
                has_more: false,
                is_stale: false,
                stale_reason: None,
                private_ids: vec!["Org/Secret".into()],
                confirmed_other_ids: vec![],
            };
            let mut rows = super::search_controller::show_first_online_page(s, page, cx);
            for row in &mut rows {
                row.core.is_cataloged = Some(false);
            }
            s.search.list_cache.write(
                &crate::stores::SearchPageWrite {
                    query: "mixed",
                    page: 1,
                    per_page: 20,
                    rows: &rows,
                    has_more: false,
                    has_private: true,
                    now_ms: 500,
                },
                &mut s.enrich_cache,
            );
            assert!(!s.enrich_cache.is_private_repo("org/public"));
            assert!(s.enrich_cache.is_private_repo("org/secret"));
            s.handle_core_event(&yezi_core::events::CoreEvent::OAuthExpired, cx);
            assert!(s.search.list_cache.read("mixed", 1, 20, 501).is_none());
            assert!(s.enrich_cache.peek_card("org/secret").is_none());
            assert!(s.enrich_cache.peek_card("org/public").is_some());
        });
    }

    #[gpui::test]
    fn logout_allows_backfill_of_private_other_but_keeps_public_confirmation(
        cx: &mut TestAppContext,
    ) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, cx| {
            let secret = "org/secret";
            let public = "org/public";
            let mut rows = [secret, public].map(|id| make_alt_app(id, "App", vec![], vec![]));
            for row in &mut rows {
                row.core.is_cataloged = Some(false);
            }
            s.apply_list_signals(
                &rows,
                &[secret.into()],
                &[secret.into(), public.into()],
                false,
                cx,
            );
            assert!(s.platform_filter.resolved_other_ids.contains(secret));
            s.handle_core_event(&yezi_core::events::CoreEvent::OAuthExpired, cx);
            let targets = crate::stores::platform_filter::select_list_lite_targets(
                &rows,
                &s.platform_filter.resolved_other_ids,
                &s.platform_filter.inflight_backfill,
                20,
            );
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].lite_id, secret);
        });
    }

    #[gpui::test]
    fn ordinary_page_only_backfills_unsettled_rows(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, cx| {
            let empty = |id: &str| {
                let mut row = make_alt_app(id, "Tool", vec![], vec![]);
                row.core.is_cataloged = Some(false);
                row
            };
            let library = empty("org/library");
            s.apply_list_signals(
                std::slice::from_ref(&library),
                &[],
                &["org/library".into()],
                false,
                cx,
            );
            let rows = [
                library,
                empty("org/new"),
                make_alt_app("org/app", "App", vec![], vec!["linux"]),
            ];
            let targets = crate::stores::select_list_lite_targets(
                &rows,
                &s.platform_filter.resolved_other_ids,
                &s.platform_filter.inflight_backfill,
                crate::stores::LITE_TARGET_CAP,
            );
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].key, "org/new");
        });
    }

    #[gpui::test]
    fn filtered_first_page_keeps_the_remote_cursor(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, cx| {
            super::search_controller::show_first_online_page(
                s,
                yezi_core::services::OnlineSearchResult {
                    auth_generation: 0,
                    rows: Vec::new(),
                    sid: "filtered".into(),
                    has_more: true,
                    is_stale: false,
                    stale_reason: None,
                    private_ids: Vec::new(),
                    confirmed_other_ids: Vec::new(),
                },
                cx,
            );
            seed_l1_page(s, "editor", 2, &["acme/second"], false);
        });
        cx.update(|cx| load_more_online(&store, cx));
        assert_eq!(online_ids(&store, cx), (2, vec!["acme/second".to_string()]));
        assert!(!cx.read(|cx| store.read(cx).search.online_has_more));
    }

    #[gpui::test]
    fn online_load_more_appends_next_page_only_when_more_pages_and_idle(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, _| {
            seed_l1_page(s, "editor", 2, &["acme/two"], false);
            s.search.is_loading_online_more = true;
        });

        // 续拉进行中：按钮与手势都不再发起下一页。
        cx.update(|cx| load_more_online(&store, cx));
        assert_eq!(online_ids(&store, cx), (1, vec!["acme/one".to_string()]));

        store.update(cx, |s, _| s.search.is_loading_online_more = false);
        cx.update(|cx| load_more_online(&store, cx));
        assert_eq!(
            online_ids(&store, cx),
            (2, vec!["acme/one".to_string(), "acme/two".to_string()])
        );
        assert!(!cx.read(|cx| store.read(cx).search.online_has_more));

        // 已无下一页：再次触发保持原样（渲染侧回到「到底了」终态）。
        cx.update(|cx| load_more_online(&store, cx));
        assert_eq!(online_ids(&store, cx).0, 2);
    }

    fn draw_search(window: &mut VisualTestContext) {
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
    }

    fn search_window(
        store: &Entity<AppStore>,
        cx: &mut TestAppContext,
    ) -> (VisualTestContext, Entity<SearchResultsView>) {
        let mut view = None;
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let v = cx.new(|cx| SearchResultsView::new(store.clone(), window, cx));
            view = Some(v.clone());
            let shell = cx.new(|cx| {
                crate::views::ViewShell::new(
                    store.clone(),
                    move |_, _, _| v.clone().into_any_element(),
                    cx,
                )
            });
            crate::views::ViewShell::install_global(cx, &shell);

            Root::new(shell, window, cx)
        });
        let mut window = VisualTestContext::from_window(handle.into(), cx);
        window.simulate_resize(size(px(1280.), px(860.)));
        draw_search(&mut window);
        (window, view.unwrap())
    }

    fn wheel(window: &mut VisualTestContext, x: f32, y: f32) {
        let position = window.debug_bounds("online-more").unwrap().center();
        window.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(x), px(y))),
            ..Default::default()
        });
        draw_search(window);
    }

    #[gpui::test]
    fn near_bottom_only_expands_local_results_on_the_active_search(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, cx| {
            seed_l1_page(s, "editor", 2, &["acme/two"], true);
            s.set_search_local_apps(
                (0..=SEARCH_LOCAL_PAGE)
                    .map(|i| {
                        make_alt_app(
                            &format!("local/editor{i}"),
                            "Editor",
                            vec![],
                            vec!["windows"],
                        )
                    })
                    .collect(),
                cx,
            );
        });
        let (_window, view) = search_window(&store, cx);
        let near_bottom = |route, cx: &mut TestAppContext| {
            store.update(cx, |_, cx| {
                cx.emit(AppEvent::ViewNearBottom { view: route })
            });
            cx.run_until_parked();
        };
        near_bottom(ViewType::Latest, cx);
        store.update(cx, |s, cx| s.navigate(ViewType::Settings, cx));
        near_bottom(ViewType::Home, cx);
        assert_eq!(
            view.read_with(cx, |v, _| v.local_visible_count),
            SEARCH_LOCAL_PAGE
        );
        store.update(cx, |s, cx| s.navigate(ViewType::Home, cx));
        near_bottom(ViewType::Home, cx);
        assert_eq!(
            view.read_with(cx, |v, _| v.local_visible_count),
            2 * SEARCH_LOCAL_PAGE
        );
        near_bottom(ViewType::Home, cx);
        assert_eq!(online_ids(&store, cx).0, 1);
    }

    #[gpui::test]
    fn online_pull_requires_another_downward_scroll_at_the_bottom(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        store.update(cx, |s, _| {
            seed_l1_page(s, "editor", 2, &["acme/two"], true);
            seed_l1_page(s, "editor", 3, &["acme/three"], false);
        });
        let (mut window, _) = search_window(&store, cx);
        window.simulate_resize(size(px(1000.), px(250.)));
        draw_search(&mut window);
        let shell = cx.read(|cx| crate::views::ViewShell::try_global(cx).unwrap());
        shell.update(&mut window, |s, cx| {
            let max = f32::from(s.scroll_handle().max_offset().y);
            assert!(max > 24.);
            s.set_scroll_y(max - 24.);
            cx.notify();
        });
        draw_search(&mut window);

        // 首次到达底部、微小位移、横滚、上滚都不能抢跑。
        wheel(&mut window, 0., -48.);
        wheel(&mut window, 0., -1.);
        wheel(&mut window, -48., 0.);
        wheel(&mut window, 0., 18.);
        wheel(&mut window, 0., -36.);
        assert_eq!(online_ids(&store, cx).0, 1);
        wheel(&mut window, 0., -24.);
        assert_eq!(online_ids(&store, cx).0, 2);
        window.simulate_resize(size(px(1000.), px(860.)));
        draw_search(&mut window);
        assert_eq!(online_ids(&store, cx).0, 2);
        wheel(&mut window, 0., -24.);
        assert_eq!(online_ids(&store, cx).0, 2);
    }

    #[gpui::test]
    fn manual_page_shares_pull_cooldown_and_rejects_stale_callbacks(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        let seq = store.update(cx, |s, _| {
            seed_l1_page(s, "editor", 2, &["acme/two"], true);
            seed_l1_page(s, "editor", 3, &["acme/three"], false);
            s.search.search_seq
        });
        let (mut window, view) = search_window(&store, cx);
        let button = window.debug_bounds("online-more").unwrap();
        window.simulate_click(button.center(), gpui::Modifiers::none());
        draw_search(&mut window);
        assert_eq!(online_ids(&store, cx).0, 2);
        view.update(cx, |v, cx| v.request_more(seq, 1, PageIntent::Button, cx));
        wheel(&mut window, 0., -48.);
        assert_eq!(online_ids(&store, cx).0, 2);
        store.update(cx, |s, cx| {
            s.set_search_query("other", cx);
            s.set_search_local_apps(vec![], cx);
            s.set_online_apps(
                vec![make_alt_app("acme/fresh", "Fresh", vec![], vec!["windows"])],
                cx,
            );
            s.search.online_query = "other".to_string();
            s.search.online_search_performed = true;
            s.search.online_has_more = true;
            seed_l1_page(s, "other", 2, &["acme/other"], false);
        });
        draw_search(&mut window);
        view.update(cx, |v, cx| v.request_more(seq, 1, PageIntent::Button, cx));
        assert_eq!(online_ids(&store, cx).0, 1);
        wheel(&mut window, 0., -48.);
        assert_eq!(online_ids(&store, cx).0, 2);
        assert!(window.debug_bounds("online-more").is_none());
    }

    #[gpui::test]
    fn failed_pagination_retries_the_same_page_without_replacing_rows(cx: &mut TestAppContext) {
        let store = init_online_page_one(cx);
        let (mut window, _) = search_window(&store, cx);
        let button = window.debug_bounds("online-more").unwrap();
        // 无核心运行时且缓存未命中：续页失败，不丢失第一页。
        window.simulate_click(button.center(), gpui::Modifiers::none());
        draw_search(&mut window);
        assert_eq!(online_ids(&store, cx), (1, vec!["acme/one".to_string()]));
        assert!(window.debug_bounds("online-retry").is_none());
        assert!(window.debug_bounds("online-more").is_none());
        let retry = window.debug_bounds("online-more-retry").unwrap();
        store.update(cx, |s, _| seed_l1_page(s, "editor", 2, &["acme/two"], true));
        window.simulate_click(retry.center(), gpui::Modifiers::none());
        draw_search(&mut window);
        assert_eq!(
            online_ids(&store, cx),
            (2, vec!["acme/one".to_string(), "acme/two".to_string()])
        );
        assert!(window.debug_bounds("online-more-retry").is_none());
        cx.update(|cx| load_more_online(&store, cx));
        store.update(cx, |s, cx| {
            assert!(s.search.online_more_error.is_some());
            s.set_search_query("other", cx);
            assert!(s.search.online_more_error.is_none());
        });
    }

    fn seed_l2_page(
        core: &yezi_core::runtime::CoreRuntime,
        query: &str,
        page: u32,
        ids: &[&str],
        has_more: bool,
        has_private: bool,
    ) {
        let (key, norm) = crate::stores::build_search_list_db_key(
            query,
            page,
            crate::stores::DEFAULT_ONLINE_PER_PAGE,
        );
        let env = crate::stores::SearchListIndexEnvelope {
            v: 2,
            ids: ids.iter().map(|s| s.to_string()).collect(),
            has_more,
        };
        core.catalog()
            .save_search_list_cache(&key, &norm, &env.to_json().unwrap(), has_private, None)
            .unwrap();
    }

    #[gpui::test]
    fn online_search_and_load_more_apply_l2_pages_in_index_order_without_reentrant_panic(
        cx: &mut TestAppContext,
    ) {
        use crate::app_runtime::YeziGlobal;
        use std::sync::Arc;
        use yezi_core::runtime::BootstrapOptions;

        cx.executor().allow_parking();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);

        let page1 = ["acme/zeta", "acme/alpha", "acme/mid"];
        seed_l2_page(&core, "paint", 1, &page1, true, false);
        // 旧 L2 索引可能只带页级标记，目录命中时无逐仓卡片元数据。
        seed_l2_page(&core, "paint", 2, &["acme/next"], false, true);

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            AppStore::init(cx)
        });
        // 先让启动快照落地，避免其覆盖下面注入的目录。
        wait_until(cx, |cx| store.read(cx).is_startup_loaded());
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                s.catalog.set_full_catalog_apps(vec![
                    make_alt_app("acme/alpha", "Alpha", vec![], vec!["windows"]),
                    make_alt_app("acme/mid", "Mid", vec![], vec!["windows"]),
                    make_alt_app("acme/zeta", "Zeta", vec![], vec!["windows"]),
                    make_alt_app("acme/next", "Next", vec![], vec!["windows"]),
                ]);
                s.set_search_query("paint", cx);
            });
        });
        cx.run_until_parked();

        cx.update(|cx| trigger_online_search(&store, false, cx));
        wait_until(cx, |cx| !store.read(cx).search.is_searching_online);
        cx.read(|cx| {
            let s = store.read(cx);
            let ids: Vec<&str> = s
                .catalog
                .online_apps
                .iter()
                .map(|a| a.core.id.as_str())
                .collect();
            assert_eq!(ids, page1.to_vec());
            assert!(!s.search.is_searching_online);
            assert!(s.search.online_has_more);
            assert_eq!(s.search.online_page, 1);
        });

        cx.update(|cx| load_more_online(&store, cx));
        wait_until(cx, |cx| !store.read(cx).search.is_loading_online_more);
        cx.read(|cx| {
            let s = store.read(cx);
            let ids: Vec<&str> = s
                .catalog
                .online_apps
                .iter()
                .map(|a| a.core.id.as_str())
                .collect();
            assert_eq!(
                ids,
                vec!["acme/zeta", "acme/alpha", "acme/mid", "acme/next"]
            );
            assert!(!s.search.is_loading_online_more);
            assert!(!s.search.online_has_more);
            assert_eq!(s.search.online_page, 2);
            assert!(s.enrich_cache.is_private_repo("acme/next"));
            assert!(!s.enrich_cache.is_private_repo("acme/zeta"));
        });

        // 续页离线回退可展示，但不应重置 L1 时间或写入 L2。
        cx.update(|cx| {
            store.update(cx, |s, _| {
                use super::search_controller::{cache_online_page, PageSource};
                use crate::stores::{
                    build_search_list_db_key, SearchPageWrite, SEARCH_LIST_FRESH_MS,
                };
                let rows = [make_alt_app("acme/old", "Old", vec![], vec!["windows"])];
                let page = || SearchPageWrite {
                    query: "fallback",
                    page: 2,
                    per_page: 20,
                    rows: &rows,
                    has_more: true,
                    has_private: false,
                    now_ms: SEARCH_LIST_FRESH_MS + 100,
                };
                for source in [
                    PageSource::Fallback,
                    PageSource::Network {
                        core: &core,
                        stale: true,
                        auth_generation: 0,
                    },
                ] {
                    cache_online_page(s, source, page());
                    assert!(s
                        .search
                        .list_cache
                        .read("fallback", 2, 20, page().now_ms)
                        .is_none());
                }
                cache_online_page(s, PageSource::Disk(1), page());
                assert!(s.enrich_cache.peek_card("acme/old").is_none());
                assert!(
                    !s.search
                        .list_cache
                        .read("fallback", 2, 20, page().now_ms)
                        .unwrap()
                        .is_fresh
                );
                let key = build_search_list_db_key("fallback", 2, 20).0;
                assert!(core
                    .catalog()
                    .get_search_list_cache(&key)
                    .unwrap()
                    .is_none());
            })
        });
    }
}
