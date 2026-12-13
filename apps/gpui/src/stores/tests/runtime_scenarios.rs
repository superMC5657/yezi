//! Fixed GPUI workloads. Use one test thread to keep trace summaries separate.

use super::*;
use crate::components::AppCard;
use crate::frame_trace;
use crate::shell::MainShellView;
use crate::views::installed::manage_model::{
    build_rules_map, build_updates_map, select_updatable_installed,
};
use gpui::{px, size, AppContext as _, Entity, VisualTestContext};
use gpui_component::Root;

#[gpui::test]
#[ignore = "manual frame trace workload"]
fn s1_catalog_and_cards(cx: &mut TestAppContext) {
    let (mut window, store, _shell) = main_window(cx, ViewType::Installed);
    let bind = || {
        cx.read(|cx| {
            let apps = store.read(cx).full_merged_catalog_apps();
            assert_eq!(apps.len(), 1_000);
            for (i, app) in apps.iter().enumerate() {
                std::hint::black_box(
                    AppCard::new(i, app.clone()).bind_app_store(store.clone(), cx),
                );
            }
        });
    };
    bind();
    frame_trace::reset();
    bind();
    report("S1.bind");

    for _ in 0..10 {
        window.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            store.read_with(&window, |s, _| s.sidebar_updates_count()),
            2
        );
    }

    assert_eq!(frame_trace::value("build.catalog"), 0);
    assert_eq!(frame_trace::value("build.platform"), 0);
    report("S1.draw");
    store.update(&mut window, |s, cx| {
        let mut replacement = catalog();
        replacement[2] = make_summary("acme/app2", &["linux"]);
        replacement[998] = make_summary("acme/new", &["windows"]);
        replacement.reverse();
        s.catalog.set_full_catalog_apps(replacement);
        cx.notify();
    });
    draw(&mut window);
    report("S1.replace");
    store.read_with(&window, |s, _| {
        assert_eq!(s.full_merged_catalog_apps().len(), 1_000);
        assert!(s.catalog.find_by_id("acme/app998").is_none());
        assert_eq!(
            s.catalog.find_by_id("ACME/APP2").unwrap().core.platforms,
            ["linux"]
        );
        assert_eq!(s.sidebar_updates_count(), 1);
        let counts = s.sidebar_platform_counts();
        assert_eq!((counts.windows, counts.linux), (18, 1));
        let updates = select_updatable_installed(
            &s.filtered_installed_apps(),
            &build_rules_map(&s.library.update_rules),
            &build_updates_map(&s.filtered_updates()),
        );
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].app_id, "acme/app3");
    });
}

fn catalog() -> Vec<AppSummary> {
    (0..999)
        .map(|i| {
            let platforms: &[&str] = match i {
                0..20 => &["windows"],
                _ if i % 3 == 0 => &[],
                _ if i % 3 == 1 => &["windows"],
                _ => &["linux"],
            };
            make_summary(&format!("acme/app{i}"), platforms)
        })
        .collect()
}

fn main_window(
    cx: &mut TestAppContext,
    route: ViewType,
) -> (VisualTestContext, Entity<AppStore>, Entity<MainShellView>) {
    frame_trace::init();
    let (store, shell, handle) = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        // Keep startup and network tasks out of the deterministic window.
        let store = AppStore::init(cx);
        store.update(cx, |s, cx| {
            s.catalog.set_full_catalog_apps(catalog());
            let entries = vec![make_custom_entry(
                "acme/local",
                "collected",
                false,
                &["windows"],
            )];
            s.catalog.sync_local_library_from_entries(&entries);
            s.library.set_custom_app_entries(entries);
            s.library.set_installed_apps(
                (0..20)
                    .map(|i| make_installed(&format!("acme/app{i}"), "portable"))
                    .collect(),
            );
            for i in 0..4 {
                s.library
                    .upsert_update_item(make_update(&format!("acme/app{i}")));
            }
            s.library.update_rules = [0, 1]
                .map(|i| UpdateRule {
                    app_id: format!("acme/app{i}"),
                    skipped_version: None,
                    is_frozen: i == 1,
                    is_hidden: i == 0,
                    updated_at: 1,
                })
                .into();
            s.set_selected_platforms(BTreeSet::from([PlatformId::Windows]), cx);
            s.navigate(route, cx);
        });

        let options = crate::window::build_main_window_options(1280., 860., cx);
        let mut shell = None;
        let handle = cx
            .open_window(options, |window, cx| {
                let view = cx.new(|cx| MainShellView::new(store.clone(), window, cx));
                shell = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap();
        (store, shell.unwrap(), handle)
    });

    let mut window = VisualTestContext::from_window(handle.into(), cx);
    window.simulate_resize(size(px(1280.), px(860.)));
    draw(&mut window);
    (window, store, shell)
}

