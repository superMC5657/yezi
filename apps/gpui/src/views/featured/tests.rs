use super::*;
use crate::stores::OpenModal;
use crate::theme;
use gpui::{
    point, size, AppContext as _, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext,
};
use gpui_component::Root;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use yezi_core::events::CoreEvent;
use yezi_core::models::AppCore;
use yezi_core::recommend::{Reason, SeedRelation};
use yezi_core::runtime::BootstrapOptions;

fn sample_summary(id: &str, name: &str, category: &str, platforms: Vec<&str>) -> AppSummary {
    AppSummary {
        core: AppCore {
            id: id.to_string(),
            name: name.to_string(),
            description_en: Some(format!("English {name}")),
            owner: id.split('/').next().unwrap_or("acme").to_string(),
            repo: id.split('/').nth(1).unwrap_or("app").to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: format!("{name} 中文简介"),
            stars: 500,
            forks: 20,
            license: "MIT".to_string(),
            latest_version: "1.0.0".to_string(),
            category: category.to_string(),
            category_name: category.to_string(),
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
fn six_featured_reasons_format_in_both_locales() {
    let mut by_id = HashMap::new();
    by_id.insert(
        "acme/zed".to_string(),
        sample_summary("acme/zed", "Zed", "dev", vec!["macos"]),
    );

    let reasons = vec![
        Reason::Seed {
            seed_id: "acme/zed".to_string(),
            relation: SeedRelation::Favorite,
        },
        Reason::Category {
            category: "dev".to_string(),
        },
        Reason::Owner {
            owner: "astral-sh".to_string(),
        },
        Reason::Keywords {
            tokens: vec!["rust".to_string(), "editor".to_string()],
        },
        Reason::Explore {
            category: "graphics".to_string(),
        },
        Reason::Fresh {
            added_at: "2026-12-01".to_string(),
        },
    ];

    let zh = format_reasons(Locale::ZhCn, &reasons, &|key| by_id.get(key)).unwrap();
    assert!(zh.contains("因为你收藏了 Zed"));
    assert!(zh.contains("开发工具"));
    assert!(zh.contains("astral-sh"));
    assert!(zh.contains("rust / editor"));
    assert!(zh.contains("图形设计"));
    assert!(!zh.contains("2026-12-01"));

    let en = format_reasons(Locale::EnUs, &reasons, &|key| by_id.get(key)).unwrap();
    assert!(en.contains("Because you saved Zed"));
    assert!(en.contains("Development"));
    assert!(en.contains("astral-sh"));
    assert!(en.contains("rust / editor"));
    assert!(en.contains("Design"));
    assert!(!en.contains("2026-12-01"));

    assert_eq!(
        format_reasons(
            Locale::ZhCn,
            &[Reason::Fresh {
                added_at: "2026-12-01".to_string()
            }],
            &|key| by_id.get(key)
        ),
        None
    );
}

#[test]
fn visit_seed_rotates_to_distinct_u32() {
    let s1 = next_visit_seed();
    let s2 = rotate_visit_seed(s1);
    assert_ne!(s1, s2);
}

#[test]
fn shelf_size_matches_core_constant() {
    assert_eq!(SHELF_CARD_MAX, yezi_core::recommend::SHELF_SIZE);
}

#[gpui::test]
fn featured_reloads_offscreen_visits_once_on_return(cx: &mut TestAppContext) {
    use crate::frame_trace;
    use crate::test_support::wait_until;

    cx.executor().allow_parking();
    let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
    let ((store, _view), _) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);

            let view = cx.new(|cx| FeaturedView::new(store.clone(), window, cx));
            YeziGlobal::init(cx, core, tokio);
            ((store, view), gpui::Empty)
        });
    frame_trace::enable_for_test();
    store.update(cx, |s, cx| s.navigate(ViewType::Latest, cx));
    for id in ["microsoft/powertoys", "vscodium/vscodium"] {
        store.update(cx, |s, cx| {
            s.replace_or_open_app_detail(id.to_string(), false, cx);
            s.record_app_view(id, cx);
        });
        store.update(cx, |s, cx| s.close_top_modal(cx));
    }
    wait_until(cx, |_| frame_trace::value("wake.core_result") >= 2);
    assert_eq!(frame_trace::value("request.recent_views"), 0);
    store.update(cx, |s, cx| s.navigate(ViewType::Home, cx));
    store.update(cx, |_, cx| cx.notify());
    wait_until(cx, |cx| !store.read(cx).catalog.recently_viewed.is_empty());
    assert_eq!(frame_trace::value("request.recent_views"), 1);
}

