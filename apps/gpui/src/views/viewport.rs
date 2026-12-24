//! 由 ViewShell 独占滚动。布局只报告内容高度，在 prepaint 得到实际裁剪区后才创建行。
use crate::components::layout;
use gpui::{
    div, point, px, relative, size, AnyElement, App, AvailableSpace, Bounds, Element, ElementId,
    FocusHandle, GlobalElementId, InspectorElementId, InteractiveElement as _, IntoElement as _,
    LayoutId, ParentElement as _, Pixels, Style, Styled as _, WeakFocusHandle, Window,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};
use yezi_core::config::CardSize;

/// 卡片宽窄与界面缩放倍数，决定给定宽度下的列数。
#[derive(Clone, Copy)]
struct Grid {
    size: CardSize,
    scale: f32,
}

type TargetTop = (usize, Rc<Cell<Option<Pixels>>>);

type Builder = Box<dyn Fn(usize, usize, &mut Window, &mut App) -> AnyElement>;

pub(crate) struct Viewport {
    id: ElementId,
    count: usize,
    grid: Option<Grid>,
    use_view_shell: bool,
    target: Option<TargetTop>,
    variable_height: bool,
    overscan: bool,
    reveal_focused_row: bool,
    revision: u64,
    pitch: Pixels,
    key: Option<Box<dyn Fn(usize) -> String>>,
    build: Builder,
}

#[derive(Default)]
pub(crate) struct Layout {
    width: Pixels,
    pitch: Pixels,
    columns: usize,
    revision: u64,
    extra: BTreeMap<usize, Pixels>,
    anchor: Option<Anchor>,
    row_focus: BTreeMap<usize, FocusHandle>,
    last_focus: Option<WeakFocusHandle>,
}

struct Anchor {
    item: usize,
    key: Option<String>,
    inset: Pixels,
    scroll: Pixels,
}

impl Layout {
    fn top(&self, row: usize) -> Pixels {
        self.pitch * row
            + self
                .extra
                .range(..row)
                .map(|(_, h)| *h)
                .fold(px(0.), |a, b| a + b)
    }
    fn row_at(&self, offset: Pixels, rows: usize) -> usize {
        let mut row = 0;
        let mut y = offset;
        for (&ix, &delta) in self.extra.range(..rows) {
            if y < self.pitch * ix {
                break;
            }
            if y < self.pitch * (ix + 1) + delta {
                return ix;
            }
            y -= delta;
            row = ix + 1;
        }
        row.max((f32::from(y) / f32::from(self.pitch)).floor() as usize)
            .min(rows)
    }
}

fn columns(grid: Option<Grid>, width: Pixels) -> usize {
    grid.map_or(1, |grid| {
        layout().card_columns(grid.size, f32::from(width) / grid.scale)
    })
}

impl Viewport {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        count: usize,
        pitch: Pixels,
        build: impl Fn(usize, usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            count,
            pitch,
            grid: None,
            use_view_shell: true,
            target: None,
            variable_height: false,
            overscan: false,
            reveal_focused_row: false,
            revision: 0,
            key: None,
            build: Box::new(build),
        }
    }

    pub(crate) fn keyed(mut self, key: impl Fn(usize) -> String + 'static) -> Self {
        self.key = Some(Box::new(key));
        self
    }

    /// 排序、展开项或数据集改变后，旧行号的实测高度不再适用。
    pub(crate) fn revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }

    /// 按页面卡片网格的规则排成多列；默认一行一项。
    pub(crate) fn grid(mut self, size: CardSize, scale: f32) -> Self {
        self.grid = Some(Grid { size, scale });
        self
    }

    /// The containing modal has its own existing scrollbar. Use its clip, never
    /// the background ViewShell's offset or restoration state.
    pub(crate) fn within_modal(mut self) -> Self {
        self.use_view_shell = false;
        self
    }

    /// The pitch is an estimate; once measured, keep the natural row height.
    pub(crate) fn variable_height(mut self) -> Self {
        self.variable_height = true;
        self
    }

    /// Include one adjacent row on each side so scrollbar focus-reveal can carry
    /// Tab across the virtual boundary without constructing the whole list.
    pub(crate) fn keyboard_overscan(mut self) -> Self {
        self.overscan = true;
        self
    }

    /// Native card divs do not publish scroll-reveal bounds like toolkit buttons.
    /// Track their focused row without adding a tab stop or handling the key itself.
    pub(crate) fn reveal_focused_row(mut self) -> Self {
        self.reveal_focused_row = true;
        self
    }

    /// Report the requested item's layout position even if it is outside the
    /// current clip. The enclosing ViewShell owns and clamps the actual scroll.
    pub(crate) fn target_top(mut self, target: Option<TargetTop>) -> Self {
        self.target = target;
        self
    }

    fn measure_row(
        &self,
        start: usize,
        cols: usize,
        width: Pixels,
        focus: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, Pixels) {
        let mut child = (self.build)(start, cols, window, cx);
        if let Some(focus) = focus {
            child = div()
                .w_full()
                .track_focus(focus)
                .tab_index(0)
                .tab_stop(false)
                .child(child)
                .into_any_element();
        }
        let measured = child.layout_as_root(
            size(AvailableSpace::Definite(width), AvailableSpace::MaxContent),
            window,
            cx,
        );
        let min_pitch = if self.variable_height {
            px(1.)
        } else {
            self.pitch
        };
        (child, min_pitch.max(measured.height))
    }

    fn locate(&self, anchor: &Anchor) -> usize {
        let index = anchor.item.min(self.count.saturating_sub(1));
        if let (Some(key), Some(expected)) = (&self.key, &anchor.key) {
            if self.count > 0 && key(index) != *expected {
                return (0..self.count)
                    .find(|&i| key(i) == *expected)
                    .unwrap_or(index);
            }
        }
        index
    }
}