fn report(phase: &str) {
    if frame_trace::enabled() {
        eprintln!("{phase} {}", frame_trace::report());
    }
    frame_trace::reset();
}

fn draw(window: &mut VisualTestContext) {
    window.run_until_parked();
    window.update(|window, cx| window.draw(cx).clear(cx));
    window.run_until_parked();
}

const SEARCH: &str = if cfg!(target_os = "macos") {
    "cmd-k"
} else {
    "ctrl-k"
};

#[gpui::test]
#[ignore = "manual frame trace workload"]
fn s2_background_progress(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_tokio, core) = make_test_core(dir.path());
    let (mut window, store, shell) = main_window(cx, ViewType::Home);
    for route in [ViewType::Latest, ViewType::Categories, ViewType::Settings] {
        store.update(&mut window, |s, cx| s.navigate(route, cx));
        draw(&mut window);
    }
    let (tx, rx) = tokio::sync::broadcast::channel(512);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (_pump, _listener) = cx.update(|cx| {
        let seen = seen.clone();
        let listener = crate::app_runtime::on_core_event(cx, move |event, _| {
            if let CoreEvent::DownloadProgress(p) = event {
                seen.borrow_mut().push(p.downloaded_bytes);
            }
        });
        (spawn_core_event_pump_with_rx(rx, core, cx), listener)
    });

    window.simulate_keystrokes(SEARCH);
    draw(&mut window);
    frame_trace::reset();
    for i in 1..=256 {
        tx.send(CoreEvent::DownloadProgress(DownloadProgressPayload {
            task_id: format!("acme/app{}", i % 2),
            downloaded_bytes: i,
            total_bytes: 512,
            speed_bytes_per_sec: 256,
            state: yezi_core::models::DownloadState::Downloading,
            message: None,
            file_name: Some("test.zip".to_owned()),
        }))
        .unwrap();
    }
    drop(tx);
    window.simulate_input("abc");
    draw(&mut window);
    report("S2.progress");
    assert_eq!(*seen.borrow(), (1..=256).collect::<Vec<_>>());
    cx.read(|cx| {
        let titlebar = shell.read(cx).titlebar().read(cx);
        assert_eq!(titlebar.search_input().read(cx).value().as_ref(), "abc");
        let s = store.read(cx);
        assert_eq!(s.current_view(), ViewType::Settings);
        assert_eq!(s.downloads.get("acme/app0").unwrap().downloaded_bytes, 256);
        assert_eq!(s.downloads.get("acme/app1").unwrap().downloaded_bytes, 255);
    });

    store.update(&mut window, |s, cx| s.navigate(ViewType::Latest, cx));
    draw(&mut window);
    report("S2.return");
}