#[gpui::test]
fn featured_view_cold_picker_filter_empty_dismiss_and_affinity_refresh(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
    crate::test_support::use_offline_catalog_fixture(&core);

    let ((store, view), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.catalog.set_full_catalog_apps(vec![
                    sample_summary("acme/a", "App A", "dev", vec!["windows"]),
                    sample_summary("acme/b", "App B", "dev", vec!["windows"]),
                    sample_summary("acme/c", "App C", "media", vec!["windows"]),
                ]);
                cx.notify();
            });

            let st_win = store.clone();

            let v = cx.new(|cx| FeaturedView::new(st_win, window, cx));

            ((store, v.clone()), Root::new(v, window, cx))
        });

    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(1100.0), px(800.0)));
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });

    // 1. Cold state renders InterestPicker without crashing
    let cold_page = FeaturedPage {
        profile_state: ProfileState::Cold,
        hero: vec![],
        shelves: vec![FeaturedShelf {
            kind: ShelfKind::CategoryPick,
            seed_id: None,
            seed_relation: None,
            category: Some("dev".to_string()),
            items: vec![
                FeaturedPick {
                    app: sample_summary("acme/a", "App A", "dev", vec!["windows"]),
                    reasons: vec![Reason::Category {
                        category: "dev".to_string(),
                    }],
                },
                FeaturedPick {
                    app: sample_summary("acme/b", "App B", "dev", vec!["windows"]),
                    reasons: vec![],
                },
            ],
        }],
    };
    view.update(&mut vcx, |v, cx| {
        v.set_page_for_test(cold_page, cx);
    });
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.page().unwrap().profile_state, ProfileState::Cold);
        assert!(!v.picker_skipped);
    });

    // 2. Dismiss app & category immediately removes picks locally
    let app_a = sample_summary("acme/a", "App A", "dev", vec!["windows"]);
    let app_b = sample_summary("acme/b", "App B", "dev", vec!["windows"]);
    view.update(&mut vcx, |v, cx| {
        v.dismiss_pick(&app_a, FeedbackScope::App, cx);
        assert!(!v.is_pick_visible(&FeaturedPick {
            app: app_a.clone(),
            reasons: vec![],
        }));
        v.dismiss_pick(&app_b, FeedbackScope::Category, cx);
        assert!(!v.is_pick_visible(&FeaturedPick {
            app: app_b.clone(),
            reasons: vec![],
        }));
    });

    // 3. CoreEvent::AffinityUpdated triggers featured page refresh
    let fetches_before = cx.read(|cx| view.read(cx).fetch_count());
    store.update(&mut vcx, |s, cx| {
        s.handle_core_event(&CoreEvent::AffinityUpdated, cx);
    });
    cx.run_until_parked();
    let fetches_after = cx.read(|cx| view.read(cx).fetch_count());
    assert!(
        fetches_after > fetches_before,
        "AffinityUpdated must trigger featured refresh ({fetches_before} -> {fetches_after})"
    );

    // 4. Empty selected_platforms switches to FilterEmptyState cleanly
    store.update(&mut vcx, |s, cx| {
        s.set_selected_platforms(BTreeSet::new(), cx);
    });
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

struct PickerHarness;

