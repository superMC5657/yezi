//! 侧栏右边缘的拖动手柄：拖动调宽，双击恢复默认宽度，左右方向键微调。

use super::Sidebar;
use crate::i18n::{t_static, Locale};
use crate::theme::YeziTheme;
use gpui::{
    canvas, div, px, App, DispatchPhase, Entity, InteractiveElement as _, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, Orientation, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _,
};
use yezi_core::config::get_project_config;

/// 手柄宽度（标准像素），落在侧栏右侧的留白里，不与导航项重叠。
const HANDLE_WIDTH: f32 = 6.0;
/// 方向键每次调整的宽度（标准像素）。
const KEY_STEP: f32 = 10.0;

pub(super) fn resize_handle(sidebar: &Entity<Sidebar>, cx: &App) -> impl IntoElement {
    let theme = YeziTheme::global(cx);
    let (line, focus) = (theme.palette.text_tertiary, theme.palette.brand_primary);
    let layout = &get_project_config().layout;
    let state = sidebar.read(cx);
    let (press, lift, key) = (sidebar.clone(), sidebar.clone(), sidebar.clone());

    div()
        .id("sidebar-resize-handle")
        .debug_selector(|| "sidebar-resize-handle".into())
        .group("sidebar-resize-handle")
        .tab_index(0)
        .role(Role::Splitter)
        .aria_orientation(Orientation::Vertical)
        .aria_label(t_static(Locale::current(cx), "sidebar.resize_label"))
        .aria_numeric_value(f64::from(state.expanded_width()))
        .aria_min_numeric_value(f64::from(layout.sidebar_min_width))
        .aria_max_numeric_value(f64::from(layout.sidebar_max_width))
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(theme.space(HANDLE_WIDTH))
        .border_r_2()
        .border_color(if state.is_resizing() {
            line
        } else {
            gpui::transparent_black()
        })
        .hover(move |s| s.border_color(line))
        .focus_visible(move |s| s.border_color(focus))
        .cursor_col_resize()
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            press.update(cx, |sidebar, cx| {
                if event.click_count == 2 {
                    sidebar.reset_width(cx);
                } else {
                    sidebar.begin_resize(event.position.x, cx);
                }
            });
        })
        // 按下后立刻松开时，全窗口的监听层可能还没画出来
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            lift.update(cx, |sidebar, cx| sidebar.end_resize(cx));
        })
        .on_key_down(move |event, _, cx| {
            let step = match event.keystroke.key.as_str() {
                "left" => -KEY_STEP,
                "right" => KEY_STEP,
                _ => return,
            };
            cx.stop_propagation();
            key.update(cx, |sidebar, cx| sidebar.nudge_width(step, cx));
        })
}

/// 拖动期间盖住整个窗口：保持调宽光标，下面的内容不响应悬停，指针移出窗口也继续跟随。
pub(super) fn resize_overlay(sidebar: &Entity<Sidebar>) -> impl IntoElement {
    let (moved, lifted) = (sidebar.clone(), sidebar.clone());
    div()
        .absolute()
        .inset_0()
        .occlude()
        .cursor_col_resize()
        .child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        moved.update(cx, |sidebar, cx| {
                            if event.dragging() {
                                sidebar.resize_to(event.position.x, cx);
                            } else {
                                // 松手事件丢失时在这里收尾
                                sidebar.end_resize(cx);
                            }
                        });
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            lifted.update(cx, |sidebar, cx| sidebar.end_resize(cx));
                        }
                    });
                },
            )
            .size(px(0.0)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::YeziGlobal;
    use crate::shell::MainShellView;
    use crate::stores::AppStore;
    use gpui::{point, AppContext as _, Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::db::UI_PREF_SIDEBAR_WIDTH;
    use yezi_core::runtime::BootstrapOptions;

    #[gpui::test]
    fn width_is_saved_once_on_release_and_restored_by_the_next_window(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        let saved = || core.settings().ui_prefs_get(UI_PREF_SIDEBAR_WIDTH).unwrap();

        let open = |cx: &mut TestAppContext| {
            let (shell, handle) =
                crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                    crate::window::init_components(cx);
                    Locale::init(cx, Locale::EnUs);
                    crate::theme::init(cx);
                    // 重新读取启动设置，等同于重启应用
                    YeziGlobal::init(cx, core.clone(), tokio.clone());
                    let store = AppStore::init(cx);
                    let shell = cx.new(|cx| MainShellView::new(store, window, cx));
                    (shell.clone(), Root::new(shell, window, cx))
                });
            (shell, VisualTestContext::from_window(handle.into(), cx))
        };
        let width = |shell: &Entity<MainShellView>, window: &VisualTestContext| {
            shell.read_with(window, |shell, cx| {
                shell.sidebar().read(cx).expanded_width()
            })
        };

        let (shell, mut window) = open(cx);
        window.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(width(&shell, &window), 220.0);
        let start = window
            .debug_bounds("sidebar-resize-handle")
            .unwrap()
            .center();
        let end = point(start.x + px(44.0), start.y);
        window.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
        assert_eq!(width(&shell, &window), 264.0);
        assert_eq!(saved(), None);
        window.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        crate::test_support::wait_until(&window, |_| saved().as_deref() == Some("264"));

        let (reopened, window) = open(cx);
        assert_eq!(width(&reopened, &window), 264.0);
    }
}
