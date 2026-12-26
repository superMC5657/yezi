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
    div, point, px, size, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Render, Styled as _, UniformListScrollHandle,
    Window, WindowHandle,
};
use gpui_component::Root;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const PHASE: Duration = Duration::from_secs(30);
const TEST_WIDTH: f64 = 1280.;
const TEST_HEIGHT: f64 = 860.;

fn test_viewport() -> gpui::Size<gpui::Pixels> {
    size(px(TEST_WIDTH as f32), px(TEST_HEIGHT as f32))
}

#[test]
#[ignore = "native 1280×860 S4 benchmark, run alone"]
fn s4_scroll_and_idle() {
    let phases = on_private_desktop(run_benchmark);
    assert_eq!(phases, 12);
}

fn native_shell(
    cx: &mut gpui::App,
    min_size: Option<gpui::Size<gpui::Pixels>>,
) -> gpui::Task<gpui::Result<WindowHandle<Root>>> {
    window::init_components(cx);
    Locale::init(cx, Locale::EnUs);
    theme::init(cx);
    let store = AppStore::init(cx);
    let mut options = window::build_main_window_options(TEST_WIDTH, TEST_HEIGHT, cx);
    options.focus = false;
    // A small test desktop clamps initial and requested sizes to its work area.
    // Only the fixed-size S4 runs require a minimum matching the measured viewport.
    options.window_min_size = min_size.or(options.window_min_size);
    options.inactive_frame_interval = None;
    let handle = cx.open_window(options, |window, cx| {
        let shell = cx.new(|cx| MainShellView::with_router(store, ViewRouter::new(), window, cx));
        cx.new(|cx| Root::new(shell, window, cx))
    });
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    handle
}

pub(crate) fn on_private_desktop<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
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
        frame_trace::enable_for_test();
        let done = Rc::new(Cell::new(false));
        let finished = done.clone();
        gpui_platform::application()
            .with_assets(YeziAssets)
            .run(move |cx| {
                let opening = native_shell(cx, None);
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
                    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_NORMAL};
                    let hwnd = native_handle(handle.into(), cx) as _;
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

/// The window's HWND, as an integer so that other threads can post to it.
fn native_handle(window: gpui::AnyWindowHandle, cx: &mut AsyncApp) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let title = format!("YeZi test {}", std::process::id());
    window
        .update(cx, |_, window, _| window.set_window_title(&title))
        .unwrap();
    let title: Vec<_> = title.encode_utf16().chain([0]).collect();
    let mut pid = 0;
    // SAFETY: NUL-terminated title, own desktop and process, window remains open.
    let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    assert!(!hwnd.is_null());
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    assert_eq!(pid, std::process::id());
    hwnd as isize
}

/// Content that consumes every press, like the scrollbar under the right edge does.
struct PressSink(Arc<AtomicUsize>);

impl Render for PressSink {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let presses = self.0.clone();
        div()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                presses.fetch_add(1, Ordering::SeqCst);
                cx.stop_propagation();
            })
    }
}