#[gpui::test]
#[ignore = "manual frame trace workload"]
fn s3_toasts_and_modals(cx: &mut TestAppContext) {
    use crate::components::toast_duration;
    use crate::modals::ModalViewInstance;
    use gpui::Focusable as _;
    use yezi_core::models::AppDetail;

    let (mut window, store, shell) = main_window(cx, ViewType::Installed);
    if frame_trace::enabled() {
        assert!(frame_trace::value("build.installed_row") > 0);
    }
    let toasts = store.read_with(&window, |s, _| s.toast_store().unwrap());

    for auto in [true, false] {
        let id = toasts.update(&mut window, |s, cx| s.show_info("Test", cx));
        draw(&mut window);
        assert_eq!(
            toasts.read_with(&window, |s, _| s.current().unwrap().id),
            id
        );
        frame_trace::reset();
        if auto {
            cx.executor()
                .advance_clock(toast_duration(NoticeTone::Info));
        } else {
            assert!(toasts.update(&mut window, |s, cx| s.dismiss(id, cx)));
        }
        draw(&mut window);
        if frame_trace::enabled() {
            assert!(frame_trace::value("render.toast") > 0);
            for key in [
                "build.installed_row",
                "render.content",
                "render.sidebar",
                "derive.sidebar",
                "render.titlebar",
            ] {
                assert_eq!(frame_trace::value(key), 0, "{key} on dismiss (auto={auto})");
            }
        }
        report(if auto { "S3.auto" } else { "S3.dismiss" });
        assert!(toasts.read_with(&window, |s, _| s.current().is_none()));
    }

    window.simulate_keystrokes(SEARCH);
    draw(&mut window);
    let search = window.update(|window, cx| {
        let input = shell.read(cx).titlebar().read(cx).search_input();
        let focus = input.read(cx).focus_handle(cx);
        assert!(focus.is_focused(window));
        focus
    });

    let app_id = "acme/app3".to_string();
    store.update(&mut window, |s, cx| {
        s.open_modal(
            OpenModal::AppDetail {
                app_id: app_id.clone(),
                force_refresh: false,
            },
            cx,
        );
    });
    draw(&mut window);
    let detail = window.update(|window, cx| {
        let stack = shell.read(cx).modal_host().read(cx).stack();
        let top = stack.top().unwrap();
        assert!(top.focus_handle(cx).is_focused(window));
        let ModalViewInstance::AppDetail(detail) = &top.view else {
            panic!("expected app detail")
        };
        detail.clone()
    });

    report("S3.detail");
    const IMAGE: &str = "https://example.invalid/fixture.png";
    detail.update(&mut window, |modal, cx| {
        let detail = AppDetail {
            core: make_summary(&app_id, &["windows"]).core,
            readme_markdown: format!(
                "![Image]({IMAGE})\n\n{}",
                "## Section\n\nSample text.\n\n".repeat(256)
            ),
            readme_variants: None,
            changelog: String::new(),
            releases: Vec::new(),
            cached_at: None,
            is_stale: None,
            is_private: false,
        };
        assert!(modal.apply_loaded_detail(modal.req_seq(), detail, cx));
    });
    draw(&mut window);
    report("S3.readme");
    let image =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/icons/32x32.png");
    assert!(image.is_file());
    cx.update(|cx| {
        AssetImageCache::try_global(cx)
            .unwrap()
            .update(cx, |cache, cx| {
                cache.publish_cached(IMAGE, image, cx);
            });
    });
    draw(&mut window);

    if frame_trace::enabled() {
        assert!(frame_trace::value("observe.asset") > 0);
        assert!(frame_trace::value("scan.readme") > 0);
        assert_eq!(frame_trace::value("build.installed_row"), 0);
        assert_eq!(frame_trace::value("derive.sidebar"), 0);
    }
    report("S3.image");
    let id = toasts.update(&mut window, |s, cx| s.show_info("Test", cx));
    draw(&mut window);
    frame_trace::reset();
    toasts.update(&mut window, |s, cx| s.dismiss(id, cx));
    window.run_until_parked();
    if frame_trace::enabled() {
        assert!(frame_trace::value("render.toast") > 0);
        assert_eq!(frame_trace::value("render.modal"), 0);
        assert_eq!(frame_trace::value("scan.readme"), 0);
    }
    report("S3.dismiss_with_readme");
    store.update(&mut window, |s, cx| {
        s.open_modal(OpenModal::ShareBadge { app_id }, cx);
    });
    draw(&mut window);
    window.update(|window, cx| {
        let stack = shell.read(cx).modal_host().read(cx).stack();
        assert_eq!(stack.len(), 2);
        assert!(stack.top().unwrap().focus_handle(cx).is_focused(window));
    });
    window.simulate_keystrokes("escape");
    draw(&mut window);
    window.update(|window, cx| {
        assert_eq!(shell.read(cx).modal_stack(cx).len(), 1);
        assert!(detail.read(cx).focus_handle(cx).is_focused(window));
    });
    window.simulate_keystrokes("escape");
    draw(&mut window);
    window.update(|window, cx| {
        assert!(shell.read(cx).modal_stack(cx).is_empty());
        assert!(search.is_focused(window));
    });
    report("S3.stack");
}

