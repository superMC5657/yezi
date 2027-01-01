//! Fixed GPUI workloads. Use one test thread to keep trace summaries separate.

use super::*;
use crate::components::AppCard;
use crate::frame_trace;
use crate::shell::MainShellView;
use crate::views::installed::manage_model::{
    build_rules_map, build_updates_map, select_updatable_installed,
};
use crate::views::viewport::BuiltRow;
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
    let ((store, shell), handle) =
        crate::window::test_window(cx, size(px(1280.), px(860.)), |window, cx| {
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
                        .upsert_update_item(std::sync::Arc::new(make_update(&format!(
                            "acme/app{i}"
                        ))));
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

            let view = cx.new(|cx| MainShellView::new(store.clone(), window, cx));

            ((store, view.clone()), Root::new(view, window, cx))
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
    let tx = yezi_core::events::EventHub::new(512);
    let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &tx);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (_pump, _listener) = cx.update(|cx| {
        let seen = seen.clone();
        let listener = crate::app_runtime::on_core_event(cx, move |event, _| {
            if let CoreEvent::DownloadProgress(p) = event {
                seen.borrow_mut().push(p.downloaded_bytes);
            }
        });
        (spawn_core_event_pump_with_stream(rx, cx), listener)
    });

    window.simulate_keystrokes(SEARCH);
    draw(&mut window);
    frame_trace::reset();
    for i in 1..=256 {
        tx.emit(CoreEvent::DownloadProgress(DownloadProgressPayload {
            attempt_id: None,
            task_id: format!("acme/app{}", i % 2),
            downloaded_bytes: i,
            total_bytes: 512,
            speed_bytes_per_sec: 256,
            state: yezi_core::models::DownloadState::Downloading,
            message: None,
            file_name: Some("test.zip".to_owned()),
        }));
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
    const BADGE: &str = "https://img.shields.io/badge/YeZi-demo-111111";
    const CENTER: &str = "https://example.invalid/center.png";
    const IMAGE: &str = "https://example.invalid/fixture.png";
    detail.update(&mut window, |modal, cx| {
        let detail = AppDetail {
            release_target: None,
            release: None,
            core: make_summary(&app_id, &["windows"]).core,
            readme_markdown: format!(
                "![Image]({IMAGE})\n\n![badge]({BADGE})\n\n<p align=\"center\"><img src=\"{CENTER}\" /></p>\n\n{}",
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
    for _ in 0..10 {
        detail.update(&mut window, |_, cx| cx.notify());
        draw(&mut window);
    }
    if frame_trace::enabled() {
        assert_eq!(frame_trace::value("scan.readme"), 0);
        assert!(frame_trace::value("render.modal") >= 10);
    }
    report("S3.stable");
    for url in [
        "https://example.invalid/unrelated.png",
        IMAGE,
        BADGE,
        CENTER,
    ] {
        cx.update(|cx| {
            AssetImageCache::try_global(cx)
                .unwrap()
                .update(cx, |cache, cx| {
                    cache.publish_cached(url, image.clone(), cx);
                });
        });
        draw(&mut window);
        if frame_trace::enabled() {
            assert_eq!(
                frame_trace::value("observe.asset") > 0,
                !url.ends_with("unrelated.png")
            );
            assert_eq!(frame_trace::value("scan.readme"), 0);
            assert_eq!(frame_trace::value("build.installed_row"), 0);
            assert_eq!(frame_trace::value("render.sidebar"), 0);
        }
    }
    if frame_trace::enabled() {
        assert!(frame_trace::value("image.resolved") >= 3);
    }
    report("S3.image");
    for _ in 0..10 {
        detail.update(&mut window, |_, cx| cx.notify());
        draw(&mut window);
    }
    if frame_trace::enabled() {
        assert_eq!(frame_trace::value("scan.readme"), 0);
        assert_eq!(frame_trace::value("image.background_read"), 0);
        assert!(frame_trace::value("image.resolved") >= 30);
    }
    report("S3.warm");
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
        assert_eq!(frame_trace::value("render.sidebar") > 0, url == AVATAR);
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
        let hit = |x| {
            shell
                .read(cx)
                .window_control_at(point(px(x), px(20.)), window, cx)
        };
        assert_eq!(hit(160.), Some(Drag), "sidebar header");
        assert_eq!(hit(198.), None, "sidebar toggle");
        assert_eq!(hit(240.), Some(Drag), "gutter left of the search box");
        assert_eq!(hit(640.), None, "search box");
        assert_eq!(hit(900.), Some(Drag), "blank titlebar");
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
        let hit = |x| {
            shell
                .read(cx)
                .window_control_at(point(px(x), px(20.)), window, cx)
        };
        assert_eq!(hit(1094.), Some(gpui::WindowControlArea::Close));
        assert_eq!(hit(1254.), None);
    });
    let toggle = window.debug_bounds("sidebar-toggle").unwrap();
    window.simulate_click(toggle.center(), Modifiers::none());
    draw(&mut window);
    shell.read_with(&window, |s, cx| {
        assert!(s.sidebar().read(cx).is_collapsed());
        let area = s.view_shell().read(cx).scroll_handle().bounds();
        let sidebar = px(crate::shell::SIDEBAR_COLLAPSED_WIDTH * 1.25);
        assert_eq!(area.origin, point(sidebar, px(50.)));
        assert_eq!(area.size, size(px(1120.) - sidebar, px(750.)));
    });
}

#[gpui::test]
fn main_shell_toast_close_and_blocking_modal_preserve_search(cx: &mut TestAppContext) {
    use crate::stores::{InstallConfirmKind, InstallConfirmRequest};
    use gpui::{point, Focusable as _, Modifiers};
    let (mut window, store, shell) = main_window(cx, ViewType::Installed);
    let toasts = store.read_with(&window, |s, _| s.toast_store().unwrap());
    frame_trace::enable_for_test();
    let hello = toasts.update(&mut window, |s, cx| s.show_info("Hello", cx));
    draw(&mut window);
    let close = window
        .debug_bounds(format!("yezi-toast-close-{hello}").leak())
        .unwrap();
    frame_trace::reset();
    window.simulate_click(close.center(), Modifiers::none());
    draw(&mut window);
    assert!(toasts.read_with(&window, |s, _| s.current().is_none()));
    assert_eq!(frame_trace::value("build.installed_row"), 0);
    assert_eq!(frame_trace::value("render.sidebar"), 0);
    // 移开指针，否则下一条出现在指针下会一直停留
    window.simulate_mouse_move(point(px(1265.), px(845.)), None, Modifiers::none());
    toasts.update(&mut window, |s, cx| s.show_info("Timed", cx));
    draw(&mut window);
    frame_trace::reset();
    cx.executor()
        .advance_clock(crate::components::toast_duration(NoticeTone::Info));
    draw(&mut window);
    assert!(toasts.read_with(&window, |s, _| s.current().is_none()));
    assert_eq!(frame_trace::value("build.installed_row"), 0);
    assert_eq!(frame_trace::value("render.sidebar"), 0);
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
        let hit = |x| {
            shell
                .read(cx)
                .window_control_at(point(px(x), px(20.)), window, cx)
        };
        assert_eq!([hit(160.), hit(900.)], [None, None]);
    });
    for key in ["tab", "shift-tab", SEARCH] {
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
    window.simulate_keystrokes("escape");
    draw(&mut window);
    window.update(|window, cx| assert!(input.read(cx).focus_handle(cx).is_focused(window)));
}

fn progress(id: &str, bytes: u64) -> CoreEvent {
    CoreEvent::DownloadProgress(DownloadProgressPayload {
        attempt_id: None,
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
    let ((store, cards, installed), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            crate::window::init_components(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| s.navigate(ViewType::Installed, cx));

            let view = cx.new(|cx| InstalledView::new(store.clone(), window, cx));

            let content = cx.new(|_| Cards(store.clone(), view.clone()));

            (
                (store, content.clone(), view),
                Root::new(content, window, cx),
            )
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

fn check_viewport(window: &mut VisualTestContext, shell: &Entity<MainShellView>, count: usize) {
    let view = shell.read_with(window, |s, _| s.view_shell().clone());
    frame_trace::enable_for_test();
    for pos in [0., 0.5, 1., 0.5] {
        view.update(window, |v, cx| {
            v.set_scroll_y(f32::from(v.scroll_handle().max_offset().y) * pos);
            cx.notify();
        });
        draw(window);
        frame_trace::reset();
        let built = crate::views::viewport::record(|| {
            window.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        });
        let start = built.first().expect("visible row");
        let last = built.last().unwrap();
        eprintln!(
            "S4 {count} at {pos}: {} rows {}..{} cols={} clip={:?}",
            built.len(),
            start.start,
            last.start,
            start.cols,
            start.clip
        );
        assert_eq!(start.count, count);
        let callbacks = frame_trace::value("build.card")
            + frame_trace::value("build.installed_row")
            + frame_trace::value("build.task");
        assert_eq!(
            callbacks as usize,
            built
                .iter()
                .map(|r| r.cols.min(r.count - r.start))
                .sum::<usize>()
        );

        // 可见行之外上下各多一行，供 Tab 走到屏幕外；不能再多
        assert!(
            built.len()
                <= 3 + (f32::from(start.clip.size.height)
                    / f32::from(
                        built
                            .iter()
                            .map(|b| b.height)
                            .min_by(|a, b| a.partial_cmp(b).unwrap())
                            .unwrap()
                    ))
                .ceil() as usize
        );
        assert!(start.clip.size.height <= px(860.));
        let hidden = built
            .chunk_by(|a, b| a.start < b.start)
            .map(|list| {
                let above = |r: &&BuiltRow| r.y + r.height <= r.clip.top();
                let below = |r: &&BuiltRow| r.y >= r.clip.bottom();
                (
                    list.iter().filter(above).count(),
                    list.iter().filter(below).count(),
                )
            })
            .collect::<Vec<_>>();
        assert!(
            hidden
                .iter()
                .all(|&(above, below)| above <= 1 && below <= 1),
            "{hidden:?} {built:?}"
        );
        for pair in built.windows(2) {
            // 同一页有两个列表时，行号在第二个列表处重新开始
            if pair[1].start <= pair[0].start {
                assert!(pair[0].y + pair[0].height <= pair[1].y);
                continue;
            }
            assert_eq!(pair[0].start + pair[0].cols, pair[1].start);
            assert!((pair[0].y + pair[0].height - pair[1].y).abs() < px(1.));
        }
        if pos == 0. {
            assert_eq!(start.start, 0);
        }
        if pos == 1. {
            assert!(last.start + last.cols >= count);
            assert!(
                last.y + last.height <= last.clip.bottom() + px(1.),
                "{last:?}"
            );
        }
        if pos == 0.5 {
            assert!(start.start > 0 || last.start < count - 1);
        }
    }
    if count >= 500 {
        use crate::theme::{FontScale, ThemePreference, UiScale};
        for (scale, font) in [
            (UiScale::Scale125, FontScale::Standard),
            (UiScale::Scale150, FontScale::Large),
            (UiScale::Scale100, FontScale::Standard),
        ] {
            window.update(|w, cx| {
                theme::apply_theme_settings(ThemePreference::Light, scale, font, Some(w), cx)
            });
            draw(window);
            let built = crate::views::viewport::record(|| {
                window.update(|w, cx| {
                    w.refresh();
                    w.draw(cx).clear(cx);
                })
            });
            assert!(
                !built.is_empty() && built.len() <= 20,
                "{scale:?} {built:?}"
            );
            assert!(built
                .iter()
                .any(|b| b.start > count / 3 && b.start < count * 2 / 3
                    || b.start < 16
                    || b.start > count - 16));
            if scale == UiScale::Scale150 {
                let mid = view.read_with(window, |v, _| v.current_scroll_y());
                view.update(window, |v, cx| {
                    v.set_scroll_y(f32::from(v.scroll_handle().max_offset().y));
                    cx.notify();
                });
                draw(window);
                let tail = crate::views::viewport::record(|| {
                    window.update(|w, cx| {
                        w.refresh();
                        w.draw(cx).clear(cx);
                    })
                });
                let last = tail.last().unwrap();
                assert!(last.start + last.cols >= count, "{last:?}");
                view.update(window, |v, cx| {
                    v.set_scroll_y(mid);
                    cx.notify();
                });
                draw(window);
            }
        }
    }
}

#[gpui::test]
fn view_shell_production_rows(cx: &mut TestAppContext) {
    use crate::views::{
        categories::CategoriesView, latest::LatestView, trends::TrendsView, ViewRoute,
    };
    use gpui::IntoElement;
    use yezi_core::trends::models::{TrendBoardResponse, TrendBoardStatus, TrendRepoItem};
    let (mut window, store, shell) = main_window(cx, ViewType::Latest);
    for count in [400, 1000] {
        let apps: Vec<_> = (0..count)
            .map(|i| make_summary(&format!("acme/app{i}"), &["windows"]))
            .collect();
        for route in [ViewRoute::Latest, ViewRoute::Categories, ViewRoute::Trends] {
            store.update(&mut window, |s, cx| {
                s.catalog.set_full_catalog_apps(apps.clone());
                s.navigate(route.view_type(), cx);
                cx.notify();
            });
            draw(&mut window);
            let list: gpui::AnyView = window.update(|window, cx| match route {
                ViewRoute::Latest => cx
                    .new(|cx| {
                        let mut v = LatestView::new(store.clone(), window, cx);
                        v.seed_rows(apps.clone());
                        v
                    })
                    .into(),
                ViewRoute::Categories => cx
                    .new(|cx| {
                        let mut v = CategoriesView::new(store.clone(), window, cx);
                        v.seed_rows(apps.iter().map(|a| a.core.id.clone()).collect());
                        v
                    })
                    .into(),
                _ => cx
                    .new(|cx| {
                        let mut v = TrendsView::new(store.clone(), cx);
                        v.set_test_response(
                            TrendBoardResponse {
                                growth_period: yezi_core::trends::models::GrowthPeriod::Week,
                                repos: apps
                                    .iter()
                                    .map(|a| TrendRepoItem {
                                        id: a.core.id.clone(),
                                        name: a.core.name.clone(),
                                        repo: a.core.name.clone(),
                                        owner: "acme".to_owned(),
                                        stars: 1000,
                                        stars_gained: Some(8),
                                        forks: None,
                                        description: None,
                                        url: None,
                                        language: None,
                                    })
                                    .collect(),
                                status: TrendBoardStatus::Ok,
                                error_kind: None,
                                stale: false,
                                cached_at: None,
                            },
                            cx,
                        );
                        v
                    })
                    .into(),
            });
            let page = list.clone();
            shell.update(&mut window, |s, cx| {
                s.register_view_route(route, move |_, _, _| list.clone().into_any_element());
                s.view_shell().update(cx, |_, cx| cx.notify());
            });
            eprintln!("S4 {route:?}");
            check_viewport(&mut window, &shell, count);
            let view = shell.read_with(&window, |s, _| s.view_shell().clone());
            let saved = view.read_with(&window, |s, _| s.current_scroll_y());
            store.update(&mut window, |s, cx| s.navigate(ViewType::Installed, cx));
            draw(&mut window);
            store.update(&mut window, |s, cx| s.navigate(route.view_type(), cx));
            draw(&mut window);
            // 分类按路由约定返回大厅。重入同一分类、最新入库重新收到分页结果后恢复偏移。
            match route {
                ViewRoute::Latest => {
                    page.downcast::<LatestView>()
                        .unwrap()
                        .update(&mut window, |v, cx| {
                            v.seed_rows(apps.clone());
                            cx.notify();
                        })
                }
                ViewRoute::Categories => {
                    page.downcast::<CategoriesView>()
                        .unwrap()
                        .update(&mut window, |v, cx| {
                            v.seed_rows(apps.iter().map(|a| a.core.id.clone()).collect());
                            cx.notify();
                        })
                }
                _ => {}
            }
            draw(&mut window);
            let returned = crate::views::viewport::record(|| {
                window.update(|w, cx| {
                    w.refresh();
                    w.draw(cx).clear(cx);
                })
            });
            assert!(!returned.is_empty() && returned.len() <= 20);
            assert!((view.read_with(&window, |s, _| s.current_scroll_y()) - saved).abs() <= 1.);
        }
    }
}

#[gpui::test]
fn mixed_search_expands_local_near_bottom_and_awaits_explicit_online_pull(cx: &mut TestAppContext) {
    use gpui::{point, ScrollDelta, ScrollEvent};
    let (mut window, store, shell) = main_window(cx, ViewType::Home);
    store.update(&mut window, |s, cx| {
        s.set_search_query("app", cx);
        let rows = |section: &str| {
            (0..60)
                .map(|i| make_summary(&format!("{section}/app{i}"), &["windows"]))
                .collect()
        };
        s.set_search_local_apps(rows("local"), cx);
        s.set_online_apps(rows("online"), cx);
        s.search.online_search_performed = true;
        s.search.online_query = "app".into();
        s.search.online_has_more = true;
        s.search.online_page = 1;
        for page in [2, 3] {
            s.search.list_cache.write(
                &SearchPageWrite {
                    query: "app",
                    page,
                    per_page: DEFAULT_ONLINE_PER_PAGE,
                    rows: &[make_summary(&format!("online/page{page}"), &["windows"])],
                    has_more: true,
                    has_private: false,
                    now_ms: crate::utils::time::now_epoch_ms(),
                },
                &mut s.enrich_cache,
            );
        }
    });
    draw(&mut window);
    let view = shell.read_with(&window, |s, _| s.view_shell().clone());
    let area = view.read_with(&window, |v, _| v.scroll_handle().bounds());
    let max_scroll =
        |w: &VisualTestContext| view.read_with(w, |v, _| v.scroll_handle().max_offset().y);
    let current_scroll = |w: &VisualTestContext| view.read_with(w, |v, _| v.current_scroll_y());
    let online_page = |w: &VisualTestContext| store.read_with(w, |s, _| s.search.online_page);
    let events = std::rc::Rc::new(std::cell::Cell::new(0));
    let _events = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(&store, move |_, event: &AppEvent, _| {
            if matches!(
                event,
                AppEvent::ViewNearBottom {
                    view: ViewType::Home
                }
            ) {
                events.set(events.get() + 1);
            }
        })
    });
    let scroll = |window: &mut VisualTestContext, position, delta| {
        window.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), delta)),
            ..Default::default()
        });
        draw(window);
    };
    let initial = max_scroll(&window);
    scroll(&mut window, area.center(), -initial);
    let expanded = max_scroll(&window);
    assert!(expanded > initial + px(900.));
    // 视口上方多建的一行按实测高度修正，偏移随之微调几像素
    assert!((current_scroll(&window) - f32::from(initial)).abs() <= 4.);
    assert_eq!(events.get(), 1);
    assert_eq!(online_page(&window), 1);

    // 虚拟行重新测量后最大偏移可能变化；先验证软件定位到底部不会发请求。
    for _ in 0..4 {
        let max = max_scroll(&window);
        view.update(&mut window, |v, cx| {
            v.set_scroll_y(f32::from(max));
            cx.notify();
        });
        draw(&mut window);
        if (current_scroll(&window) - f32::from(max_scroll(&window))).abs() <= 0.5 {
            break;
        }
    }
    assert!((current_scroll(&window) - f32::from(max_scroll(&window))).abs() <= 0.5);
    assert_eq!(events.get(), 1);
    assert_eq!(online_page(&window), 1);

    let boundary = window.debug_bounds("online-more").unwrap().center();
    assert!(area.contains(&boundary));
    scroll(&mut window, boundary, px(-24.));
    assert_eq!(online_page(&window), 2);
}