impl Element for Viewport {
    type RequestLayoutState = Rc<RefCell<Layout>>;
    type PrepaintState = Vec<AnyElement>;
    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state =
            window.with_element_state(id.unwrap(), |old: Option<Self::RequestLayoutState>, _| {
                let layout = old.unwrap_or_default();
                (layout.clone(), layout)
            });
        {
            let mut layout = state.borrow_mut();
            if layout.revision != self.revision {
                layout.revision = self.revision;
                layout.extra.clear();
            }
        }
        let prev = state.clone();
        let (count, grid, pitch) = (self.count, self.grid, self.pitch);
        let mut style = Style {
            flex_shrink: 0.,
            ..Default::default()
        };
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, _, _| {
            let width = known.width.unwrap_or_else(|| match available.width {
                AvailableSpace::Definite(w) => w,
                _ => px(0.),
            });
            let rows = count.div_ceil(columns(grid, width));
            let layout = prev.borrow();
            let height = if layout.pitch == pitch && layout.width == width {
                layout.top(rows)
            } else {
                pitch * rows
            };
            size(width, height)
        });
        (id, state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let clip = window.content_mask().bounds;
        let width = bounds.size.width;
        let cols = columns(self.grid, width);
        let rows = self.count.div_ceil(cols);
        let mut layout = state.borrow_mut();
        let shell = if self.use_view_shell {
            super::ViewShell::try_global(cx)
        } else {
            None
        };
        let handle = shell.as_ref().map(|s| s.read(cx).scroll_handle().clone());
        let scroll = handle.as_ref().map_or(px(0.), |h| -h.offset().y);
        let top = clip.top() - bounds.top();
        let reflow = layout.width != width || layout.pitch != self.pitch || layout.columns != cols;
        if reflow {
            layout.width = width;
            layout.pitch = self.pitch;
            layout.columns = cols;
            layout.extra.clear();
        }
        layout.extra.retain(|ix, _| *ix < rows);
        let new_focus = if self.reveal_focused_row {
            window.focused(cx).map(|focus| focus.downgrade())
        } else {
            None
        };
        let reveal = new_focus.is_some()
            && new_focus != layout.last_focus
            && window.last_input_was_keyboard();
        layout.last_focus = new_focus.clone();
        // 标题或列数改变时按应用定位。用户主动滚动优先于上一帧的锚点。
        let mut measured_anchor = None;
        let mut changed = false;
        if let Some(anchor) = layout.anchor.take().filter(|a| {
            // 一列直接变四列时，GPUI 可能已先将旧偏移夹到新的底部。
            let clamped = reflow
                && a.scroll > scroll
                && handle.as_ref().is_some_and(|h| h.max_offset().y == scroll);
            !reveal && (a.scroll == scroll || clamped) && scroll > px(0.) && rows > 0
        }) {
            let index = self.locate(&anchor);
            let row = index / cols;
            let mut inset = anchor.inset;
            // 长日志的行内偏移可能超过多行。先恢复锚点行高度，避免按估算行距跳过它。
            if inset >= self.pitch && !layout.extra.contains_key(&row) {
                let focus = self.reveal_focused_row.then(|| {
                    layout
                        .row_focus
                        .entry(row)
                        .or_insert_with(|| cx.focus_handle())
                        .clone()
                });
                let (child, height) =
                    self.measure_row(row * cols, cols, width, focus.as_ref(), window, cx);
                if height != self.pitch {
                    layout.extra.insert(row, height - self.pitch);
                    changed = true;
                }
                measured_anchor = Some((row, child, height));
                inset = inset.min(height - px(1.));
            }
            let target = layout.top(row) + inset;
            let delta = target - top;
            if let Some(handle) = handle.clone().filter(|_| delta.abs() > px(1.)) {
                let desired = (scroll + delta).clamp(px(0.), handle.max_offset().y);
                if (desired - scroll).abs() > px(1.) {
                    let view = window.current_view();
                    cx.defer(move |cx| {
                        if -handle.offset().y == scroll {
                            handle.set_offset(point(px(0.), -desired));
                            cx.notify(view);
                        }
                    });
                }
            }
        }
        let first_visible = layout.row_at(top, rows);
        let first = if self.overscan {
            first_visible.saturating_sub(1)
        } else {
            first_visible
        };
        let mut y = bounds.top() + layout.top(first);
        let mut items = Vec::new();
        if top >= px(0.) && first_visible < rows {
            layout.anchor = Some(Anchor {
                item: first_visible * cols,
                key: self.key.as_ref().map(|k| k(first_visible * cols)),
                inset: top - layout.top(first_visible),
                scroll,
            });
        }
        let mut trailing = self.overscan && bounds.top() < clip.bottom();
        let mut end = first;
        for row in first..rows {
            if y >= clip.bottom() && !std::mem::take(&mut trailing) {
                break;
            }
            end = row + 1;
            let start = row * cols;
            let focus = self.reveal_focused_row.then(|| {
                layout
                    .row_focus
                    .entry(row)
                    .or_insert_with(|| cx.focus_handle())
                    .clone()
            });
            let (mut child, height) = if let Some((_, child, height)) =
                measured_anchor.take_if(|(ix, _, _)| *ix == row)
            {
                (child, height)
            } else {
                self.measure_row(start, cols, width, focus.as_ref(), window, cx)
            };
            let delta = height - self.pitch;
            if layout.extra.get(&row).copied().unwrap_or_default() != delta {
                if delta == px(0.) {
                    layout.extra.remove(&row);
                } else {
                    layout.extra.insert(row, delta);
                }
                changed = true;
            }
            #[cfg(test)]
            track(start, self.count, cols, y, height, clip);
            if reveal
                && focus
                    .as_ref()
                    .is_some_and(|f| f.contains_focused(window, cx))
            {
                crate::frame_trace::count("28.viewport.keyboard_row");
                let by = if y < clip.top() || height > clip.size.height {
                    y - clip.top()
                } else {
                    (y + height - clip.bottom()).max(px(0.))
                };
                if let Some(handle) = handle.clone().filter(|_| by.abs() > px(1.)) {
                    let desired = (scroll + by).clamp(px(0.), handle.max_offset().y);
                    if (desired - scroll).abs() > px(1.) {
                        crate::frame_trace::count("28.viewport.keyboard_scroll");
                        let requested_focus = new_focus.clone();
                        window.defer(cx, move |window, cx| {
                            if -handle.offset().y == scroll
                                && window.focused(cx).map(|f| f.downgrade()) == requested_focus
                            {
                                handle.set_offset(point(px(0.), -desired));
                                window.refresh();
                            }
                        });
                    }
                }
            }
            child.prepaint_at(point(bounds.left(), y), window, cx);
            items.push(child);
            y += height;
        }
        layout.row_focus.retain(|row, _| (first..end).contains(row));
        if let Some((index, target)) = self
            .target
            .as_ref()
            .filter(|(index, _)| *index < self.count)
        {
            // Use the same geometry as actual row placement, including any
            // preceding rows measured during this frame.
            target.set(Some(bounds.top() + layout.top(index / cols)));
        }
        if changed {
            let view = window.current_view();
            let bottom =
                handle.filter(|h| scroll > px(0.) && (h.max_offset().y - scroll).abs() <= px(1.));
            cx.defer(move |cx| {
                if let Some(h) = bottom.filter(|h| -h.offset().y == scroll) {
                    h.scroll_to_bottom();
                }
                cx.notify(view);
            });
        }
        items
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        items: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for item in items {
            item.paint(window, cx);
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct BuiltRow {
    pub start: usize,
    pub count: usize,
    pub cols: usize,
    pub y: Pixels,
    pub height: Pixels,
    pub clip: Bounds<Pixels>,
}
#[cfg(test)]
thread_local! {static BUILT:RefCell<Option<Vec<BuiltRow>>>=const{RefCell::new(None)};}
#[cfg(test)]
fn track(start: usize, count: usize, cols: usize, y: Pixels, height: Pixels, clip: Bounds<Pixels>) {
    BUILT.with_borrow_mut(|v| {
        if let Some(v) = v {
            v.push(BuiltRow {
                start,
                count,
                cols,
                y,
                height,
                clip,
            });
        }
    });
}
#[cfg(test)]
pub(crate) fn record(draw: impl FnOnce()) -> Vec<BuiltRow> {
    BUILT.with_borrow_mut(|v| *v = Some(Vec::new()));
    draw();
    BUILT.with_borrow_mut(|v| v.take().unwrap())
}