#[gpui::test]
fn avatar_only_repaints_sidebar_for_its_own_url(cx: &mut TestAppContext) {
    let (mut window, store, _) = main_window(cx, ViewType::Installed);
    const AVATAR: &str = "https://example.invalid/avatar.png";
    store.update(&mut window, |s, cx| {
        s.library.oauth_user = Some(OAuthUser {
            login: "alice".into(),
            avatar_url: AVATAR.into(),
            has_list_scope: true,
            has_org_scope: true,
            is_expired: false,
        });
        cx.notify();
    });
    draw(&mut window);
    let cache = cx.update(|cx| AssetImageCache::try_global(cx).unwrap());
    let image =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/icons/32x32.png");
    frame_trace::enable_for_test();
    for url in ["https://example.invalid/other.png", AVATAR] {
        frame_trace::reset();
        cache.update(&mut window, |c, cx| {
            c.publish_cached(url, image.clone(), cx)
        });
        window.run_until_parked();
        assert_eq!(frame_trace::value("derive.sidebar") > 0, url == AVATAR);
        assert_eq!(frame_trace::value("build.installed_row"), 0);
    }
}

#[gpui::test]
fn cached_view_shell_scroll_keeps_navigation_and_native_controls(cx: &mut TestAppContext) {
    use gpui::{point, ScrollDelta, ScrollEvent};
    let (mut window, store, shell) = main_window(cx, ViewType::Installed);
    let content = shell.read_with(&window, |s, _| s.view_shell().clone());
    let area = content.read_with(&window, |s, _| s.scroll_handle().bounds());
    assert_eq!(area.origin, point(px(220.), px(40.)));
    assert_eq!(area.size, size(px(1060.), px(820.)));
    frame_trace::enable_for_test();
    window.simulate_event(ScrollEvent {
        position: area.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
        ..Default::default()
    });
    draw(&mut window);
    let y = content.read_with(&window, |s, _| s.current_scroll_y());
    assert!(y > 0.);
    assert_eq!(frame_trace::value("render.titlebar"), 0);
    assert_eq!(frame_trace::value("render.sidebar"), 0);
    assert_eq!(
        frame_trace::value("paint.window_controls"),
        frame_trace::value("paint")
    );
    window.update(|window, cx| {
        use gpui::WindowControlArea::*;
        let title = shell.read(cx).titlebar().read(cx);
        let hit = |x| title.window_control_at(point(px(x), px(20.)), window);
        assert_eq!(hit(160.), Some(Drag));
        assert_eq!(hit(640.), None);
        #[cfg(target_os = "windows")]
        assert_eq!(
            [hit(1188.), hit(1221.), hit(1254.)],
            [Some(Min), Some(Max), Some(Close)]
        );
    });
    store.update(&mut window, |s, cx| s.navigate(ViewType::Latest, cx));
    draw(&mut window);
    store.update(&mut window, |s, cx| s.navigate(ViewType::Installed, cx));
    draw(&mut window);
    assert_eq!(content.read_with(&window, |s, _| s.current_scroll_y()), y);
    let pages = std::rc::Rc::new(std::cell::Cell::new(0));
    let _events = cx.update(|cx| {
        let pages = pages.clone();
        cx.subscribe(&store, move |_, event: &AppEvent, _| {
            if matches!(
                event,
                AppEvent::ViewNearBottom {
                    view: ViewType::Installed
                }
            ) {
                pages.set(pages.get() + 1);
            }
        })
    });
    for _ in 0..2 {
        window.simulate_event(ScrollEvent {
            position: area.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
            ..Default::default()
        });
        draw(&mut window);
    }
    assert_eq!(pages.get(), 1);
}