#[gpui::test]
fn regression_search_reentry_preserves_previous_route(cx: &mut TestAppContext) {
    let (mut window, store, shell) = main_window(cx, ViewType::Home);
    let view = shell.read_with(&window, |s, _| s.view_shell().clone());
    store.update(&mut window, |s, cx| {
        s.submit_catalog_search("first".into(), cx)
    });
    draw(&mut window);
    store.update(&mut window, |s, cx| s.navigate(ViewType::Installed, cx));
    draw(&mut window);
    view.update(&mut window, |v, cx| {
        v.set_scroll_y(120.);
        cx.notify();
    });
    draw(&mut window);
    assert_eq!(view.read_with(&window, |v, _| v.current_scroll_y()), 120.);
    store.update(&mut window, |s, cx| {
        s.submit_catalog_search("second".into(), cx)
    });
    draw(&mut window);
    assert_eq!(view.read_with(&window, |v, _| v.current_scroll_y()), 0.);
    store.update(&mut window, |s, cx| s.navigate(ViewType::Installed, cx));
    draw(&mut window);
    assert_eq!(view.read_with(&window, |v, _| v.current_scroll_y()), 120.);
}

#[gpui::test]
fn regression_starred_first_icon_after_expiry(cx: &mut TestAppContext) {
    let (mut window, store, _) = main_window(cx, ViewType::Settings);
    let icons = store.read_with(&window, |s, _| s.icon_store().unwrap());
    icons.update(&mut window, |s, _| s.set_starred_gate(Some(7)));
    store.update(&mut window, |s, cx| {
        s.handle_core_event(&CoreEvent::OAuthExpired, cx)
    });
    icons.update(&mut window, |s, _| {
        s.advance_starred_gate();
        s.set_starred_gate(None);
    });
    let deliver = |window: &mut VisualTestContext, generation| {
        store.update(window, |s, cx| {
            s.handle_core_event(
                &CoreEvent::IconReady(IconReadyPayload {
                    id: "private/repo".into(),
                    path: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../assets/brand/icons/32x32.png"),
                    url: String::new(),
                    level: 2,
                    via: "live".into(),
                    context: IconFetchCtx::Starred { gen: generation },
                }),
                cx,
            );
        })
    };
    deliver(&mut window, 7);
    deliver(&mut window, 8);
    assert!(icons.read_with(&window, |s, _| s.resolved_path("private/repo").is_none()));
    icons.update(&mut window, |s, _| s.set_starred_gate(Some(8)));
    deliver(&mut window, 8);
    assert!(icons.read_with(&window, |s, _| s.resolved_path("private/repo").is_some()));
}

