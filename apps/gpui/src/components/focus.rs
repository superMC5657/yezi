//! Tab 落到屏幕外的控件时，外层滚动区滚到能看见它。
//!
//! 组件库的 `Root` 在键盘移动焦点后，从焦点元素向上找第一个登记了位置的元素，
//! 再让沿途每个滚动区把它滚进来。组件库自己的控件都已登记，它的滚动条也已接上；
//! 这里补的是自绘控件（[`RevealOnFocus`]）和自管滚动区（[`FocusScroll`]）。

use gpui::{
    px, Bounds, Div, InteractiveElement, Pixels, Point, ScrollHandle, Size, Stateful, Styled,
};
use gpui_base::A11yDisabledExt;
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarHandle};
use std::cell::Cell;
use std::rc::Rc;

/// 登记元素位置。写在构造链最后；自己不必能聚焦，焦点落在它里面的控件上也算。
pub(crate) trait RevealOnFocus: A11yDisabledExt {
    fn reveal_on_focus(self) -> Self::Output {
        self.a11y_disabled(false)
    }
}

impl RevealOnFocus for Div {}
impl RevealOnFocus for Stateful<Div> {}

/// 左右各留 4px 给焦点框，再用负外边距抵消，里面的内容和周围布局都不移动。
/// 会裁剪内容的容器也要留，否则最外侧控件的焦点框会被切掉一边。
pub(crate) trait FocusRoom: Styled {
    fn focus_room(self) -> Self {
        self.px(px(4.0)).mx(px(-4.0))
    }
}

impl<E: Styled> FocusRoom for E {}

/// 让一个滚动区跟随键盘焦点，并在焦点元素外侧留出边距：
/// 不紧贴边缘，页面顶部的渐隐也不会盖住它。
#[derive(Clone)]
pub(crate) struct FocusScroll {
    handle: ScrollHandle,
    moved: Rc<Cell<bool>>,
}

impl FocusScroll {
    pub(crate) fn new(handle: &ScrollHandle) -> Self {
        Self {
            handle: handle.clone(),
            moved: Rc::default(),
        }
    }

    pub(crate) fn vertical<E: InteractiveElement>(&self, area: E, margin: Pixels) -> E {
        self.bind(area, margin, ScrollbarAxis::Vertical)
    }

    pub(crate) fn horizontal<E: InteractiveElement>(&self, area: E, margin: Pixels) -> E {
        self.bind(area, margin, ScrollbarAxis::Horizontal)
    }

    fn bind<E: InteractiveElement>(&self, area: E, margin: Pixels, axis: ScrollbarAxis) -> E {
        let handle = MarginHandle {
            scroll: self.clone(),
            margin,
        };
        Scrollbar::bind_scroll_parent(area, Rc::new(handle), axis)
    }

    /// 上次调用之后，键盘焦点是否滚动过这个区域。
    pub(crate) fn take_moved(&self) -> bool {
        self.moved.take()
    }
}

struct MarginHandle {
    scroll: FocusScroll,
    margin: Pixels,
}

impl MarginHandle {
    /// 沿滚动方向多走一段边距，不越过内容两端。
    fn overshoot(&self, from: Pixels, to: Pixels, max: Pixels) -> Pixels {
        let target = if to < from {
            to - self.margin
        } else if to > from {
            to + self.margin
        } else {
            to
        };
        target.clamp(-max, Pixels::ZERO)
    }
}

impl ScrollbarHandle for MarginHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.scroll.handle.bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.scroll.handle.offset()
    }

    fn set_offset(&self, next: Point<Pixels>) {
        let handle = &self.scroll.handle;
        let (from, max) = (handle.offset(), handle.max_offset());
        handle.set_offset(Point {
            x: self.overshoot(from.x, next.x, max.x),
            y: self.overshoot(from.y, next.y, max.y),
        });
        self.scroll.moved.set(true);
    }

    fn content_size(&self) -> Size<Pixels> {
        ScrollbarHandle::content_size(&self.scroll.handle)
    }
}