#[test]
#[ignore = "native Windows edge resizing on a private desktop, run alone"]
fn native_edges_resize_over_content_that_consumes_presses() {
    use windows_sys::Win32::System::{
        StationsAndDesktops::{GetThreadDesktop, SetThreadDesktop},
        Threading::GetCurrentThreadId,
    };

    on_private_desktop(|| {
        let done = Rc::new(Cell::new(false));
        let finished = done.clone();
        gpui_platform::application().run(move |cx| {
            let presses = Arc::new(AtomicUsize::new(0));
            let sink = PressSink(presses.clone());
            let mut options = window::build_main_window_options(TEST_WIDTH, TEST_HEIGHT, cx);
            options.focus = false;
            let opening = cx.open_window(options, |_, cx| cx.new(|_| sink));
            cx.spawn(async move |cx| {
                let handle = opening.await.unwrap();
                let hwnd = native_handle(handle.into(), cx);
                // The sizing loop blocks this thread, so another one on the same desktop drives it.
                // SAFETY: the desktop outlives both threads, and the new one has no windows yet.
                let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) } as isize;
                let driver = std::thread::spawn(move || {
                    assert_ne!(unsafe { SetThreadDesktop(desktop as _) }, 0);
                    press_edges(hwnd, &presses);
                });
                while !driver.is_finished() {
                    cx.background_executor()
                        .timer(Duration::from_millis(25))
                        .await;
                }
                driver.join().unwrap();
                finished.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        assert!(done.get());
    });
}

fn press_edges(hwnd: isize, presses: &AtomicUsize) {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            GetGUIThreadInfo, GetWindowRect, GetWindowThreadProcessId, PostMessageW, SendMessageW,
            GUITHREADINFO, GUI_INMOVESIZE, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT,
            HTTOP, HTTOPLEFT, HTTOPRIGHT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_NCHITTEST,
            WM_NCLBUTTONDOWN,
        },
    };
    const ESCAPE: usize = 0x1b;

    fn wait_until(ready: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !ready() {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }
    let at = |x: i32, y: i32| ((y as u16 as isize) << 16) | x as u16 as isize;
    // SAFETY: the window stays open until this function returns, and only plain values are posted.
    let post = |message, wparam, lparam| unsafe {
        assert_ne!(PostMessageW(hwnd as _, message, wparam, lparam), 0);
    };
    let is_resizing = || unsafe {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..std::mem::zeroed()
        };
        let thread = GetWindowThreadProcessId(hwnd as _, std::ptr::null_mut());
        assert_ne!(GetGUIThreadInfo(thread, &mut info), 0);
        info.flags & GUI_INMOVESIZE != 0
    };

    // A press inside the window reaches the content.
    let consumed = wait_until(|| {
        post(WM_LBUTTONDOWN, 1, at(400, 400));
        post(WM_LBUTTONUP, 0, at(400, 400));
        std::thread::sleep(Duration::from_millis(20));
        presses.load(Ordering::SeqCst) > 0
    });
    assert!(consumed, "the content never got a press");
    // Messages are handled in order: this one returns after the presses above.
    unsafe { SendMessageW(hwnd as _, WM_NCHITTEST, 0, 0) };
    presses.store(0, Ordering::SeqCst);

    // SAFETY: a plain value for the system to fill in.
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    assert_ne!(unsafe { GetWindowRect(hwnd as _, &mut rect) }, 0);
    let (left, top) = (rect.left, rect.top);
    let (right, bottom) = (rect.right - 1, rect.bottom - 1);
    let (x, y) = ((left + right) / 2, (top + bottom) / 2);
    let mut stuck = Vec::new();
    for (name, edge, point) in [
        ("left", HTLEFT, at(left, y)),
        ("right", HTRIGHT, at(right, y)),
        ("top", HTTOP, at(x, top)),
        ("bottom", HTBOTTOM, at(x, bottom)),
        ("top left", HTTOPLEFT, at(left, top)),
        ("top right", HTTOPRIGHT, at(right, top)),
        ("bottom left", HTBOTTOMLEFT, at(left, bottom)),
        ("bottom right", HTBOTTOMRIGHT, at(right, bottom)),
    ] {
        let hit = unsafe { SendMessageW(hwnd as _, WM_NCHITTEST, 0, point) };
        assert_eq!(hit, edge as isize, "{name}");
        post(WM_NCLBUTTONDOWN, edge as usize, point);
        if !wait_until(is_resizing) {
            stuck.push(name);
            continue;
        }
        post(WM_KEYDOWN, ESCAPE, 1);
        assert!(wait_until(|| !is_resizing()), "{name} never stops resizing");
    }
    assert_eq!(stuck, [""; 0], "edges that do not resize the window");
    assert_eq!(
        presses.load(Ordering::SeqCst),
        0,
        "content got edge presses"
    );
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
            let opening = native_shell(cx, Some(test_viewport()));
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
                        println!(
                            "S4 rows={rows} round={round} viewport={TEST_WIDTH}x{TEST_HEIGHT}"
                        );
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
            assert_eq!(window.viewport_size(), test_viewport());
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
