//! Windows native window tests. Use a separate test process so that native GPUI owns the event loop.
use super::MainShellView;
use crate::{
    assets::YeziAssets,
    components::AppRowList,
    frame_trace,
    i18n::Locale,
    stores::AppStore,
    theme,
    views::{
        content_gutter, favorites::uncataloged_join::make_favorite_placeholder_summary, ViewRoute,
        ViewRouter, ViewShell,
    },
    window,
};
use gpui::{
    div, point, px, size, AppContext as _, AsyncApp, Entity, IntoElement as _, ParentElement as _,
    Styled as _, UniformListScrollHandle, WindowHandle,
};
use gpui_component::Root;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const PHASE: Duration = Duration::from_secs(30);

#[test]
#[ignore = "native 1280×860 S4 benchmark, run alone"]
fn s4_scroll_and_idle() {
    let phases = on_private_desktop(run_benchmark);
    assert_eq!(phases, 12);
}

fn native_shell(cx: &mut gpui::App) -> gpui::Task<gpui::Result<WindowHandle<Root>>> {
    window::init_components(cx);
    Locale::init(cx, Locale::EnUs);
    theme::init(cx);
    let store = AppStore::init(cx);
    let mut options = window::build_main_window_options(1280., 860., cx);
    options.focus = false;
    options.inactive_frame_interval = None;
    let handle = cx.open_window(options, |window, cx| {
        let shell = cx.new(|cx| MainShellView::with_router(store, ViewRouter::new(), window, cx));
        cx.new(|cx| Root::new(shell, window, cx))
    });
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    handle
}

fn on_private_desktop<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
    use std::ptr::null;
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, SetThreadDesktop, DESKTOP_CREATEMENU, DESKTOP_CREATEWINDOW,
        DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS,
    };

    // Create and use the test desktop on a dedicated worker.
    // We never switch the interactive desktop.
    let (desktop, result) = std::thread::spawn(move || {
        let name: Vec<_> = format!("yezi-window-{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let access =
            DESKTOP_CREATEWINDOW | DESKTOP_CREATEMENU | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS;
        // SAFETY: the name is NUL terminated and the desktop stays open until the worker exits.
        let desktop =
            unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, access, null()) } as usize;
        assert_ne!(desktop, 0, "{}", std::io::Error::last_os_error());
        assert_ne!(
            unsafe { SetThreadDesktop(desktop as _) },
            0,
            "{}",
            std::io::Error::last_os_error()
        );
        (desktop, run())
    })
    .join()
    .unwrap();
    // Native worker threads can keep the desktop in use until this standalone
    // test process exits, when Windows closes the remaining handles.
    if unsafe { CloseDesktop(desktop as _) } == 0 {
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(windows_sys::Win32::Foundation::ERROR_BUSY as i32)
        );
    }
    result
}