impl Render for PickerHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(640.0)).child(InterestPicker::new(
            BTreeSet::new(),
            false,
            false,
            |_, _, _| {},
            |_, _| {},
            |_, _| {},
        ))
    }
}

#[gpui::test]
fn interest_picker_wraps_its_text_and_keeps_the_close_button_inside(cx: &mut TestAppContext) {
    let handle = crate::window::test_window(cx, size(px(1120.0), px(720.0)), |window, cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        theme::set_ui_scale(theme::UiScale::Scale150, Some(window), cx);
        let view = cx.new(|_| PickerHarness);
        ((), Root::new(view, window, cx))
    })
    .1;
    let mut window = VisualTestContext::from_window(handle.into(), cx);
    window.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let card = window.debug_bounds("interest-picker").unwrap();
    let skip = window.debug_bounds("interest-picker-skip").unwrap();
    assert_eq!(card.size.width, px(640.0));
    assert!(skip.size.width > px(0.0));
    assert!(skip.right() <= card.right(), "{skip:?} outside {card:?}");
}

#[gpui::test]
fn hero_banner_renders_without_peers_and_hides_visual_below_min_width(cx: &mut TestAppContext) {
    let snapshot: Rc<RefCell<Option<hero_banner::HeroBannerTestSnapshot>>> =
        Rc::new(RefCell::new(None));
    let banner_bounds: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));

    let (store, handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            let store = AppStore::init(cx);
            let st_win = store.clone();
            let snap_win = Rc::clone(&snapshot);
            let bounds_win = Rc::clone(&banner_bounds);

            let view = cx.new(|_| HeroBannerHarness {
                store: st_win,
                snapshot: snap_win,
                banner_bounds: bounds_win,
            });

            (store, Root::new(view, window, cx))
        });

    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let draw_and_sync = |vcx: &mut VisualTestContext, cx: &mut TestAppContext| {
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    };

    // 1. Wide (>= 600px): title, reason, install action, and right visual all render
    vcx.simulate_resize(size(px(1000.0), px(600.0)));
    draw_and_sync(&mut vcx, cx);
    let wide = snapshot.borrow().clone().expect("wide snapshot");
    assert_eq!(wide.title, "Hero App");
    assert_eq!(wide.reason_text.as_deref(), Some("开发者工具"));
    assert_eq!(wide.install_action_id, "hero-action-acme/hero");
    assert!(wide.show_visual);
    assert!(wide.visual_rendered);

    // 2. Detail action: clicking the banner body opens OpenModal::AppDetail
    let bounds = banner_bounds.borrow().expect("banner bounds captured");
    vcx.simulate_click(
        point(bounds.origin.x + px(40.0), bounds.origin.y + px(30.0)),
        Modifiers::none(),
    );
    cx.read(|cx| {
        assert_eq!(
            store.read(cx).navigation.top_modal(),
            Some(&OpenModal::AppDetail {
                app_id: "acme/hero".to_string(),
                force_refresh: false,
            })
        );
    });
    store.update(&mut vcx, |s, cx| {
        s.close_top_modal(cx);
    });

    // 3. Narrow (< 600px): canvas width probe defers state update and second draw hides visual
    vcx.simulate_resize(size(px(500.0), px(600.0)));
    draw_and_sync(&mut vcx, cx);
    let narrow = snapshot.borrow().clone().expect("narrow snapshot");
    assert!(!narrow.show_visual);
    assert!(!narrow.visual_rendered);

    // 4. Wide again (>= 600px): visual becomes visible again
    vcx.simulate_resize(size(px(1000.0), px(600.0)));
    draw_and_sync(&mut vcx, cx);
    let restored = snapshot.borrow().clone().expect("restored snapshot");
    assert!(restored.show_visual);
    assert!(restored.visual_rendered);
}

struct HeroBannerHarness {
    store: Entity<AppStore>,
    snapshot: Rc<RefCell<Option<hero_banner::HeroBannerTestSnapshot>>>,
    banner_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
}