#[gpui::test]
fn cached_shell_reacts_to_appearance_and_collapse_with_toast_visible(cx: &mut TestAppContext) {
    use crate::theme::{ThemePreference, UiScale};
    use gpui::{point, Modifiers};
    let (mut window, store, shell) = main_window(cx, ViewType::Installed);
    frame_trace::enable_for_test();
    for change in 0..3 {
        frame_trace::reset();
        window.update(|window, cx| match change {
            0 => Locale::set(cx, Locale::ZhCn),
            1 => theme::set_theme_preference(ThemePreference::Dark, Some(window), cx),
            _ => theme::set_ui_scale(UiScale::Scale125, Some(window), cx),
        });
        draw(&mut window);
        for key in ["render.titlebar", "render.sidebar", "render.content"] {
            assert!(frame_trace::value(key) > 0, "{key} after change {change}");
        }
    }
    window.simulate_resize(size(px(1120.), px(800.)));
    draw(&mut window);
    store.update(&mut window, |s, cx| {
        s.emit_toast("OK", NoticeTone::Info, cx)
    });
    draw(&mut window);
    #[cfg(target_os = "windows")]
    window.update(|window, cx| {
        let title = shell.read(cx).titlebar().read(cx);
        assert_eq!(
            title.window_control_at(point(px(1094.), px(20.)), window),
            Some(gpui::WindowControlArea::Close)
        );
        assert_eq!(
            title.window_control_at(point(px(1254.), px(20.)), window),
            None
        );
    });
    let toggle_x = if cfg!(target_os = "macos") { 92. } else { 24. };
    window.simulate_click(point(px(toggle_x), px(20.)), Modifiers::none());
    draw(&mut window);
    shell.read_with(&window, |s, cx| {
        assert!(s.sidebar().read(cx).is_collapsed());
        let area = s.view_shell().read(cx).scroll_handle().bounds();
        assert_eq!(area.origin, point(px(56.), px(40.)));
        assert_eq!(area.size, size(px(1064.), px(760.)));
    });
}

#[gpui::test]
fn main_shell_toast_close_and_blocking_modal_preserve_search(cx: &mut TestAppContext) {
    use crate::stores::{InstallConfirmKind, InstallConfirmRequest};
    use gpui::{point, Focusable as _, Modifiers};
    let (mut window, store, shell) = main_window(cx, ViewType::Installed);
    let toasts = store.read_with(&window, |s, _| s.toast_store().unwrap());
    frame_trace::enable_for_test();
    toasts.update(&mut window, |s, cx| s.show_info("Hello", cx));
    draw(&mut window);
    frame_trace::reset();
    window.simulate_click(point(px(1232.), px(816.)), Modifiers::none());
    draw(&mut window);
    assert!(toasts.read_with(&window, |s, _| s.current().is_none()));
    assert_eq!(frame_trace::value("build.installed_row"), 0);
    assert_eq!(frame_trace::value("derive.sidebar"), 0);
    toasts.update(&mut window, |s, cx| s.show_info("Timed", cx));
    draw(&mut window);
    frame_trace::reset();
    cx.executor()
        .advance_clock(crate::components::toast_duration(NoticeTone::Info));
    draw(&mut window);
    assert!(toasts.read_with(&window, |s, _| s.current().is_none()));
    assert_eq!(frame_trace::value("build.installed_row"), 0);
    assert_eq!(frame_trace::value("derive.sidebar"), 0);
    window.simulate_keystrokes(SEARCH);
    let title = shell.read_with(&window, |s, _| s.titlebar().clone());
    title.update(&mut window, |t, cx| {
        t.set_search_history_for_test(vec!["example".into()], cx)
    });
    draw(&mut window);
    let input = shell.read_with(&window, |s, cx| {
        s.titlebar().read(cx).search_input().clone()
    });
    toasts.update(&mut window, |s, cx| s.show_info("Hello", cx));
    draw(&mut window);
    assert!(title.read_with(&window, |t, _| t.is_dropdown_open()));
    window.simulate_input("test");
    draw(&mut window);
    assert_eq!(input.read_with(&window, |i, _| i.value()), "test");
    store.update(&mut window, |s, cx| {
        s.open_modal(
            OpenModal::InstallConfirm(InstallConfirmRequest {
                app_id: "acme/app2".into(),
                kind: InstallConfirmKind::DeepLink,
            }),
            cx,
        );
    });
    draw(&mut window);
    window.update(|window, cx| {
        let title = shell.read(cx).titlebar().read(cx);
        assert_eq!(
            title.window_control_at(point(px(160.), px(20.)), window),
            None
        );
    });
    for key in ["tab", "shift-tab", SEARCH, "escape"] {
        window.simulate_keystrokes(key);
        draw(&mut window);
        window.update(|window, cx| {
            let stack = shell.read(cx).modal_host().read(cx).stack();
            assert_eq!(stack.len(), 1);
            assert!(stack
                .top()
                .unwrap()
                .focus_handle(cx)
                .contains_focused(window, cx));
        });
    }
    store.update(&mut window, |s, cx| s.close_top_modal(cx));
    draw(&mut window);
    window.update(|window, cx| assert!(input.read(cx).focus_handle(cx).is_focused(window)));
}

