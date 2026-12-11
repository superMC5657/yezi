use super::*;
use crate::stores::OpenModal;
use crate::theme;
use gpui::{
    point, size, AppContext as _, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext,
};
use gpui_component::Root;
use std::cell::RefCell;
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

    let zh = format_reasons(Locale::ZhCn, &reasons, &by_id).unwrap();
    assert!(zh.contains("因为你收藏了 Zed"));
    assert!(zh.contains("开发工具"));
    assert!(zh.contains("astral-sh"));
    assert!(zh.contains("rust / editor"));
    assert!(zh.contains("图形设计"));
    assert!(!zh.contains("2026-12-01"));

    let en = format_reasons(Locale::EnUs, &reasons, &by_id).unwrap();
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
            &by_id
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
fn featured_view_tracks_recent_views_and_detail_stack_for_recent_strip(cx: &mut TestAppContext) {
    let (store, view) = cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let store = AppStore::init(cx);
        let mut view_slot = None;
        let st_win = store.clone();
        cx.open_window(Default::default(), |window, cx| {
            let v = cx.new(|cx| FeaturedView::new(st_win, window, cx));
            view_slot = Some(v.clone());
            cx.new(|cx| Root::new(v, window, cx))
        })
        .unwrap();
        (store, view_slot.unwrap())
    });

    store.update(cx, |s, cx| {
        s.catalog
            .set_recently_viewed(vec![yezi_core::services::history::RecentlyViewedApp {
                summary: sample_summary("acme/a", "App A", "dev", vec!["windows"]),
                viewed_at: 5,
            }]);
        cx.notify();
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).recent_sig, "acme/a@5"));

    store.update(cx, |s, cx| {
        s.replace_or_open_app_detail("acme/b".to_string(), false, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).detail_sig, "acme/b"));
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

    let (store, view, handle) = cx.update(|cx| {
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

        let mut view_slot = None;
        let st_win = store.clone();
        let handle = cx
            .open_window(Default::default(), |window, cx| {
                let v = cx.new(|cx| FeaturedView::new(st_win, window, cx));
                view_slot = Some(v.clone());
                cx.new(|cx| Root::new(v, window, cx))
            })
            .unwrap();
        (store, view_slot.unwrap(), handle)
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

#[gpui::test]
fn hero_banner_renders_without_peers_and_hides_visual_below_min_width(cx: &mut TestAppContext) {
    let snapshot: Rc<RefCell<Option<hero_banner::HeroBannerTestSnapshot>>> =
        Rc::new(RefCell::new(None));
    let banner_bounds: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));

    let (store, handle) = cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::ZhCn);
        theme::init(cx);
        let store = AppStore::init(cx);
        let st_win = store.clone();
        let snap_win = Rc::clone(&snapshot);
        let bounds_win = Rc::clone(&banner_bounds);
        let handle = cx
            .open_window(Default::default(), |window, cx| {
                let view = cx.new(|_| HeroBannerHarness {
                    store: st_win,
                    snapshot: snap_win,
                    banner_bounds: bounds_win,
                });
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap();
        (store, handle)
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
