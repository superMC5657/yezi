//! Real GPUI/Direct3D window on an isolated desktop, driven by scripts/test-windows-readme.py.
use super::*;
use crate::{
    assets::YeziAssets,
    frame_trace,
    shell::scroll_benchmark::on_private_desktop,
    theme::{self, ThemePreference},
    window,
};
use gpui::{
    AppContext as _, Bounds, ClipboardEntry, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, ScrollDelta, ScrollEvent,
};
use gpui_component::Root;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    time::{Duration, Instant},
};

thread_local! {
    static DISPLAYED: Cell<Option<usize>> = const {Cell::new(None)};
    static BUTTONS: RefCell<Vec<Bounds<Pixels>>> = const {RefCell::new(Vec::new())};
}

struct SmokeRoot(Entity<AppDetailModal>);

impl Render for SmokeRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(self.0.clone())
            .child(gpui::canvas(|_, _, _| (), |_, _, _, _| frame_trace::draw()).absolute())
    }
}

pub(super) fn toolbar(bounds: Vec<Bounds<Pixels>>, visible: Option<usize>) {
    DISPLAYED.set(visible);
    BUTTONS.replace(bounds);
}

fn press(window: &mut Window, cx: &mut App, from: Point<Pixels>, to: Point<Pixels>) {
    let button = MouseButton::Left;
    window.simulate_mouse_move(from, cx);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position: from,
            button,
            click_count: 1,
            modifiers: Default::default(),
            first_mouse: false,
        }),
        cx,
    );
    if to != from {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(button),
                modifiers: Default::default(),
            }),
            cx,
        );
    }
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position: to,
            button,
            click_count: 1,
            modifiers: Default::default(),
        }),
        cx,
    );
}

fn wheel(window: &mut Window, cx: &mut App, position: Point<Pixels>, y: f32) {
    window.simulate_mouse_move(position, cx);
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(y))),
            ..Default::default()
        }),
        cx,
    );
}

fn phase(name: &str) {
    println!("PHASE {name} {}", frame_trace::report());
    frame_trace::reset();
}