fn progress(id: &str, bytes: u64) -> CoreEvent {
    CoreEvent::DownloadProgress(DownloadProgressPayload {
        task_id: id.to_owned(),
        downloaded_bytes: bytes,
        total_bytes: 100,
        speed_bytes_per_sec: 5,
        state: yezi_core::models::DownloadState::Downloading,
        message: None,
        file_name: None,
    })
}

#[gpui::test]
fn progress_targets_the_matching_detail_once_per_batch(cx: &mut TestAppContext) {
    use crate::modals::ModalViewInstance;
    let (mut window, store, shell) = main_window(cx, ViewType::Settings);
    store.update(&mut window, |s, cx| {
        s.open_modal(
            OpenModal::AppDetail {
                app_id: "acme/app2".into(),
                force_refresh: false,
            },
            cx,
        )
    });
    draw(&mut window);
    let detail = cx.read(|cx| {
        let top = shell.read(cx).modal_host().read(cx).stack().top().unwrap();
        let ModalViewInstance::AppDetail(detail) = &top.view else {
            panic!()
        };
        detail.clone()
    });
    let seen = std::rc::Rc::new(std::cell::Cell::new(0));
    let _sub = cx.update(|cx| {
        let seen = seen.clone();
        cx.observe(&detail, move |_, _| seen.set(seen.get() + 1))
    });
    frame_trace::enable_for_test();
    store.update(&mut window, |s, cx| {
        s.handle_core_event(&progress("acme/app1", 25), cx)
    });
    assert_eq!(seen.get(), 0);
    store.update(&mut window, |s, cx| {
        for bytes in 1..=64 {
            s.handle_core_event(&progress("ACME/app2", bytes), cx);
        }
    });
    assert_eq!(seen.get(), 1);
    window.run_until_parked();
    assert!(frame_trace::value("render.modal") > 0);
    assert_eq!(frame_trace::value("observe.sidebar"), 0);
    assert_eq!(frame_trace::value("derive.modal_stack"), 0);
    assert_eq!(frame_trace::value("notify.store"), 0);
    cx.read(|cx| {
        let store = store.read(cx);
        assert_eq!(
            store.downloads.get("acme/app2").unwrap().downloaded_bytes,
            64
        );
        assert_eq!(
            store.install_status("acme/app2").download_progress_pct,
            Some(64)
        );
    });
    store.update(&mut window, |s, cx| {
        s.close_top_modal(cx);
    });
    draw(&mut window);
    let after_close = seen.get();
    store.update(&mut window, |s, cx| {
        s.handle_core_event(&progress("acme/app2", 65), cx)
    });
    assert_eq!(seen.get(), after_close);
}