impl gpui::Render for HeroBannerHarness {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        _cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let app = sample_summary("acme/hero", "Hero App", "dev", vec!["windows"]);
        let bounds_slot = Rc::clone(&self.banner_bounds);
        div()
            .w_full()
            .on_children_prepainted(move |children, _, _| {
                if let Some(first) = children.first() {
                    *bounds_slot.borrow_mut() = Some(*first);
                }
            })
            .child(
                HeroBanner::new("test-hero", app, "今日为你", self.store.clone())
                    .reason_text(Some("开发者工具".to_string()))
                    .on_dismiss(|_, _, _, _| {})
                    .with_test_snapshot(Rc::clone(&self.snapshot)),
            )
    }
}

#[gpui::test]
fn retained_routes_ignore_background_updates_and_consume_latest_inputs_once(
    cx: &mut TestAppContext,
) {
    use crate::frame_trace::{enable_for_test, reset, value};
    use crate::views::ViewRouter;
    enable_for_test();
    let router = ViewRouter::with_discovery_routes();
    let (store, handle) = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |_, cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let store = AppStore::init(cx);
        store.update(cx, |s, _| {
            s.catalog.set_full_catalog_apps(vec![sample_summary(
                "acme/a",
                "A",
                "dev",
                vec!["windows"],
            )])
        });

        (store, gpui::Empty)
    });
    let mut window = VisualTestContext::from_window(handle.into(), cx);
    for _ in 0..2 {
        for route in [ViewType::Home, ViewType::Latest, ViewType::Categories] {
            store.update(&mut window, |s, cx| s.navigate(route, cx));
            window.update(|w, cx| {
                let _ = router.render_active(&store, w, cx);
            });
        }
    }
    store.update(&mut window, |s, cx| s.navigate(ViewType::Settings, cx));
    reset();
    store.update(&mut window, |_, cx| cx.notify());
    for route in ["featured", "latest", "categories"] {
        assert_eq!(value(&format!("observe.{route}")), 1);
    }
    store.update(&mut window, |s, cx| {
        s.set_selected_platforms(BTreeSet::new(), cx);
        s.trigger_app_event(AppEvent::CatalogSynced, cx);
        s.trigger_app_event(AppEvent::AffinityUpdated, cx);
        s.trigger_app_event(AppEvent::DataImported, cx);
        s.trigger_app_event(AppEvent::OAuthChanged, cx);
        s.catalog
            .set_full_catalog_apps(vec![sample_summary("acme/b", "B", "dev", vec!["linux"])]);
        s.reset_platform_filter(cx);
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    for route in ["featured", "latest", "categories"] {
        for op in ["filter", "request", "preheat"] {
            assert_eq!(value(&format!("{op}.{route}")), 0, "{op}.{route}");
        }
    }
    store.update(&mut window, |s, cx| s.navigate(ViewType::Latest, cx));
    store.update(&mut window, |s, cx| s.open_category("dev", cx));
    store.update(&mut window, |s, cx| s.navigate(ViewType::Home, cx));
    store.update(&mut window, |_, cx| cx.notify());
    cx.run_until_parked();
    for route in ["featured", "latest", "categories"] {
        assert_eq!(value(&format!("request.{route}")), 1, "{route}");
    }
    assert_eq!(
        value("filter.latest") + value("filter.featured") + value("filter.categories"),
        1
    );
}

#[gpui::test]
fn home_search_cancels_debounce_and_rotates_once_on_return(cx: &mut TestAppContext) {
    let ((store, view), _) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);

            let slot = cx.new(|cx| FeaturedView::new(store.clone(), window, cx));
            ((store, slot), gpui::Empty)
        });
    let seed = view.update(cx, |v, cx| {
        v.set_page_for_test(
            FeaturedPage {
                profile_state: ProfileState::Cold,
                hero: vec![],
                shelves: vec![],
            },
            cx,
        );
        v.visit_seed()
    });
    store.update(cx, |s, cx| {
        s.catalog.set_full_catalog_apps(vec![sample_summary(
            "acme/a",
            "A",
            "dev",
            vec!["windows"],
        )]);
        cx.notify();
    });
    cx.run_until_parked();
    store.update(cx, |s, cx| s.set_search_query("editor", cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.fetch_count()), 0);
    store.update(cx, |s, cx| {
        s.set_search_query("   ", cx);
        s.trigger_app_event(AppEvent::AffinityUpdated, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_ne!(seed, v.visit_seed());
        assert_eq!(v.fetch_count(), 1);
    });
}