/// 窗口宽 W、缩放 S 的布局，等于窗口宽 W/S、缩放 100% 的布局整体放大 S 倍。
#[gpui::test]
fn every_scale_is_the_same_layout_magnified(cx: &mut TestAppContext) {
    use crate::components::CardGrid;
    use crate::theme::UiScale;
    use crate::views::ViewRoute;
    use gpui::{div, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _};
    use yezi_core::config::CardSize;
    let (mut window, _, shell) = main_window(cx, ViewType::Home);
    shell.update(&mut window, |s, cx| {
        s.register_view_route(ViewRoute::Featured, |_, _, _| {
            let cells = |name: &'static str| {
                (0..4)
                    .map(|ix| {
                        div()
                            .debug_selector(move || format!("{name}-{ix}"))
                            .h(px(40.))
                            .w_full()
                            .into_any_element()
                    })
                    .collect()
            };
            div()
                .w_full()
                .child(CardGrid::new(
                    "s-compact",
                    cells("compact"),
                    CardSize::Compact,
                ))
                .child(CardGrid::new("s-wide", cells("wide"), CardSize::Wide))
                .into_any_element()
        });
        s.view_shell().update(cx, |_, cx| cx.notify());
    });
    // 依次是默认窗口、窄窗口，以及内容列达到最大宽度后居中的窗口
    for (standard, columns) in [(1280., [4, 2]), (1000., [2, 1]), (2400., [4, 2])] {
        let mut expected: Option<Vec<(f32, f32)>> = None;
        for scale in [
            UiScale::Scale100,
            UiScale::Scale110,
            UiScale::Scale125,
            UiScale::Scale150,
        ] {
            let zoom = scale.factor();
            window.update(|w, cx| theme::set_ui_scale(scale, Some(w), cx));
            window.simulate_resize(size(px(standard * zoom), px(860. * zoom)));
            for _ in 0..3 {
                draw(&mut window);
                window.run_until_parked();
            }
            let mut layout = Vec::new();
            for (names, columns) in [
                (
                    ["compact-0", "compact-1", "compact-2", "compact-3"],
                    columns[0],
                ),
                (["wide-0", "wide-1", "wide-2", "wide-3"], columns[1]),
            ] {
                let cells = names.map(|name| window.debug_bounds(name).unwrap());
                let row = cells.iter().filter(|c| c.top() == cells[0].top()).count();
                assert_eq!(row, columns, "{} {standard} at {zoom}", names[0]);
                layout.extend(
                    cells.map(|c| (f32::from(c.left()) / zoom, f32::from(c.right()) / zoom)),
                );
            }
            let expected = expected.get_or_insert_with(|| layout.clone());
            for (found, wanted) in layout.iter().zip(expected.iter()) {
                assert!(
                    (found.0 - wanted.0).abs() < 1. && (found.1 - wanted.1).abs() < 1.,
                    "{standard} at {zoom}: {layout:?} != {expected:?}"
                );
            }
        }
    }
}