#[test]
#[ignore = "native Windows maximize/restore on a private desktop, run alone"]
fn native_maximize_and_restore() {
    on_private_desktop(|| {
        use std::ptr::null;
        frame_trace::enable_for_test();
        let done = Rc::new(Cell::new(false));
        let finished = done.clone();
        gpui_platform::application()
            .with_assets(YeziAssets)
            .run(move |cx| {
                let opening = native_shell(cx);
                cx.spawn(async move |cx| {
                    let handle = opening.await.unwrap();
                    let initial = check_titlebar(handle, false, cx).await;
                    frame_trace::reset();
                    handle
                        .update(cx, |_, window, _| window.zoom_window())
                        .unwrap();
                    let maximized = check_titlebar(handle, true, cx).await;
                    assert_ne!(initial, maximized);

                    // GPUI's Windows zoom() only maximizes. Its native Max button restores with SW_NORMAL.
                    use windows_sys::Win32::UI::WindowsAndMessaging::{
                        FindWindowW, GetWindowThreadProcessId, ShowWindowAsync, SW_NORMAL,
                    };
                    let title = format!("YeZi test {}", std::process::id());
                    handle
                        .update(cx, |_, window, _| window.set_window_title(&title))
                        .unwrap();
                    let title: Vec<_> = title.encode_utf16().chain([0]).collect();
                    let mut pid = 0;
                    // SAFETY: NUL-terminated title, own desktop and process, window remains open.
                    let hwnd = unsafe { FindWindowW(null(), title.as_ptr()) };
                    assert!(!hwnd.is_null());
                    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
                    assert_eq!(pid, std::process::id());
                    frame_trace::reset();
                    assert_ne!(unsafe { ShowWindowAsync(hwnd, SW_NORMAL) }, 0);
                    assert_eq!(check_titlebar(handle, false, cx).await, initial);
                    finished.set(true);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        assert!(done.get());
    });
}

async fn check_titlebar(
    handle: WindowHandle<Root>,
    maximized: bool,
    cx: &mut AsyncApp,
) -> gpui::Size<gpui::Pixels> {
    use gpui::WindowControlArea::{Close, Drag, Max, Min};
    let glyph = if maximized {
        "glyph.restore"
    } else {
        "glyph.maximize"
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = handle
            .update(cx, |root, window, cx| {
                let viewport = window.viewport_size();
                if window.is_maximized() != maximized
                    || window.bounds().size != viewport
                    || frame_trace::value(glyph) == 0
                    || frame_trace::value("paint.window_controls") == 0
                {
                    return None;
                }
                let shell = root.view().clone().downcast::<MainShellView>().unwrap();
                let hit = |x| {
                    shell
                        .read(cx)
                        .window_control_at(point(x, px(20.)), window, cx)
                };
                assert_eq!(hit(px(160.)), Some(Drag));
                // 搜索框左沿跟随居中的内容列，最大化后右移。
                let sidebar_width = shell.read(cx).sidebar().read(cx).width();
                let content_width = viewport.width - sidebar_width;
                let search_left = sidebar_width + content_gutter(viewport.width, content_width, 1.);
                assert_eq!(hit(search_left + px(100.)), None, "search box");
                assert_eq!(hit(viewport.width - px(92.)), Some(Min));
                assert_eq!(hit(viewport.width - px(59.)), Some(Max));
                assert_eq!(hit(viewport.width - px(26.)), Some(Close));
                assert!(frame_trace::value("render.titlebar") > 0);
                println!(
                    "maximized={maximized} viewport={viewport:?} {glyph} {}",
                    frame_trace::report()
                );
                Some(viewport)
            })
            .unwrap();
        if let Some(viewport) = ready {
            return viewport;
        }
        assert!(
            Instant::now() < deadline,
            "{glyph} {}",
            frame_trace::report()
        );
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
}

fn run_benchmark() -> usize {
    frame_trace::init();
    let phases = Rc::new(Cell::new(0));
    let completed = phases.clone();
    gpui_platform::application()
        .with_assets(YeziAssets)
        .run(move |cx| {
            let opening = native_shell(cx);
            cx.spawn(async move |cx| {
                let handle = opening.await.unwrap();
                for rows in [400, 1000] {
                    let (view, scroll) = mount_list(handle, rows, cx);
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let range = scroll.0.borrow().base_handle.max_offset().y;
                    assert!(range > px(0.));
                    for round in 1..=3 {
                        for fraction in [0., 0.5, 1., 0.] {
                            set_position(&view, &scroll, fraction, cx);
                            cx.background_executor()
                                .timer(Duration::from_millis(250))
                                .await;
                            assert!(
                                (scroll.0.borrow().base_handle.offset().y + range * fraction).abs()
                                    <= px(1.)
                            );
                        }
                        assert_s4_window(handle, cx);
                        println!("S4 rows={rows} round={round} viewport=1280x860");
                        frame_trace::reset();
                        let inputs = sweep(&view, &scroll, cx).await;
                        assert_eq!(scroll.is_scrolled_to_end(), Some(true));
                        assert_s4_window(handle, cx);
                        if frame_trace::enabled() {
                            assert!(
                                frame_trace::value("build.row") > 0,
                                "S4 rows={rows} round={round}: no scrolling rows drawn"
                            );
                        }
                        println!(
                            "S4 rows={rows} round={round} scroll inputs={inputs} {}",
                            frame_trace::report()
                        );
                        completed.set(completed.get() + 1);

                        frame_trace::reset();
                        cx.background_executor().timer(PHASE).await;
                        assert_s4_window(handle, cx);
                        println!(
                            "S4 rows={rows} round={round} idle inputs=0 {}",
                            frame_trace::report()
                        );
                        completed.set(completed.get() + 1);
                    }
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    phases.get()
}

fn assert_s4_window(handle: WindowHandle<Root>, cx: &mut AsyncApp) {
    handle
        .update(cx, |root, window, cx| {
            assert_eq!(window.viewport_size(), size(px(1280.), px(860.)));
            let shell = root.view().clone().downcast::<MainShellView>().unwrap();
            let store = shell.read(cx).app_store().read(cx);
            assert_eq!(ViewRoute::from_store(store), ViewRoute::Featured);
            assert!(!store.navigation.has_open_modal());
        })
        .unwrap();
}

fn mount_list(
    handle: WindowHandle<Root>,
    rows: usize,
    cx: &mut AsyncApp,
) -> (Entity<ViewShell>, UniformListScrollHandle) {
    let apps = Rc::new(
        (0..rows)
            .map(|i| {
                let mut app = make_favorite_placeholder_summary(&format!("fixture/item-{i}"), true);
                app.core.platforms = vec!["windows".into()];
                app
            })
            .collect::<Vec<_>>(),
    );
    let scroll = UniformListScrollHandle::new();
    let list_scroll = scroll.clone();
    let view = handle
        .update(cx, |root, _, cx| {
            let shell = root.view().clone().downcast::<MainShellView>().unwrap();
            shell.update(cx, |shell, cx| {
                shell.app_store().update(cx, |store, _| {
                    store.catalog.set_full_catalog_apps(apps.as_ref().clone())
                });
                shell.register_view_route(ViewRoute::Featured, move |store, _, _| {
                    div()
                        .w_full()
                        .h(px(740.))
                        .child(
                            AppRowList::from_apps("s4", apps.clone(), Some(store.clone()))
                                .scroll_handle(list_scroll.clone()),
                        )
                        .into_any_element()
                });
                let view = shell.view_shell().clone();
                view.update(cx, |_, cx| cx.notify());
                view
            })
        })
        .unwrap();
    (view, scroll)
}

fn set_position(
    view: &Entity<ViewShell>,
    scroll: &UniformListScrollHandle,
    fraction: f32,
    cx: &mut AsyncApp,
) {
    let list = scroll.0.borrow();
    list.base_handle
        .set_offset(point(px(0.), -list.base_handle.max_offset().y * fraction));
    view.update(cx, |_, cx| cx.notify());
}

// Follow a fixed 60 Hz timeline. Skip missed ticks instead of queueing a burst of input.
async fn sweep(
    view: &Entity<ViewShell>,
    scroll: &UniformListScrollHandle,
    cx: &mut AsyncApp,
) -> usize {
    let start = Instant::now();
    let mut inputs = 0;
    let mut tick = 0;
    while tick < 1800 {
        set_position(view, scroll, (tick as f32 / 1785.).min(1.), cx);
        inputs += 1;
        let elapsed = start.elapsed();
        tick = (tick + 1).max((elapsed.as_secs_f64() * 60.) as u32 + 1);
        let deadline = Duration::from_secs_f64(tick as f64 / 60.).min(PHASE);
        cx.background_executor()
            .timer(deadline.saturating_sub(elapsed))
            .await;
    }
    inputs
}