#[gpui::test]
fn late_discovery_results_cannot_preheat_or_restore_counts_after_leaving(cx: &mut TestAppContext) {
    use crate::frame_trace::{enable_for_test, value};
    use crate::views::{categories::CategoriesView, latest::LatestView};
    cx.executor().allow_parking();
    let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
    let ((store, featured, latest, categories), _) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |w, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            YeziGlobal::init(cx, core, tokio);
            let store = cx.new(|cx| AppStore::new(cx));
            store.update(cx, |s, _| {
                s.catalog.set_full_catalog_apps(vec![sample_summary(
                    "acme/a",
                    "A",
                    "dev",
                    vec!["windows"],
                )]);
            });

            enable_for_test();
            let slots = (
                cx.new(|cx| FeaturedView::new(store.clone(), w, cx)),
                cx.new(|cx| LatestView::new(store.clone(), w, cx)),
                cx.new(|cx| CategoriesView::new(store.clone(), w, cx)),
            );
            let (featured, latest, categories) = slots;
            ((store, featured, latest, categories), gpui::Empty)
        });
    store.update(cx, |s, cx| s.navigate(ViewType::Latest, cx));
    store.update(cx, |s, cx| s.open_category("dev", cx));
    assert_eq!(
        categories
            .read_with(cx, |v, _| v.selected_category().map(str::to_string))
            .as_deref(),
        Some("dev")
    );
    store.update(cx, |s, cx| s.navigate(ViewType::Settings, cx));
    // All three route-owned reads must be aborted, not merely discarded
    // after the corresponding Core futures finish.
    crate::test_support::wait_until(cx, |_| value("24.read.abort") == 3);
    cx.run_until_parked();
    assert_eq!(value("wake.core_result"), 0);
    for route in ["featured", "latest", "categories"] {
        assert_eq!(value(&format!("request.{route}")), 1);
        assert_eq!(value(&format!("preheat.{route}")), 0);
    }
    cx.read(|cx| {
        assert!(featured.read(cx).page().is_none());
        assert!(latest.read(cx).total_count().is_none());
        assert!(categories.read(cx).selected_category().is_none());
        assert!(store
            .read(cx)
            .platform_filter
            .view_platform_counts
            .is_none());
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn recent_strip_shows_at_most_the_configured_number_of_apps(cx: &mut TestAppContext) {
    use yezi_core::services::RecentlyViewedApp;

    let limit = recent_view_display_limit();
    let total = limit + 2;
    let handle = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let store = AppStore::init(cx);
        store.update(cx, |s, _| {
            s.catalog.set_recently_viewed(
                (0..total)
                    .map(|i| RecentlyViewedApp {
                        summary: sample_summary(&format!("acme/r{i}"), "R", "dev", vec!["windows"]),
                        viewed_at: (total - i) as i64,
                    })
                    .collect(),
            );
        });
        let view = cx.new(|cx| FeaturedView::new(store, window, cx));
        ((), Root::new(view, window, cx))
    })
    .1;
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let shown: Vec<usize> = (0..total)
        .filter(|i| {
            let selector: &'static str = format!("featured-recent-item-acme/r{i}").leak();
            vcx.debug_bounds(selector).is_some()
        })
        .collect();
    assert_eq!(shown, (0..limit).collect::<Vec<_>>());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn detail_routes_home_cards_open_and_restore_the_same_trigger(cx: &mut TestAppContext) {
    use crate::components::app_card::press_card_key;
    use crate::shell::MainShellView;
    use crate::views::ViewRouter;
    use yezi_core::services::RecentlyViewedApp;

    let app = |id: &str| {
        sample_summary(
            id,
            "Tool",
            "dev",
            if id == "a/hero" {
                vec![]
            } else {
                vec!["windows"]
            },
        )
    };
    let (store, window) = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |w, cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let store = AppStore::init(cx);
        store.update(cx, |s, _| {
            s.catalog
                .set_full_catalog_apps(vec![app("a/hero"), app("a/shelf"), app("a/recent")]);
            s.catalog.set_recently_viewed(vec![RecentlyViewedApp {
                summary: app("a/recent"),
                viewed_at: 100,
            }]);
        });

        let feature = cx.new(|cx| FeaturedView::new(store.clone(), w, cx));
        feature.update(cx, |v, cx| {
            v.set_page_for_test(
                FeaturedPage {
                    profile_state: ProfileState::Warm,
                    hero: ["a/hero", "a/shelf"]
                        .into_iter()
                        .map(|id| FeaturedPick {
                            app: app(id),
                            reasons: vec![],
                        })
                        .collect(),
                    shelves: vec![],
                },
                cx,
            )
        });
        let router = ViewRouter::with_discovery_routes()
            .with_route(ViewRoute::Featured, move |_, _, _| {
                feature.clone().into_any_element()
            });
        let shell = cx.new(|cx| MainShellView::with_router(store.clone(), router, w, cx));

        (store, Root::new(shell, w, cx))
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.simulate_resize(size(px(1440.), px(980.)));
    let draw = |v: &mut VisualTestContext| {
        v.run_until_parked();
        v.update(|w, cx| w.draw(cx).clear(cx));
    };
    draw(&mut vcx);
    draw(&mut vcx);
    let check = |v: &mut VisualTestContext, selector: &'static str, id: &str, keyboard: bool| {
        let bounds = v
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        let target = point(bounds.left() + px(18.), bounds.top() + px(20.));
        v.simulate_click(target, Modifiers::none());
        draw(v);
        let assert_open = |v: &mut VisualTestContext, input: &str| {
            store.read_with(v, |s, _| {
                assert_eq!(
                    s.navigation.modal_stack,
                    vec![OpenModal::AppDetail {
                        app_id: id.into(),
                        force_refresh: false
                    }],
                    "{selector} {input}: {bounds:?}"
                )
            });
            let close = v
                .debug_bounds("detail-action-close")
                .expect("detail must actually be painted");
            v.simulate_click(close.center(), Modifiers::none());
            draw(v);
            store.read_with(v, |s, _| assert!(!s.navigation.has_open_modal()));
        };
        assert_open(v, "click");
        if keyboard {
            press_card_key(v, "enter");
            draw(v);
            assert_open(v, "enter");
        }
    };
    check(&mut vcx, "featured-hero-a/hero", "a/hero", true);
    check(&mut vcx, "featured-hero-open-detail", "a/hero", true);
    check(&mut vcx, "featured-shelf-a/shelf", "a/shelf", true);
    check(&mut vcx, "featured-recent-item-a/recent", "a/recent", true);
    store.update(&mut vcx, |s, cx| {
        s.set_search_query("Tool", cx);
        s.set_search_local_apps(vec![app("a/local")], cx);
        s.set_online_apps(vec![app("a/online")], cx);
        s.search.online_query = "Tool".into();
        s.search.online_search_performed = true;
        s.search.online_page = 1;
    });
    draw(&mut vcx);
    draw(&mut vcx);
    check(&mut vcx, "compact-row-a/local", "a/local", false);
    check(&mut vcx, "compact-row-a/online", "a/online", false);
}
