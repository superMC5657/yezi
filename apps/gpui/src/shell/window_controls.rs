//! 无边框窗口的原生控制区：拖拽区与最小化 / 最大化 / 关闭按钮的命中登记，由侧栏头部与标题栏共用。

use gpui::{
    div, App, ClickEvent, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Styled as _, Window, WindowControlArea,
};
use gpui_component::InteractiveElementExt as _;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// 一个视图在最近一次渲染中登记的原生控制区。
///
/// GPUI 每帧清空原生窗口控制区，而侧栏与标题栏都是缓存视图，未必每帧重绘；
/// 因此在控件内测量 hitbox，再由缓存之外的 [`NativeControls::layer`] 每帧重新登记。
#[derive(Default, Clone)]
pub(super) struct NativeControls(Rc<RefCell<Vec<(WindowControlArea, gpui::Hitbox)>>>);

impl NativeControls {
    /// 视图重新渲染前清空上一次的登记。
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// 铺满父元素的控制区标记。
    pub(super) fn area(&self, area: WindowControlArea) -> impl IntoElement + use<> {
        let hitboxes = self.0.clone();
        gpui::canvas(
            move |bounds, window, _| {
                let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
                hitboxes.borrow_mut().push((area, hitbox));
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }

    /// 标记可拖动窗口、双击最大化 / 还原的区域：Windows 依赖 `WindowControlArea::Drag` 命中测试；
    /// macOS / Linux 的命中测试为空实现，需在按下后首次拖动时显式调用 `start_window_move()`
    /// 交给系统窗口管理器。
    pub(super) fn drag_area(&self, element: gpui::Stateful<gpui::Div>) -> impl IntoElement + use<> {
        let armed = Rc::new(Cell::new(false));
        let on_down = Rc::clone(&armed);
        let on_up = Rc::clone(&armed);
        element
            .child(self.area(WindowControlArea::Drag))
            .on_mouse_down(MouseButton::Left, move |ev, _, _| {
                // 双击交给 `on_double_click` 处理（最大化 / 还原），不进入拖拽。
                on_down.set(ev.click_count < 2);
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| on_up.set(false))
            .on_mouse_move(move |ev, window, _| {
                if armed.get() && ev.dragging() {
                    armed.set(false);
                    window.start_window_move();
                }
            })
            .on_double_click(|_, window, _| {
                #[cfg(target_os = "macos")]
                window.titlebar_double_click();
                #[cfg(not(target_os = "macos"))]
                window.zoom_window();
            })
    }

    /// 撑满剩余宽度的空白拖拽区。
    pub(super) fn drag_spacer(
        &self,
        id: &'static str,
        min_width: Pixels,
    ) -> impl IntoElement + use<> {
        self.drag_area(div().id(id).h_full().flex_1().min_w(min_width))
    }

    /// 每帧重新登记各视图控制区的零尺寸图层，须挂在缓存视图之外。
    pub(super) fn layer(views: Vec<Self>) -> impl IntoElement {
        gpui::canvas(
            |_, _, _| (),
            move |_, _, window: &mut Window, _: &mut App| {
                if views.iter().any(|view| !view.0.borrow().is_empty()) {
                    crate::frame_trace::count("paint.window_controls");
                }
                for controls in &views {
                    for (area, hitbox) in controls.0.borrow().iter() {
                        window.insert_window_control_hitbox(*area, hitbox.clone());
                    }
                }
            },
        )
        .absolute()
    }

    #[cfg(test)]
    pub(super) fn at(
        &self,
        position: gpui::Point<Pixels>,
        window: &Window,
    ) -> Option<WindowControlArea> {
        self.0
            .borrow()
            .iter()
            .find_map(|(area, hitbox)| hitbox.is_hovered_at(position, window).then_some(*area))
    }
}

/// Windows 上键盘按下窗口按钮：发送与系统菜单相同的命令。
/// 鼠标点击由系统按命中区处理，这里忽略，否则会执行两次。
pub(super) fn press_from_keyboard(
    area: WindowControlArea,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |event, window, _| {
        if matches!(event, ClickEvent::Keyboard(_)) {
            send_system_command(area, window);
        }
    }
}

#[cfg(target_os = "windows")]
fn send_system_command(area: WindowControlArea, window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, WM_SYSCOMMAND,
    };
    let command = match area {
        WindowControlArea::Min => SC_MINIMIZE,
        WindowControlArea::Max if window.is_maximized() => SC_RESTORE,
        WindowControlArea::Max => SC_MAXIMIZE,
        WindowControlArea::Close => SC_CLOSE,
        WindowControlArea::Drag => return,
    };
    let Ok(RawWindowHandle::Win32(handle)) =
        HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        return;
    };
    // SAFETY: 句柄来自仍然存在的窗口，且只投递消息，不等待处理。
    unsafe {
        PostMessageW(handle.hwnd.get() as _, WM_SYSCOMMAND, command as usize, 0);
    }
}

#[cfg(not(target_os = "windows"))]
fn send_system_command(_: WindowControlArea, _: &Window) {}