struct Cards(
    Entity<AppStore>,
    Entity<crate::views::installed::InstalledView>,
);

impl gpui::Render for Cards {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::ParentElement as _;
        gpui::div()
            .child(self.1.clone())
            .children(["acme/a", "acme/b"].map(|id| {
                AppCard::new(id, make_summary(id, &["windows"])).bind_app_store(self.0.clone(), cx)
            }))
    }
}

#[gpui::test]
fn task_and_check_batches_reach_only_rendered_cards_and_downloads(cx: &mut TestAppContext) {
    use crate::views::installed::{manage_model::InstalledFilterTabId, InstalledView};
    let (store, cards, installed, handle) = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let store = AppStore::init(cx);
        store.update(cx, |s, cx| s.navigate(ViewType::Installed, cx));
        let mut cards = None;
        let mut installed = None;
        let handle = cx
            .open_window(Default::default(), |window, cx| {
                let view = cx.new(|cx| InstalledView::new(store.clone(), window, cx));
                installed = Some(view.clone());
                let content = cx.new(|_| Cards(store.clone(), view));
                cards = Some(content.clone());
                cx.new(|cx| Root::new(content, window, cx))
            })
            .unwrap();
        (store, cards.unwrap(), installed.unwrap(), handle)
    });
    let mut window = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut window);
    let counts = std::rc::Rc::new(std::cell::Cell::new((0, 0)));
    let _subs = cx.update(|cx| {
        let a = counts.clone();
        let b = counts.clone();
        (
            cx.observe(&cards, move |_, _| a.set((a.get().0 + 1, a.get().1))),
            cx.observe(&installed, move |_, _| b.set((b.get().0, b.get().1 + 1))),
        )
    });
    store.update(&mut window, |s, cx| {
        for id in ["acme/a", "acme/b", "acme/c"] {
            s.handle_core_event(&progress(id, 10), cx);
        }
    });
    assert_eq!(counts.get(), (1, 1));
    store.update(&mut window, |s, cx| {
        s.handle_core_event(&progress("acme/a", 20), cx)
    });
    assert_eq!(counts.get(), (2, 1));
    installed.update(&mut window, |v, cx| {
        v.set_active_tab(InstalledFilterTabId::Downloads, cx)
    });
    draw(&mut window);
    counts.set((0, 0));
    store.update(&mut window, |s, cx| {
        s.handle_core_event(&progress("acme/c", 20), cx)
    });
    assert_eq!(counts.get(), (0, 1));
    store.update(&mut window, |s, cx| {
        for checked in 1..=10 {
            s.handle_core_event(
                &CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
                    checked,
                    total: 10,
                    app_id: "acme/c".into(),
                    app_name: "C".into(),
                }),
                cx,
            );
        }
    });
    assert_eq!(counts.get(), (0, 2));
}

