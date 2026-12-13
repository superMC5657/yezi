//! Windows S4. Use a separate test process so that native GPUI owns the event loop.
use super::MainShellView;
use crate::{
    assets::YeziAssets,
    components::AppRowList,
    frame_trace,
    i18n::Locale,
    stores::AppStore,
    theme,
    views::{
        favorites::uncataloged_join::make_favorite_placeholder_summary, ViewRoute, ViewRouter,
        ViewShell,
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
    let phases = run_benchmark();
    assert_eq!(phases, 12);
}

fn run_benchmark() -> usize {
    frame_trace::init();
    let phases = Rc::new(Cell::new(0));
    let completed = phases.clone();
    gpui_platform::application()
        .with_assets(YeziAssets)
        .run(move |cx| {
            window::init_components(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let mut options = window::build_main_window_options(1280., 860., cx);
            options.focus = false;
            options.inactive_frame_interval = None;
            let handle = cx
                .open_window(options, |window, cx| {
                    let shell = cx
                        .new(|cx| MainShellView::with_router(store, ViewRouter::new(), window, cx));
                    cx.new(|cx| Root::new(shell, window, cx))
                })
                .unwrap();
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            cx.spawn(async move |cx| {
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
                        let viewport = handle
                            .update(cx, |_, window, _| window.viewport_size())
                            .unwrap();
                        assert_eq!(viewport, size(px(1280.), px(860.)));
                        println!("S4 rows={rows} round={round} viewport=1280x860");
                        frame_trace::reset();
                        let inputs = sweep(&view, &scroll, cx).await;
                        assert_eq!(scroll.is_scrolled_to_end(), Some(true));
                        println!(
                            "S4 rows={rows} round={round} scroll inputs={inputs} {}",
                            frame_trace::report()
                        );
                        completed.set(completed.get() + 1);

                        frame_trace::reset();
                        cx.background_executor().timer(PHASE).await;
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