/// 按住侧栏右边缘的手柄，拖到横坐标 `x` 后松手。
fn drag_sidebar(window: &mut VisualTestContext, x: f32) {
    use gpui::{point, Modifiers, MouseButton};
    let from = window
        .debug_bounds("sidebar-resize-handle")
        .unwrap()
        .center();
    window.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    draw(window);
    let to = point(px(x) + from.x - sidebar_edge(window), from.y);
    window.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    draw(window);
    window.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(window);
}

fn sidebar_edge(window: &mut VisualTestContext) -> gpui::Pixels {
    window
        .debug_bounds("sidebar-resize-handle")
        .unwrap()
        .right()
}

#[gpui::test]
fn sidebar_resizes_within_its_limits_at_every_scale(cx: &mut TestAppContext) {
    use crate::theme::UiScale;
    use gpui::{Modifiers, MouseButton, MouseDownEvent};
    let layout = &yezi_core::config::get_project_config().layout;
    let (mut window, _, shell) = main_window(cx, ViewType::Installed);
    for scale in [UiScale::Scale100, UiScale::Scale150] {
        let zoom = scale.factor();
        window.update(|w, cx| theme::set_ui_scale(scale, Some(w), cx));
        draw(&mut window);
        let check = |window: &mut VisualTestContext, width: f32| {
            // 折叠与复位有滑动动画，等它到位
            for _ in 0..60 {
                window
                    .executor()
                    .advance_clock(std::time::Duration::from_millis(16));
                draw(window);
            }
            assert_eq!(sidebar_edge(window), px(width * zoom), "{zoom}");
            let content = shell.read_with(window, |s, cx| {
                s.view_shell().read(cx).scroll_handle().bounds()
            });
            assert_eq!(content.left(), px(width * zoom), "{zoom}");
            assert_eq!(content.right(), px(1280.), "{zoom}");
        };
        check(&mut window, layout.sidebar_width);
        drag_sidebar(&mut window, 260. * zoom);
        check(&mut window, 260.);
        drag_sidebar(&mut window, 5000.);
        check(&mut window, layout.sidebar_max_width);
        drag_sidebar(&mut window, -50.);
        check(&mut window, layout.sidebar_min_width);

        // 折叠后没有手柄，展开恢复原来的宽度
        drag_sidebar(&mut window, 240. * zoom);
        for collapsed in [true, false] {
            let toggle = window.debug_bounds("sidebar-toggle").unwrap();
            window.simulate_click(toggle.center(), Modifiers::none());
            draw(&mut window);
            assert_eq!(
                window.debug_bounds("sidebar-resize-handle").is_none(),
                collapsed
            );
        }
        check(&mut window, 240.);

        let handle = window.debug_bounds("sidebar-resize-handle").unwrap();
        window.simulate_event(MouseDownEvent {
            position: handle.center(),
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
        window.simulate_mouse_up(handle.center(), MouseButton::Left, Modifiers::none());
        check(&mut window, layout.sidebar_width);
    }
}

/// 拖动中宽度立即跟手，不等动画；松手后指针移动不再影响宽度，方向键可以微调。
#[gpui::test]
fn sidebar_follows_the_pointer_until_release_and_takes_arrow_keys(cx: &mut TestAppContext) {
    use gpui::{point, Modifiers, MouseButton};
    let (mut window, _, _) = main_window(cx, ViewType::Installed);
    let start = window
        .debug_bounds("sidebar-resize-handle")
        .unwrap()
        .center();
    let at = |dx: f32| point(start.x + px(dx), start.y);
    window.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    draw(&mut window);
    for dx in [12., 35., -20.] {
        window.simulate_mouse_move(at(dx), MouseButton::Left, Modifiers::none());
        draw(&mut window);
        assert_eq!(sidebar_edge(&mut window), px(220. + dx));
    }
    window.simulate_mouse_up(at(-20.), MouseButton::Left, Modifiers::none());
    draw(&mut window);
    window.simulate_mouse_move(at(60.), None, Modifiers::none());
    draw(&mut window);
    assert_eq!(sidebar_edge(&mut window), px(200.));

    window.simulate_keystrokes("right right left");
    for _ in 0..60 {
        window
            .executor()
            .advance_clock(std::time::Duration::from_millis(16));
        draw(&mut window);
    }
    assert_eq!(sidebar_edge(&mut window), px(210.));
}

/// 最小窗口（1120 × 720）在各缩放比例下，列表行的名称与按钮都放得下，侧栏拉到最宽时也一样。
#[gpui::test]
fn list_rows_keep_name_and_buttons_at_the_smallest_window(cx: &mut TestAppContext) {
    use crate::components::AppCard;
    use crate::theme::UiScale;
    use crate::views::ViewRoute;
    use gpui::IntoElement;
    let (mut window, store, shell) = main_window(cx, ViewType::Home);
    let mut app = make_summary("acme/row", &["windows", "macos", "linux"]);
    app.core.name = "agent-browser".into();
    app.core.stars = 195_300;
    app.core.description = "A long description that never fits into one row ".repeat(8);
    let st_route = store.clone();
    shell.update(&mut window, |s, cx| {
        s.register_view_route(ViewRoute::Featured, move |_, _, cx| {
            AppCard::new("narrow-row", app.clone())
                .bind_app_store(st_route.clone(), cx)
                .trend_gain_text("本周 +13.5k")
                .into_any_element()
        });
        s.view_shell().update(cx, |_, cx| cx.notify());
    });
    let scales = [
        UiScale::Scale100,
        UiScale::Scale110,
        UiScale::Scale125,
        UiScale::Scale150,
    ];
    let widest = yezi_core::config::get_project_config()
        .layout
        .sidebar_max_width;
    for (scale, widen) in scales
        .into_iter()
        .flat_map(|scale| [(scale, false), (scale, true)])
    {
        let zoom = scale.factor();
        window.update(|w, cx| theme::set_ui_scale(scale, Some(w), cx));
        window.simulate_resize(size(px(1120.), px(720.)));
        draw(&mut window);
        let target = if widen { widest } else { 220. };
        drag_sidebar(&mut window, target * zoom);
        for _ in 0..3 {
            draw(&mut window);
            window.run_until_parked();
        }
        assert_eq!(sidebar_edge(&mut window), px(target * zoom));
        let row = window.debug_bounds("compact-row-acme/row").unwrap();
        let name = window.debug_bounds("compact-name-acme/row").unwrap();
        let actions = window.debug_bounds("compact-actions-acme/row").unwrap();
        assert!(
            actions.right() <= row.right(),
            "{zoom}: {actions:?} {row:?}"
        );
        assert!(
            name.size.width >= px(90. * zoom),
            "{zoom}: {name:?} {row:?}"
        );
    }
}

#[gpui::test]
fn regression_scaled_four_column_name(cx: &mut TestAppContext) {
    use crate::components::{AppCard, AppCardVariant, CardGrid};
    use crate::theme::{FontScale, ThemePreference, UiScale};
    use crate::views::ViewRoute;
    use gpui::IntoElement;
    use yezi_core::config::CardSize;
    let (mut window, store, shell) = main_window(cx, ViewType::Home);
    let apps: Vec<_> = (0..4)
        .map(|i| {
            let mut app = make_summary(&format!("acme/app{i}"), &["windows"]);
            app.core.name = format!("Long application name {i}");
            app
        })
        .collect();
    store.update(&mut window, |s, cx| {
        s.catalog.set_full_catalog_apps(apps.clone());
        cx.notify();
    });
    let st_route = store.clone();
    shell.update(&mut window, |s, cx| {
        s.register_view_route(ViewRoute::Featured, move |_, _, cx| {
            let cards = apps
                .iter()
                .enumerate()
                .map(|(ix, app)| {
                    AppCard::new(("reg-card", ix), app.clone())
                        .bind_app_store(st_route.clone(), cx)
                        .variant(AppCardVariant::FeaturedCard)
                        .into_any_element()
                })
                .collect();
            CardGrid::new("reg-featured-grid", cards, CardSize::Compact).into_any_element()
        });
        s.view_shell().update(cx, |_, cx| cx.notify());
    });
    window.update(|w, cx| {
        theme::apply_theme_settings(
            ThemePreference::Light,
            UiScale::Scale150,
            FontScale::Large,
            Some(w),
            cx,
        )
    });
    // 150% 缩放的默认窗口宽度，刚好放得下四张
    window.simulate_resize(size(px(1650.), px(860.)));
    draw(&mut window);
    let first = window.debug_bounds("featured-acme/app0").unwrap();
    let last = window.debug_bounds("featured-acme/app3").unwrap();
    assert_eq!(first.top(), last.top());
    let name = window.debug_bounds("featured-name-acme/app0").unwrap();
    assert!(name.size.width >= px(64.), "{name:?} {first:?}");
    let watch = window.debug_bounds("watch-acme/app0").unwrap();
    assert!(watch.top() >= name.bottom() || watch.left() >= name.right());
    assert!(watch.right() <= first.right());
    window.simulate_click(watch.center(), gpui::Modifiers::none());
    draw(&mut window);
    assert!(!shell.read_with(&window, |s, cx| s.has_open_modal(cx)));
    window.simulate_click(name.center(), gpui::Modifiers::none());
    draw(&mut window);
    assert!(shell.read_with(&window, |s, cx| {
        matches!(s.modal_stack(cx).last(), Some(OpenModal::AppDetail { app_id, .. }) if app_id == "acme/app0")
    }));
}

#[gpui::test]
fn view_shell_search_sections(cx: &mut TestAppContext) {
    use crate::views::{search::SearchResultsView, ViewRoute};
    use gpui::IntoElement;
    let (mut window, store, shell) = main_window(cx, ViewType::Home);
    for total in [400, 1000] {
        for (local, online) in [(total, 0), (0, total), (total / 2, total / 2)] {
            let rows = |n| {
                (0..n)
                    .map(|i| make_summary(&format!("search/app{i}"), &["windows"]))
                    .collect()
            };
            store.update(&mut window, |s, cx| {
                s.set_search_query("search", cx);
                s.set_search_local_apps(rows(local), cx);
                s.set_online_apps(rows(online), cx);
                s.search.online_search_performed = online > 0;
            });
            let list = window.update(|window, cx| {
                cx.new(|cx| {
                    let mut v = SearchResultsView::new(store.clone(), window, cx);
                    v.expand_for_test();
                    v
                })
            });
            shell.update(&mut window, |s, cx| {
                s.register_view_route(ViewRoute::HomeSearch, move |_, _, _| {
                    list.clone().into_any_element()
                });
                s.view_shell().update(cx, |_, cx| cx.notify());
            });
            check_viewport(&mut window, &shell, local.max(online));
            if local == 0 {
                store.update(&mut window, |s, cx| {
                    s.search.online_error = Some(yezi_core::FetchErrorKind::Network);
                    cx.notify();
                });
                let content = shell.read_with(&window, |s, _| s.view_shell().clone());
                content.update(&mut window, |v, cx| {
                    v.set_scroll_y(0.);
                    cx.notify();
                });
                draw(&mut window);
                assert!(window
                    .debug_bounds("online-retry")
                    .is_some_and(|b| b.bottom() <= px(860.)));
            }
            let view = shell.read_with(&window, |s, _| s.view_shell().clone());
            store.update(&mut window, |s, cx| {
                s.submit_catalog_search("other".into(), cx)
            });
            draw(&mut window);
            assert_eq!(view.read_with(&window, |s, _| s.current_scroll_y()), 0.);
            assert!(store.read_with(&window, |s, _| s.catalog.online_apps.is_empty()));
        }
    }
}

#[gpui::test]
fn view_shell_manage_rows(cx: &mut TestAppContext) {
    use crate::views::{
        installed::{manage_model::InstalledFilterTabId, InstalledView},
        ViewRoute,
    };
    use gpui::IntoElement;
    let (mut window, store, shell) = main_window(cx, ViewType::Installed);
    let list = window.update(|w, cx| cx.new(|cx| InstalledView::new(store.clone(), w, cx)));
    let route = list.clone();
    shell.update(&mut window, |s, cx| {
        s.register_view_route(ViewRoute::Installed, move |_, _, _| {
            route.clone().into_any_element()
        });
        s.view_shell().update(cx, |_, cx| cx.notify());
    });
    for count in [400, 1000] {
        store.update(&mut window, |s, cx| {
            s.library.update_rules.clear();
            s.catalog.set_full_catalog_apps(
                (0..count)
                    .map(|i| make_summary(&format!("acme/app{i}"), &["windows"]))
                    .collect(),
            );
            s.library.set_installed_apps(
                (0..count)
                    .map(|i| {
                        let mut app = make_installed(&format!("acme/app{i}"), "portable");
                        app.version_source = VersionSource::Manual;
                        app
                    })
                    .collect(),
            );
            for i in 0..count {
                s.handle_core_event(&progress(&format!("acme/app{i}"), 10), cx);
            }
            cx.notify();
        });
        for tab in [InstalledFilterTabId::All, InstalledFilterTabId::Downloads] {
            list.update(&mut window, |v, cx| v.set_active_tab(tab, cx));
            eprintln!("S4 {tab:?}");
            check_viewport(&mut window, &shell, count);
            if count == 1000 {
                use gpui::Modifiers;
                let view = shell.read_with(&window, |s, _| s.view_shell().clone());
                let click = |window: &mut VisualTestContext, id| {
                    let bounds = window
                        .debug_bounds(id)
                        .unwrap_or_else(|| panic!("missing {id}"));
                    window.simulate_click(bounds.center(), Modifiers::none());
                    draw(window);
                };
                let scroll = |window: &mut VisualTestContext, y| {
                    view.update(window, |v, cx| {
                        v.set_scroll_y(y);
                        cx.notify();
                    });
                    draw(window);
                };
                frame_trace::enable_for_test();
                if tab == InstalledFilterTabId::All {
                    let y = view.read_with(&window, |v, _| v.current_scroll_y());
                    let id = "acme/app500";
                    let mut update = make_update(id);
                    store.update(&mut window, |s, cx| {
                        s.handle_core_event(
                            &CoreEvent::UpdateItemFound(std::sync::Arc::new(update.clone())),
                            cx,
                        )
                    });
                    draw(&mut window);
                    let before = window.debug_bounds("installed-acme/app500").unwrap();
                    click(&mut window, "row-log-acme/app500");
                    let log = window.debug_bounds("installed-acme/app501").unwrap();
                    assert!(log.top() > before.bottom());
                    update.changelog = "line\n\n".repeat(40);
                    store.update(&mut window, |s, cx| {
                        s.handle_core_event(
                            &CoreEvent::UpdateItemFound(std::sync::Arc::new(update)),
                            cx,
                        )
                    });
                    draw(&mut window);
                    assert_eq!(
                        window.debug_bounds("installed-acme/app500").unwrap().top(),
                        before.top()
                    );
                    let clip_top = view.read_with(&window, |v, _| v.scroll_handle().bounds().top());
                    scroll(&mut window, y + f32::from(before.top() - clip_top) + 80.);
                    let inside = window.debug_bounds("installed-acme/app500").unwrap();
                    let inset = view.read_with(&window, |v, _| v.scroll_handle().bounds().top())
                        - inside.top();
                    assert!(inset > px(0.));
                    window.simulate_resize(size(px(1180.), px(860.)));
                    draw(&mut window);
                    assert_eq!(
                        window
                            .debug_bounds("installed-acme/app500")
                            .map(|b| b.top()),
                        Some(inside.top())
                    );
                    use crate::theme::{FontScale, ThemePreference, UiScale};
                    for (scale, font) in [
                        (UiScale::Scale150, FontScale::Large),
                        (UiScale::Scale100, FontScale::Standard),
                    ] {
                        window.update(|w, cx| {
                            theme::apply_theme_settings(
                                ThemePreference::Light,
                                scale,
                                font,
                                Some(w),
                                cx,
                            )
                        });
                        draw(&mut window);
                        let row = window.debug_bounds("installed-acme/app500").unwrap();
                        let clip = view.read_with(&window, |v, _| v.scroll_handle().bounds());
                        assert!(
                            (clip.top() - row.top() - inset).abs() <= px(1.),
                            "{scale:?} {row:?}"
                        );
                    }
                    window.simulate_resize(size(px(1280.), px(860.)));
                    scroll(&mut window, y);
                    click(&mut window, "row-log-acme/app500");
                    click(&mut window, "ver-edit-acme/app500");
                    window.simulate_keystrokes(crate::test_support::SELECT_ALL);
                    window.simulate_keystrokes("9");
                    draw(&mut window);
                    let editor = list.read_with(&window, |v, _| v.editor().unwrap());
                    assert_eq!(
                        editor.read_with(&window, |e, cx| e.draft(cx).to_string()),
                        "9"
                    );
                    list.update(&mut window, |v, cx| v.confirm_for_test("acme/app501", cx));
                    assert!(list.read_with(&window, |v, _| v.confirming() == Some("acme/app501")));
                    scroll(&mut window, 0.);
                    assert!(window.debug_bounds("inline-version").is_none());
                    cx.executor()
                        .advance_clock(std::time::Duration::from_secs(5));
                    scroll(&mut window, y);
                    assert!(list.read_with(&window, |v, _| v.confirming().is_none()));
                    assert_eq!(frame_trace::value("submit.version"), 0);
                    assert_eq!(
                        editor.read_with(&window, |e, cx| (
                            e.app_id().to_owned(),
                            e.draft(cx).to_string()
                        )),
                        (id.to_owned(), "9".to_owned())
                    );
                    click(&mut window, "inline-version");
                    window.simulate_keystrokes("enter");
                    draw(&mut window);
                    assert_eq!(frame_trace::value("submit.version"), 1);
                    click(&mut window, "ver-edit-acme/app500");
                    window.simulate_keystrokes(crate::test_support::SELECT_ALL);
                    window.simulate_keystrokes("8 escape");
                    draw(&mut window);
                    assert!(list.read_with(&window, |v, _| v.editor().is_none()));
                    assert_eq!(frame_trace::value("submit.version"), 1);
                    let first = crate::views::viewport::record(|| {
                        window.update(|w, cx| {
                            w.refresh();
                            w.draw(cx).clear(cx);
                        })
                    })[0];
                    list.update(&mut window, |v, cx| v.toggle_sort(cx));
                    draw(&mut window);
                    let sorted = crate::views::viewport::record(|| {
                        window.update(|w, cx| {
                            w.refresh();
                            w.draw(cx).clear(cx);
                        })
                    })[0];
                    assert!((sorted.y - first.y).abs() <= px(1.));
                    list.read_with(&window, |v, _| {
                        assert_eq!(
                            v.visible_id(sorted.start),
                            format!("acme/app{}", first.start)
                        )
                    });
                } else {
                    store.update(&mut window, |s, cx| {
                        s.handle_core_event(&progress("acme/app500", 20), cx)
                    });
                    draw(&mut window);
                    assert_eq!(frame_trace::value("derive.manage"), 0);
                    let dir = tempfile::tempdir().unwrap();
                    let (tokio, core) = make_test_core(dir.path());
                    window.update(|_, cx| YeziGlobal::init(cx, core.clone(), tokio));

                    // A displayed frame can outlive its cancellable transfer.
                    click(&mut window, "cancel-acme/app500");
                    store.read_with(&window, |s, _| {
                        assert!(!s.downloads.get("acme/app500").unwrap().is_cancelling);
                    });

                    let (_guard, cancellation) = core.state.downloads.register("acme/app500");
                    click(&mut window, "cancel-acme/app500");
                    assert!(*cancellation.borrow());
                    store.read_with(&window, |s, _| {
                        assert!(s.downloads.get("acme/app500").unwrap().is_cancelling);
                        assert!(!s.downloads.get("acme/app501").unwrap().is_cancelling);
                    });
                }
            }
        }
    }
}

#[gpui::test]
fn view_shell_favorites_grid(cx: &mut TestAppContext) {
    use crate::views::{
        favorites::{FavoritesTab, FavoritesView},
        ViewRoute,
    };
    use gpui::IntoElement;
    let (mut window, store, shell) = main_window(cx, ViewType::Favorites);
    let list = window.update(|w, cx| cx.new(|cx| FavoritesView::new(store.clone(), w, cx)));
    let route = list.clone();
    shell.update(&mut window, |s, cx| {
        s.register_view_route(ViewRoute::Favorites, move |_, _, _| {
            route.clone().into_any_element()
        });
        s.view_shell().update(cx, |_, cx| cx.notify());
    });
    let feed = list.read_with(&window, |v, _| v.feed());
    for count in [400, 1000] {
        let apps: Vec<_> = (0..count)
            .map(|i| make_summary(&format!("acme/app{i:04}"), &["windows"]))
            .collect();
        store.update(&mut window, |s, cx| {
            s.library.favorite_ids = apps.iter().map(|a| a.core.id.clone()).collect();
            s.library.watched_ids = s.library.favorite_ids.clone();
            s.catalog.set_full_catalog_apps(apps.clone());
            cx.notify();
        });
        feed.update(&mut window, |v, cx| {
            v.set_test_rows("user:tester", apps, false, cx)
        });
        for tab in [
            FavoritesTab::Local,
            FavoritesTab::Watched,
            FavoritesTab::Starred,
        ] {
            list.update(&mut window, |v, cx| v.set_tab(tab, cx));
            eprintln!("S4 {tab:?}");
            check_viewport(&mut window, &shell, count);
        }
    }
    list.update(&mut window, |v, cx| v.set_tab(FavoritesTab::Local, cx));
    store.update(&mut window, |s, cx| {
        s.library.favorite_ids.remove("acme/app0000");
        cx.notify();
    });
    draw(&mut window);
    for width in [799., 439., 800., 440.] {
        window.simulate_resize(size(px(width + 268.), px(860.)));
        draw(&mut window);
        let rows = crate::views::viewport::record(|| {
            window.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        });
        assert_eq!(rows[0].cols, 1, "width={width}");
        assert_eq!(rows[0].count, 999);
        assert!((460..520).contains(&rows[0].start), "{rows:?}");
    }
    check_viewport(&mut window, &shell, 999);
    let view = shell.read_with(&window, |s, _| s.view_shell().clone());
    view.update(&mut window, |v, cx| {
        v.set_scroll_y(0.);
        cx.notify();
    });
    draw(&mut window);
    let card = window.debug_bounds("compact-row-acme/app0001").unwrap();
    window.simulate_click(
        gpui::point(card.left() + px(24.), card.center().y),
        gpui::Modifiers::none(),
    );
    draw(&mut window);
    assert!(shell.read_with(&window,|s,cx|matches!(s.modal_stack(cx).last(),Some(OpenModal::AppDetail{app_id,..}) if app_id=="acme/app0001")));
    window.simulate_keystrokes("escape");
    list.update(&mut window, |v, cx| v.set_tab(FavoritesTab::Watched, cx));
    store.update(&mut window, |s, cx| {
        s.library.push_watch_notification(WatchUpdatedPayload {
            app_id: "acme/app0002".into(),
            version: "v2".into(),
        });
        cx.notify();
    });
    draw(&mut window);
    let with_notice = window
        .debug_bounds("compact-row-acme/app0001")
        .unwrap()
        .top();
    store.update(&mut window, |s, cx| {
        s.library.watch_notifications.clear();
        cx.notify();
    });
    draw(&mut window);
    assert!(
        window
            .debug_bounds("compact-row-acme/app0001")
            .unwrap()
            .top()
            < with_notice
    );
    let key = crate::stores::self_query_key("Alice");
    feed.update(&mut window, |v, cx| {
        v.set_test_rows(
            key,
            vec![make_summary("private/repo", &["windows"])],
            true,
            cx,
        )
    });
    list.update(&mut window, |v, cx| v.set_tab(FavoritesTab::Starred, cx));
    store.update(&mut window, |s, cx| {
        s.handle_core_event(&CoreEvent::OAuthExpired, cx)
    });
    draw(&mut window);
    assert!(feed.read_with(&window, |v, _| v.rows().is_empty()));
    assert!(window.debug_bounds("compact-row-private/repo").is_none());
}

#[gpui::test]
fn s5_scaled_controls(cx: &mut TestAppContext) {
    use crate::components::CountBadge;
    use crate::theme::{FontScale, ThemePreference, UiScale};
    use gpui::{Focusable as _, IntoElement, Modifiers, ParentElement as _};
    let (mut window, store, shell) = main_window(cx, ViewType::Home);
    shell.update(&mut window, |s, cx| {
        s.register_view_route(crate::views::ViewRoute::Featured, |_, _, _| {
            gpui_component::h_flex()
                .child(CountBadge::new(0))
                .child(CountBadge::new(999))
                .child(CountBadge::new(1000))
                .into_any_element()
        });
        s.view_shell().update(cx, |_, cx| cx.notify());
    });
    for (ui, font, width) in [
        (UiScale::Scale100, FontScale::Standard, 1280.),
        (UiScale::Scale125, FontScale::Standard, 1120.),
        (UiScale::Scale150, FontScale::Large, 925.),
    ] {
        window.simulate_resize(size(px(width), px(860.)));
        for (locale, mode) in [
            (Locale::ZhCn, ThemePreference::Light),
            (Locale::EnUs, ThemePreference::Dark),
        ] {
            let dpi = window.update(|w, cx| {
                Locale::set(cx, locale);
                theme::apply_theme_settings(mode, ui, font, Some(w), cx);
                w.scale_factor()
            });
            draw(&mut window);
            let badge = window.debug_bounds("badge-1000").unwrap();
            let search = window.debug_bounds("titlebar-search-box").unwrap();
            let lang = window.debug_bounds("titlebar-lang-toggle").unwrap();
            let toggle = window.debug_bounds("sidebar-toggle").unwrap();
            assert!(search.size.width >= px(200.), "{search:?}");
            assert!(
                toggle.right() < search.left()
                    && search.right() <= lang.left()
                    && lang.right() <= px(width)
            );
            assert!(badge.size.width > window.debug_bounds("badge-999").unwrap().size.width);
            assert!(window.debug_bounds("badge-0").unwrap().size.width >= badge.size.height);
            assert!((badge.size.height - px(18. * ui.factor() * font.factor())).abs() <= px(1.));
            window.simulate_click(search.center(), Modifiers::none());
            draw(&mut window);
            window.update(|w, cx| {
                let input = shell.read(cx).titlebar().read(cx).search_input();
                assert!(input.read(cx).focus_handle(cx).is_focused(w));
            });
            window.simulate_keystrokes("escape");
            store.update(&mut window, |s, cx| {
                s.open_modal(
                    OpenModal::ShareBadge {
                        app_id: "acme/app3".into(),
                    },
                    cx,
                )
            });
            draw(&mut window);
            let button = window.debug_bounds("share-done").unwrap();
            eprintln!("S5 {ui:?} {font:?} {locale:?} dpi={dpi} badge={badge:?} search={search:?} done={button:?}");
            assert!(button.bottom() <= px(860.) && button.right() <= px(width));
            window.simulate_click(button.center(), Modifiers::none());
            draw(&mut window);
            let collapsed = shell.read_with(&window, |s, cx| {
                assert!(!s.has_open_modal(cx));
                s.sidebar().read(cx).is_collapsed()
            });
            window.simulate_click(toggle.center(), Modifiers::none());
            draw(&mut window);
            assert_ne!(
                collapsed,
                shell.read_with(&window, |s, cx| s.sidebar().read(cx).is_collapsed())
            );
        }
    }
}