#[gpui::test]
fn icon_lanes_notify_only_changed_targets_and_patch_all_mirrors(cx: &mut TestAppContext) {
    let (mut window, store, shell) = main_window(cx, ViewType::Settings);
    let icons = store.update(&mut window, |s, cx| {
        let rows = [
            make_summary("acme/app2", &["windows"]),
            make_summary("acme/app3", &["windows"]),
        ];
        s.search.list_cache.write(
            &SearchPageWrite {
                query: "app",
                page: 1,
                per_page: 10,
                rows: &rows,
                has_more: false,
                has_private: false,
                now_ms: 10,
            },
            &mut s.enrich_cache,
        );
        s.starred_session.write_page("user", 1, &rows, false, 10);
        s.open_modal(
            OpenModal::AppDetail {
                app_id: "acme/app2".into(),
                force_refresh: false,
            },
            cx,
        );
        s.icon_store().unwrap()
    });
    icons.update(&mut window, |s, _| {
        s.set_search_gate(Some("query".into()), Some(7));
        s.set_trend_gate(Some("board".into()), Some(7));
        s.set_starred_gate(Some(7));
        s.set_launchpad_gate(Some(7));
    });
    draw(&mut window);
    let seen = std::rc::Rc::new(std::cell::Cell::new(0));
    let _sub = cx.update(|cx| {
        let top = shell.read(cx).modal_host().read(cx).stack().top().unwrap();
        let crate::modals::ModalViewInstance::AppDetail(detail) = &top.view else {
            panic!()
        };
        let seen = seen.clone();
        cx.observe(&detail.clone(), move |_, _| seen.set(seen.get() + 1))
    });
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/icons/32x32.png");
    let hit = |id: &str, context| {
        CoreEvent::IconReady(IconReadyPayload {
            id: id.into(),
            path: path.clone(),
            url: String::new(),
            level: 2,
            via: "live".into(),
            context,
        })
    };
    let lanes = |gen| {
        [
            IconFetchCtx::Search {
                search_id: "query".into(),
                gen,
            },
            IconFetchCtx::Trend {
                board: "board".into(),
                gen,
            },
            IconFetchCtx::Starred { gen },
            IconFetchCtx::Launchpad { gen },
        ]
    };
    frame_trace::enable_for_test();
    store.update(&mut window, |s, cx| {
        for lane in lanes(6) {
            s.handle_core_event(&hit("ACME/app2", lane), cx);
        }
    });
    assert_eq!(seen.get(), 0);
    store.update(&mut window, |s, cx| {
        s.handle_core_event(&hit("acme/app3", IconFetchCtx::Starred { gen: 7 }), cx)
    });
    assert_eq!(seen.get(), 0);
    for _ in 0..2 {
        store.update(&mut window, |s, cx| {
            for lane in lanes(7) {
                s.handle_core_event(&hit("ACME/app2", lane), cx);
            }
        });
        assert_eq!(seen.get(), 1);
    }
    let assert_mirrors = |window: &mut VisualTestContext, first: &str| {
        store.update(window, |s, _| {
            let search = s.search.list_cache.read("app", 1, 10, 11).unwrap();
            let (starred, ..) = s.starred_session.read_page("user", 1, 11).unwrap();
            for (index, id) in ["acme/app2", "acme/app3"].iter().enumerate() {
                let expected = if index == 0 {
                    first
                } else {
                    path.to_str().unwrap()
                };
                assert_eq!(s.catalog.find_by_id(id).unwrap().core.icon, expected);
                assert_eq!(search.rows[index].core.icon, expected);
                assert_eq!(starred[index].core.icon, expected);
            }
        })
    };
    assert_mirrors(&mut window, path.to_str().unwrap());
    icons.update(&mut window, |s, cx| {
        s.admit_icon_hit(
            AdmitIconHitArgs::explicit_badge("acme/app2").force(true),
            cx,
        )
    });
    assert_mirrors(&mut window, "");
    assert_eq!(seen.get(), 2);
    assert_eq!(frame_trace::value("notify.store"), 0);
}

#[gpui::test]
fn pagination_and_toast_emit_events_without_store_changes(cx: &mut TestAppContext) {
    let (mut window, store, _) = main_window(cx, ViewType::Settings);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _sub = cx.update(|cx| {
        let seen = seen.clone();
        cx.subscribe(&store, move |_, event: &AppEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
    });
    let events = [
        AppEvent::ViewNearBottom {
            view: ViewType::Settings,
        },
        AppEvent::toast("Done", NoticeTone::Success),
    ];
    frame_trace::enable_for_test();
    store.update(&mut window, |s, cx| {
        for event in &events {
            s.trigger_app_event(event.clone(), cx);
        }
    });
    assert_eq!(seen.borrow().as_slice(), &events);
    assert_eq!(frame_trace::value("notify.store"), 0);
    assert_eq!(frame_trace::value("observe.sidebar"), 0);
    assert_eq!(frame_trace::value("derive.modal_stack"), 0);
}
