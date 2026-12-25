//! Cross-route GPUI render regressions (actual Windows/Linux platform-independent TestPlatform).
use crate::i18n::Locale;
use crate::shell::main_shell::MainShellView;
use crate::stores::{AppStore, OpenModal, ViewType};
use crate::theme::{self, YeziTheme};
use crate::views::{ViewRoute, ViewRouter};
use gpui::{
    px, size, App, AppContext as _, Entity, InteractiveElement as _, IntoElement, TestAppContext,
    VisualTestContext,
};
use gpui_component::Root;
use std::cell::Cell;
use std::rc::Rc;

fn count_notifications<T: 'static>(
    entity: &Entity<T>,
    cx: &mut App,
) -> (Rc<Cell<u32>>, gpui::Subscription) {
    let count = Rc::new(Cell::new(0));
    let observed = count.clone();
    let sub = cx.observe(entity, move |_, _| observed.set(observed.get() + 1));
    (count, sub)
}

fn registered<T: gpui::Render + 'static>(
    router: ViewRouter,
    route: ViewRoute,
    entity: Entity<T>,
) -> ViewRouter {
    router.with_route(route, move |_, _, _| entity.clone().into_any_element())
}

// The paired benchmark uses this exact test module on both revisions. The
// baseline overlay replaces this predicate so the known faults can be measured
// in one run; the regular tests always assert the candidate behavior.
fn assert_ticket_guards() -> bool {
    true
}

const ROUTES: [ViewType; 4] = [
    ViewType::Installed,
    ViewType::Favorites,
    ViewType::Pending,
    ViewType::Settings,
];

fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn seed_rows(store: &mut AppStore, id: &str, startup: bool) {
    use yezi_core::models::{InstalledApp, VersionSource};
    store.library.set_installed_apps(vec![InstalledApp {
        app_id: id.into(),
        app_name: format!("Fixture {id}"),
        version: "2.0".into(),
        version_source: VersionSource::Manual,
        installed_at: 1,
        install_method: "portable_zip".into(),
        install_scope: None,
        install_path: "/tmp/yezi-fixture/no-file".into(),
        asset_name: "fixture.zip".into(),
        asset_sha256: String::new(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    }]);
    store.library.favorite_ids.clear();
    store.library.favorite_ids.insert(id.into());
    let mut item = crate::views::pending::draft_model::make_blank_draft_item();
    item.id = id.into();
    item.name = format!("Fixture {id}");
    item.platforms = vec!["linux".into()];
    store.library.custom_app_entries = Some(vec![yezi_core::db::custom_apps::CustomAppEntry {
        can_delete_archive: false,
        version_token: "version".into(),
        id: id.into(),
        item,
        status: "draft".into(),
        archived: false,
        pr_url: None,
        created_at: 1,
        updated_at: 1,
    }]);
    store.library.settings.update_frequency = if startup {
        crate::stores::library_store::UpdateFrequency::Startup
    } else {
        crate::stores::library_store::UpdateFrequency::Manual
    };
}

#[gpui::test]
fn probe21_offscreen_notifications(cx: &mut TestAppContext) {
    let ((store, install, counters), handle) =
        crate::window::test_window(cx, size(px(1280.0), px(1550.0)), |window, cx| {
            gpui_component::init(cx);
            crate::shell::titlebar::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, _| seed_rows(s, "fixture/old", true));
            let install =
                cx.new(|cx| crate::views::installed::InstalledView::new(store.clone(), window, cx));
            let favorites =
                cx.new(|cx| crate::views::favorites::FavoritesView::new(store.clone(), window, cx));
            let pending =
                cx.new(|cx| crate::views::pending::PendingView::new(store.clone(), window, cx));
            let settings =
                cx.new(|cx| crate::views::settings::SettingsView::new(store.clone(), window, cx));
            let counters = [
                count_notifications(&install, cx),
                count_notifications(&favorites, cx),
                count_notifications(&pending, cx),
                count_notifications(&settings, cx),
            ];
            let router = ViewRouter::with_discovery_routes();
            let router = registered(router, ViewRoute::Installed, install.clone());
            let router = registered(router, ViewRoute::Favorites, favorites);
            let router = registered(router, ViewRoute::Pending, pending);
            let router = registered(router, ViewRoute::Settings, settings);
            let shell = cx.new(|cx| MainShellView::with_router(store.clone(), router, window, cx));
            ((store, install, counters), Root::new(shell, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let navigate = |route, vcx: &mut VisualTestContext| {
        store.update(vcx, |store, cx| {
            store.navigate(route, cx);
        });
        draw(vcx);
    };
    let read_counts = || counters.each_ref().map(|(counter, _)| counter.get());
    let clear_counts = || counters.iter().for_each(|(counter, _)| counter.set(0));
    let old = [
        "",
        "compact-row-fixture/old",
        "app-icon-fallback-fixture/old",
        "settings-update-frequency-startup",
    ];
    let new = [
        "",
        "compact-row-fixture/new",
        "app-icon-fallback-fixture/new",
        "settings-update-frequency-manual",
    ];
    for (i, route) in ROUTES.into_iter().enumerate() {
        navigate(route, &mut vcx);
        if i == 0 {
            assert_eq!(
                cx.read(|cx| install.read(cx).visible_id(0).to_owned()),
                "fixture/old"
            );
        } else {
            assert!(
                vcx.debug_bounds(old[i]).is_some(),
                "warm {route:?}: expected {}",
                old[i]
            );
        }
        clear_counts();
        store.update(&mut vcx, |_, cx| cx.notify());
        draw(&mut vcx);
        assert!(read_counts()[i] > 0, "active observer {route:?}");
    }

    // Trigger a real Settings child-only action, independent from AppStore or globals.
    clear_counts();
    crate::frame_trace::init();
    crate::frame_trace::reset();
    let toggle = vcx
        .debug_bounds("settings-catalog-advanced-toggle")
        .unwrap()
        .center();
    vcx.simulate_click(toggle, gpui::Modifiers::none());
    draw(&mut vcx);
    let child_parent = read_counts()[3];
    let child_settings_renders = crate::frame_trace::value("render.settings");
    assert!(vcx.debug_bounds("settings-catalog-expanded").is_some());
    vcx.simulate_click(toggle, gpui::Modifiers::none());
    draw(&mut vcx);
    assert!(vcx.debug_bounds("settings-catalog-expanded").is_none());

    navigate(ViewType::Home, &mut vcx);
    assert_eq!(
        cx.read(|cx| ViewRoute::from_store(store.read(cx))),
        ViewRoute::Featured
    );
    clear_counts();
    draw(&mut vcx);
    assert_eq!(read_counts(), [0; 4], "idle control");
    crate::frame_trace::init();
    crate::frame_trace::reset();
    let mut samples_ns = Vec::new();
    // Fixed input, same active Featured and four previously visited routes for both ELFs.
    for i in 0..24 {
        let start = std::time::Instant::now();
        store.update(&mut vcx, |s, cx| {
            seed_rows(
                s,
                if i % 2 == 0 {
                    "fixture/old"
                } else {
                    "fixture/new"
                },
                i % 2 == 0,
            );
            cx.notify();
        });
        draw(&mut vcx);
        samples_ns.push(start.elapsed().as_nanos() as u64);
    }
    let hidden = read_counts();
    println!("PROBE21_OFFSCREEN order=installed,favorites,pending,settings callbacks={hidden:?} child_parent={child_parent} settings_draws={child_settings_renders} cpu_turn_ns={samples_ns:?} trace={}", crate::frame_trace::report());
    for (i, route) in ROUTES.into_iter().enumerate() {
        navigate(route, &mut vcx);
        if i == 0 {
            assert_eq!(
                cx.read(|cx| install.read(cx).visible_id(0).to_owned()),
                "fixture/new"
            );
        } else {
            assert!(
                vcx.debug_bounds(new[i]).is_some(),
                "reopened {route:?}: expected {}",
                new[i]
            );
            assert!(vcx.debug_bounds(old[i]).is_none());
        }
    }
    if assert_ticket_guards() {
        assert_eq!(hidden, [0; 4]);
        assert_eq!(child_parent, 0);
    }
}

#[gpui::test]
async fn probe21_appearance_save(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let runtime = crate::app_runtime::build_tokio_runtime().unwrap();
    let mut options = yezi_core::runtime::BootstrapOptions::new(runtime.handle().clone());
    options.data_dir = Some(dir.path().join("data"));
    options.cache_dir = Some(dir.path().join("cache"));
    options.background_tasks = false;
    options.init_logger = false;
    options.register_protocol = false;
    let core = crate::app_runtime::bootstrap_core(&runtime, options).unwrap();
    core.settings().save_setting("language", "en-US").unwrap();
    core.settings().save_setting("theme", "light").unwrap();
    core.settings()
        .save_setting("update_frequency", "startup")
        .unwrap();
    let (store, counts, _subs) = cx.update(|cx| {
        gpui_component::init(cx);
        crate::app_runtime::YeziGlobal::init(cx, core.clone(), runtime.clone());
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        theme::set_theme_preference(theme::ThemePreference::Light, None, cx);
        let counts = Rc::new([Cell::new(0u32), Cell::new(0)]);
        let localized = counts.clone();
        let themed = counts.clone();
        let subs = [
            cx.observe_global::<Locale>(move |_| localized[0].set(localized[0].get() + 1)),
            cx.observe_global::<YeziTheme>(move |_| themed[1].set(themed[1].get() + 1)),
        ];
        (AppStore::init(cx), counts, subs)
    });
    cx.run_until_parked();
    for (key, value, expected) in [
        ("update_frequency", "manual", [0, 0]),
        ("theme", "dark", [0, 1]),
        ("theme", "dark", [0, 0]),
        ("language", "zh-CN", [1, 0]),
        ("language", "zh-CN", [0, 0]),
        ("ui_scale", "125", [0, 1]),
        ("ui_scale", "125", [0, 0]),
        ("font_size", "16", [0, 1]),
    ] {
        counts.iter().for_each(|counter| counter.set(0));
        let ack = cx.update(|cx| {
            store.update(cx, |store, cx| {
                store.save_setting_with_ack(key, value, None, cx).unwrap()
            })
        });
        ack.await.unwrap().unwrap();
        cx.run_until_parked();
        let observed = [counts[0].get(), counts[1].get()];
        assert_eq!(core.settings().get_settings().unwrap()[key], value);
        println!("PROBE21_GLOBAL setting={key} order=locale,theme notifications={observed:?}");
        if assert_ticket_guards() {
            assert_eq!(observed, expected);
        }
    }
}

#[gpui::test]
fn probe21_modal_without_manual_refresh(cx: &mut TestAppContext) {
    let ((store, shell), handle) =
        crate::window::test_window(cx, size(px(1280.0), px(860.0)), |window, cx| {
            gpui_component::init(cx);
            crate::shell::titlebar::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let shell = cx.new(|cx| MainShellView::new(store.clone(), window, cx));
            ((store, shell.clone()), Root::new(shell, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    crate::frame_trace::init();
    let (shell_notifies, _sub) = cx.update(|cx| count_notifications(&shell, cx));
    let mut timings_ns = Vec::new();
    crate::frame_trace::reset();
    for route in std::iter::once(ViewType::Home).chain(ROUTES) {
        store.update(&mut vcx, |s, cx| {
            s.navigate(route, cx);
        });
        draw(&mut vcx);
        let prior = vcx.update(|window, cx| window.focused(cx).unwrap());
        let start = std::time::Instant::now();
        store.update(&mut vcx, |s, cx| s.open_modal(OpenModal::RulesManager, cx));
        draw(&mut vcx);
        let host = cx.read(|cx| shell.read(cx).modal_host().clone());
        let modal = cx.read(|cx| host.read(cx).stack().top().unwrap().focus_handle(cx));
        let hit = vcx.update(|window, _| modal.is_rendered(window) && modal.is_focused(window));
        let prior_hidden = vcx.update(|window, _| !prior.is_focused(window));
        vcx.simulate_keystrokes("tab");
        draw(&mut vcx);
        let trapped = vcx.update(|window, cx| modal.contains_focused(window, cx));
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        let restored = vcx.update(|window, _| prior.is_focused(window));
        let dismissed = cx.read(|cx| host.read(cx).stack().is_empty());
        let unmounted = vcx.update(|window, _| !modal.is_rendered(window));
        timings_ns.push(start.elapsed().as_nanos() as u64);
        println!("PROBE21_MODAL route={route:?} hit={hit} trapped={trapped} prior_hidden={prior_hidden} dismissed={dismissed} restored={restored} unmounted={unmounted}");
        if assert_ticket_guards() {
            assert!(hit && trapped && prior_hidden && dismissed && restored && unmounted);
        }
        if !dismissed {
            store.update(&mut vcx, |s, cx| {
                s.close_top_modal(cx);
            });
            draw(&mut vcx);
        }
    }
    println!(
        "PROBE21_MODAL_SUMMARY shell_notifies={} cpu_turn_ns={timings_ns:?} trace={}",
        shell_notifies.get(),
        crate::frame_trace::report()
    );
    if assert_ticket_guards() {
        assert_eq!(shell_notifies.get(), 0);
    }
}

#[gpui::test]
fn modal_host_is_already_mounted_with_an_empty_stack(cx: &mut TestAppContext) {
    let (host, handle) = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        gpui_component::init(cx);
        crate::shell::titlebar::init_keybindings(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let store = AppStore::init(cx);
        let shell = cx.new(|cx| MainShellView::new(store, window, cx));
        let host = shell.read(cx).modal_host().clone();
        (host, Root::new(shell, window, cx))
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut vcx);
    crate::frame_trace::enable_for_test();
    // Only the empty host is made dirty; no AppStore notification or window refresh.
    host.update(&mut vcx, |host, cx| {
        assert!(host.stack().is_empty());
        cx.notify();
    });
    draw(&mut vcx);
    assert!(crate::frame_trace::value("render.modal") > 0);
}

struct GridObserver {
    count: Rc<Cell<u32>>,
    subscription: Option<gpui::Subscription>,
}

thread_local! {
    // Only the test that arms this probe observes the grid's private keyed
    // entity; the source overlay doesn't alter or call the decision branch.
    static GRID: std::cell::RefCell<Option<GridObserver>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn observe_grid_entity<T: 'static>(entity: &Entity<T>, cx: &mut App) {
    GRID.with_borrow_mut(|slot| {
        if let Some(probe) = slot {
            if probe.subscription.is_none() {
                let count = probe.count.clone();
                probe.subscription =
                    Some(cx.observe(entity, move |_, _| count.set(count.get() + 1)));
            }
        }
    });
}

#[gpui::test]
fn probe21_resize_keyed_notifications(cx: &mut TestAppContext) {
    use crate::components::CardGrid;
    use gpui::{div, AnyElement, Context, ParentElement as _, Render, Styled as _, Window};
    use yezi_core::config::CardSize;

    struct GridHarness(f32, Rc<Cell<(usize, f32)>>);
    impl Render for GridHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let cards: Vec<AnyElement> = (0..5)
                .map(|ix| {
                    div()
                        .debug_selector(|| format!("probe21-cell-{ix}"))
                        .h(px(40.0))
                        .w_full()
                        .into_any_element()
                })
                .collect();
            let measured = self.1.clone();
            div().w(px(self.0)).child(
                CardGrid::new("probe21-grid", cards, CardSize::Compact)
                    .fill_last_row()
                    .on_columns_measured(move |cols, width, _| measured.set((cols, width))),
            )
        }
    }
    let counts = Rc::new(Cell::new(0));
    GRID.set(Some(GridObserver {
        count: counts.clone(),
        subscription: None,
    }));
    let measured = Rc::new(Cell::new((0, 0.0)));
    let (grid, handle) =
        crate::window::test_window(cx, size(px(1000.0), px(800.0)), |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let grid = cx.new(|_| GridHarness(810.0, measured.clone()));
            (grid.clone(), Root::new(grid, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    GRID.with_borrow(|slot| {
        assert!(slot
            .as_ref()
            .is_some_and(|probe| probe.subscription.is_some()))
    });
    let mut deltas = Vec::new();
    let mut times_ns = Vec::new();
    for width in (811..=834).chain([799]).map(|w| w as f32) {
        counts.set(0);
        let start = std::time::Instant::now();
        grid.update(&mut vcx, |grid, cx| {
            grid.0 = width;
            cx.notify();
        });
        vcx.simulate_resize(size(px(width + 80.0), px(800.0)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        times_ns.push(start.elapsed().as_nanos() as u64);
        deltas.push(counts.get());
        let full = width >= 800.0;
        assert_eq!(measured.get(), (if full { 4 } else { 2 }, width));
        let first = vcx.debug_bounds("probe21-cell-0").unwrap().origin.y;
        let third = vcx.debug_bounds("probe21-cell-2").unwrap().origin.y;
        assert_eq!(first == third, full);
    }
    println!("PROBE21_RESIZE keyed_notify={deltas:?} cpu_turn_ns={times_ns:?}");
    GRID.set(None);
    if assert_ticket_guards() {
        assert_eq!(deltas[..24], [0; 24]);
        assert_eq!(deltas[24], 1);
    }
}

#[gpui::test]
fn probe21_icon_initials_are_lazy(cx: &mut TestAppContext) {
    use crate::components::AppIcon;
    use gpui::{Context, Render, Window};
    struct IconView(Option<std::path::PathBuf>);
    impl Render for IconView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            AppIcon::new("A real local icon")
                .app_id("fixture/lazy-icon")
                .override_path(self.0.clone())
                .icon_bg(include_str!("../tests/fixtures/ignored_catalog_icon_bg.txt").trim())
        }
    }
    let data = tempfile::tempdir().unwrap();
    let icon = data.path().join("local.svg");
    std::fs::write(&icon, r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#).unwrap();
    let (view, handle) = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let view = cx.new(|_| IconView(Some(icon)));
        (view.clone(), Root::new(view, window, cx))
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    for _ in 0..5 {
        draw(&mut vcx);
    }
    let icon_bounds = vcx
        .debug_bounds("app-icon-image-fixture/lazy-icon")
        .expect("real decoded SVG");
    crate::frame_trace::enable_for_test();
    for _ in 0..6 {
        draw(&mut vcx);
    }
    let image_initials = crate::frame_trace::value("21.icon_initials");
    let ignored_background_parses = crate::frame_trace::value("21.icon_bg_parse");
    view.update(&mut vcx, |view, cx| {
        view.0 = None;
        cx.notify();
    });
    draw(&mut vcx);
    let badge_bounds = vcx
        .debug_bounds("app-icon-fallback-fixture/lazy-icon")
        .expect("real placeholder");
    assert_eq!(icon_bounds, badge_bounds);
    let badge_initials = crate::frame_trace::value("21.icon_initials") - image_initials;
    assert!(badge_initials > 0);
    println!("PROBE21_ICON image_initials={image_initials} image_bg_parse={ignored_background_parses} badge_initials={badge_initials}");
    if assert_ticket_guards() {
        assert_eq!(image_initials, 0);
        assert_eq!(ignored_background_parses, 0);
    }
}