#[test]
#[ignore = "standalone Windows desktop, uses the clipboard and generated fixture"]
fn native_readme() {
    on_private_desktop(|| {
        frame_trace::enable_for_test();
        let done = Rc::new(Cell::new(false));
        let finished = done.clone();
        gpui_platform::application()
            .with_assets(YeziAssets)
            .run(move |cx| {
                window::init_components(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                let cache = cx.new(|_| AssetImageCache::new());
                AssetImageCache::install_global(cx, cache.clone());
                let mut opts = window::build_main_window_options(1280., 860., cx);
                opts.focus = false;
                opts.inactive_frame_interval = None;
                let modal =
                    cx.new(|cx| AppDetailModal::new(store, "fixture/tool".into(), false, cx));
                let root = cx.new(|_| SmokeRoot(modal.clone()));
                let opening = cx.open_window(opts, move |window, cx| {
                    cx.new(|cx| Root::new(root, window, cx))
                });
                cx.spawn(async move |cx| {
                    let handle = opening.await.unwrap();
                    let dir = PathBuf::from(std::env::var_os("YEZI_README_FIXTURE").unwrap());
                    let wait = |cx: &AsyncApp, ms| {
                        cx.background_executor().timer(Duration::from_millis(ms))
                    };
                    let click = |i: usize, cx: &mut AsyncApp| {
                        let at = BUTTONS.with_borrow(|b| b[i].center());
                        handle.update(cx, |_, w, cx| press(w, cx, at, at)).unwrap();
                    };
                    let set_theme = |pref, cx: &mut AsyncApp| {
                        handle
                            .update(cx, |_, w, cx| {
                                theme::set_theme_preference(pref, Some(w), cx)
                            })
                            .unwrap()
                    };
                    set_theme(ThemePreference::Light, cx);
                    wait(cx, 500).await;
                    phase("base");
                    let start = Instant::now();
                    let md = std::fs::read_to_string(dir.join("README.md")).unwrap();
                    modal.update(cx, |m, cx| {
                        m.readme = md.into();
                        cx.notify()
                    });
                    let ready = |name: &str, cx: &mut AsyncApp| {
                        modal.read_with(cx, |m, _| {
                            m.readme_nav.as_ref().is_some_and(|nav| {
                                nav.index.pictures.len() == 132
                                    && nav.index.pictures[0].ends_with(name)
                            })
                        })
                    };
                    for _ in 0..150 {
                        if ready("/0.png", cx) {
                            break;
                        }
                        wait(cx, 50).await;
                    }
                    assert!(ready("/0.png", cx), "missing initial document");
                    wait(cx, 100).await;
                    cache.update(cx, |c, cx| {
                        for i in 0..133 {
                            c.publish_cached(
                                &format!("https://fixture.invalid/{i}.png"),
                                dir.join(format!("{i}.png")),
                                cx,
                            )
                        }
                    });
                    for _ in 0..200 {
                        if frame_trace::value("image.resolved") >= 132 {
                            break;
                        }
                        wait(cx, 50).await;
                    }
                    assert!(frame_trace::value("image.resolved") >= 132);
                    wait(cx, 350).await;
                    let scroll = modal.read_with(cx, |m, _| m.scroll_handle.clone());
                    println!(
                        "ready_ms={} height={:?} cached={}",
                        start.elapsed().as_millis(),
                        scroll.max_offset().y,
                        cache.read_with(cx, |c, _| c.len())
                    );
                    assert!(scroll.max_offset().y > px(15000.));
                    phase("loaded");
                    for _ in 0..64 {
                        handle
                            .update(cx, |_, w, cx| wheel(w, cx, scroll.bounds().center(), -265.))
                            .unwrap();
                        wait(cx, 10).await;
                    }
                    println!("wheel y={:?}", scroll.offset().y);
                    assert!(scroll.offset().y < px(-1000.));
                    phase("scrolled");
                    wait(cx, 150).await;
                    let mut positions = Vec::new();
                    for id in ["chapter-38", "chapter-2", "gallery"] {
                        modal.update(cx, |m, cx| m.open_readme_link(id, cx));
                        wait(cx, 320).await;
                        positions.push(-scroll.offset().y);
                    }
                    println!("jumps {positions:?}");
                    assert!(positions[1] < positions[0] && positions[2] > positions[0]);
                    assert!(positions[1] > px(500.) && positions[0] > px(14000.));
                    phase("jumped");
                    modal.update(cx, |m, cx| m.open_readme_link("yezi-picture-0", cx));
                    wait(cx, 350).await;
                    let pan = modal.read_with(cx, |m, _| {
                        let p = m.preview.as_ref().unwrap();
                        println!("gallery={} stage={:?}", p.urls.len(), p.pan.bounds());
                        assert_eq!(p.urls.len(), 132);
                        p.pan.clone()
                    });
                    for _ in 0..4 {
                        handle
                            .update(cx, |_, w, cx| wheel(w, cx, pan.bounds().center(), 120.))
                            .unwrap();
                        wait(cx, 70).await;
                    }
                    let at = pan.bounds().center();
                    let before = pan.offset();
                    handle
                        .update(cx, |_, w, cx| {
                            press(w, cx, at, at - point(px(65.), px(45.)))
                        })
                        .unwrap();
                    wait(cx, 150).await;
                    let zoom = modal.read_with(cx, |m, _| m.preview.as_ref().unwrap().zoom);
                    println!(
                        "zoom={zoom} pan {before:?} -> {:?} max={:?}",
                        pan.offset(),
                        pan.max_offset()
                    );
                    assert!(zoom > 2. && before.x > pan.offset().x && before.y > pan.offset().y);
                    phase("zoomed");
                    for n in 1..=274 {
                        click(1, cx);
                        for _ in 0..100 {
                            wait(cx, 10).await;
                            if DISPLAYED.get() == Some(n % 132) {
                                break;
                            }
                        }
                        assert_eq!(DISPLAYED.get(), Some(n % 132));
                        modal.read_with(cx, |m, _| {
                            assert_eq!(m.preview.as_ref().unwrap().index, n % 132)
                        });
                        if n % 66 == 0 {
                            phase("cycling");
                        }
                    }
                    click(0, cx);
                    wait(cx, 180).await;
                    modal.read_with(cx, |m, _| {
                        let p = m.preview.as_ref().unwrap();
                        assert_eq!(p.index, 9);
                        assert_eq!(p.zoom, 1.);
                    });
                    phase("gallery");
                    click(5, cx);
                    for _ in 0..80 {
                        if modal.read_with(cx, |m, _| m.preview.as_ref().unwrap().copied.is(&())) {
                            break;
                        }
                        wait(cx, 50).await;
                    }
                    let bytes = cx
                        .update(|cx| {
                            cx.read_from_clipboard().and_then(|c| {
                                c.into_entries().find_map(|e| match e {
                                    ClipboardEntry::Image(i) => Some(i.bytes),
                                    _ => None,
                                })
                            })
                        })
                        .expect("image clipboard");
                    let copied = image::load_from_memory(&bytes).unwrap().to_rgba8();
                    assert_eq!(copied, image::open(dir.join("9.png")).unwrap().to_rgba8());
                    println!("clipboard OK {:?}", copied.dimensions());
                    modal.update(cx, |m, cx| assert!(m.dismiss_readme_layer(cx)));
                    wait(cx, 300).await;
                    println!("returned y={:?}", scroll.offset().y);
                    assert!((-scroll.offset().y - positions[2]).abs() < px(30.));
                    phase("returned");
                    for (step, (theme, name)) in [
                        (ThemePreference::Dark, "/132.png"),
                        (ThemePreference::Light, "/0.png"),
                    ]
                    .into_iter()
                    .cycle()
                    .take(8)
                    .enumerate()
                    {
                        if step == 2 {
                            scroll.set_offset(point(
                                px(0.),
                                -(scroll.max_offset().y + positions[2]) / 2.,
                            ));
                            modal.update(cx, |_, cx| cx.notify());
                            wait(cx, 200).await;
                        }
                        let before = scroll.offset().y;
                        if step == 0 {
                            modal.update(cx, |m, cx| m.open_readme_link("yezi-picture-0", cx));
                            wait(cx, 200).await;
                            assert!(modal.read_with(cx, |m, _| m.preview.is_some()));
                        }
                        set_theme(theme, cx);
                        for _ in 0..120 {
                            if ready(name, cx) {
                                break;
                            }
                            wait(cx, 50).await;
                        }
                        assert!(ready(name, cx), "theme {name}");
                        let id = if name == "/0.png" { 0 } else { 132 };
                        cache.update(cx, |c, cx| {
                            c.publish_cached(
                                &format!("https://fixture.invalid/{id}.png"),
                                dir.join(format!("{id}.png")),
                                cx,
                            )
                        });
                        wait(cx, 350).await;
                        assert!((scroll.offset().y - before).abs() < px(30.));
                        modal.read_with(cx, |m, cx| {
                            assert!(m.preview.is_none());
                            assert!(m
                                .readme_nav
                                .as_ref()
                                .unwrap()
                                .index
                                .pictures
                                .iter()
                                .all(|url| cache.read(cx).peek_cached(url).is_some()));
                        });
                        println!(
                            "theme {theme:?} y={:?} cached={}",
                            scroll.offset().y,
                            cache.read_with(cx, |c, _| c.len())
                        );
                        phase("theme");
                    }
                    modal.update(cx, |m, cx| {
                        m.readme = Default::default();
                        cx.notify()
                    });
                    wait(cx, 5000).await;
                    phase("idle");
                    finished.set(true);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        assert!(done.get());
    });
}
