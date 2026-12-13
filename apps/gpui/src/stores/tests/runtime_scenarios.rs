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
                assert!(cache.insert_cached(IMAGE, image));
                cx.notify();
            });
    });
    draw(&mut window);

    report("S3.image");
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
