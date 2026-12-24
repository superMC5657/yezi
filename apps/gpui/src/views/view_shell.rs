//! 主内容区容器 [`ViewShell`] 与每视图滚动位置记忆。

use crate::components::layout;
use crate::stores::{AppStore, ViewType};
use crate::theme::motion::{EnterExt as _, ENTER_VIEW};
use crate::theme::YeziTheme;
use gpui::{
    div, linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, AnyElement,
    App, Context, Entity, Global, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity,
    Window,
};
use gpui_component::scroll::ScrollableElement as _;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// 内容列左沿到内容区左边界的距离：边距随窗口宽度变化（`[layout].gutter_*`），
/// 内容列达到最大宽度后随居中一起变大。标题栏用它让搜索框与内容左对齐。
pub(crate) fn content_gutter(viewport: Pixels, column: Pixels, scale: f32) -> Pixels {
    let centered = (column - px(layout().content_max_width * scale)) / 2.0;
    content_padding_x(viewport, scale).max(centered)
}

fn content_padding_x(viewport: Pixels, scale: f32) -> Pixels {
    px(layout().gutter(f32::from(viewport) / scale) * scale)
}

/// 距底部小于等于该像素值视为「接近底部」，触发 `AppEvent::ViewNearBottom`。
pub const NEAR_BOTTOM_THRESHOLD: f32 = 320.0;

/// 锚点滚动时目标元素与视口顶部保留的间距。
const ANCHOR_TOP_MARGIN: f32 = 12.0;

/// 锚点解析器连续返回 `None` 时最多重试的帧数（等待目标元素完成布局）。
const ANCHOR_MAX_RETRY_FRAMES: u8 = 4;

/// 渲染后锚点解析器：在内容子树完成 prepaint 后调用，返回目标元素顶部的窗口坐标 `y`；
/// 返回 `None` 表示目标尚未布局，将在后续帧重试。
pub type AnchorResolver = Box<dyn FnMut(&mut Window, &mut App) -> Option<Pixels>>;

struct PendingAnchor {
    resolver: AnchorResolver,
    retries_left: u8,
}

/// 仅在进入触底区时派发一次。上方插入内容时锚点和滚动范围可能同步下移。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NearBottomGate {
    near_bottom: bool,
}

impl NearBottomGate {
    /// 输入当前滚动位置与最大滚动量，返回本次是否应派发 `ViewNearBottom`。
    pub fn observe(&mut self, current: f32, max_scroll: f32) -> bool {
        let near = max_scroll > 0.0 && (max_scroll - current) <= NEAR_BOTTOM_THRESHOLD;
        let fire = near && !self.near_bottom;
        self.near_bottom = near;
        fire
    }

    /// 切换视图时重置，使新视图首次到底仍会派发。
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// 计算把锚点（窗口坐标 `anchor_top`）滚到视口顶部所需的正向滚动偏移，并夹到 `[0, max_scroll]`。
pub fn anchor_scroll_target(
    current_scroll: f32,
    viewport_top: f32,
    anchor_top: f32,
    max_scroll: f32,
) -> f32 {
    let target = current_scroll + (anchor_top - viewport_top) - ANCHOR_TOP_MARGIN;
    target.clamp(0.0, max_scroll.max(0.0))
}

struct GlobalViewShell(WeakEntity<ViewShell>);

impl Global for GlobalViewShell {}

/// 纯滚动位置记忆状态（`home` 搜索态不记位置且进入归零）。
#[derive(Debug, Clone)]
pub struct ViewScrollMemory {
    active_view: ViewType,
    active_is_searching: bool,
    positions: HashMap<ViewType, f32>,
    pending_restore_target: Option<f32>,
}

impl Default for ViewScrollMemory {
    fn default() -> Self {
        Self::new(ViewType::Home, false)
    }
}

impl ViewScrollMemory {
    pub fn new(initial_view: ViewType, initial_is_searching: bool) -> Self {
        Self {
            active_view: initial_view,
            active_is_searching: initial_is_searching,
            positions: HashMap::new(),
            pending_restore_target: None,
        }
    }

    pub fn active_key(&self) -> (ViewType, bool) {
        (self.active_view, self.active_is_searching)
    }

    /// 切换视图键：保存上一非搜索视图位置，并返回新视图应恢复的目标滚动偏移（非负像素值）。
    pub fn transition(
        &mut self,
        next_view: ViewType,
        next_is_searching: bool,
        current_scroll_y: f32,
    ) -> Option<f32> {
        if self.active_view == next_view && self.active_is_searching == next_is_searching {
            return None;
        }
        let was_temp_search = self.active_view == ViewType::Home && self.active_is_searching;
        if !was_temp_search {
            let clamped = if current_scroll_y.is_finite() && current_scroll_y > 0.0 {
                current_scroll_y
            } else {
                0.0
            };
            self.positions.insert(self.active_view, clamped);
        }

        self.active_view = next_view;
        self.active_is_searching = next_is_searching;

        let target = if next_view == ViewType::Home && next_is_searching {
            0.0
        } else {
            self.positions.get(&next_view).copied().unwrap_or(0.0)
        };
        self.pending_restore_target = (target > 0.0).then_some(target);
        Some(target)
    }

    pub fn saved_offset(&self, view: ViewType) -> f32 {
        self.positions.get(&view).copied().unwrap_or(0.0)
    }

    pub fn pending_restore(&self) -> Option<f32> {
        self.pending_restore_target
    }

    pub fn clear_pending_restore(&mut self) {
        self.pending_restore_target = None;
    }
}

type ContentBuilderFn = Box<dyn Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement>;

/// 主内容滚动壳层：包裹当前活动视图，维护每 `ViewType` 独立滚动记忆并同步 `AppStore::navigation`。
pub struct ViewShell {
    app_store: Entity<AppStore>,
    scroll_handle: ScrollHandle,
    memory: ViewScrollMemory,
    content_builder: ContentBuilderFn,
    near_bottom_gate: NearBottomGate,
    pending_anchor: Rc<RefCell<Option<PendingAnchor>>>,
    _subscription: Subscription,
}

impl ViewShell {
    pub fn new(
        app_store: Entity<AppStore>,
        content_builder: impl Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe(&app_store, |_, _, cx| {
            crate::frame_trace::count("observe.content");
            cx.notify();
        });
        let store_ref = app_store.read(cx);
        let initial_view = store_ref.current_view();
        let initial_searching =
            initial_view == ViewType::Home && !store_ref.catalog.search_query.trim().is_empty();
        Self {
            app_store,
            scroll_handle: ScrollHandle::default(),
            memory: ViewScrollMemory::new(initial_view, initial_searching),
            content_builder: Box::new(content_builder),
            near_bottom_gate: NearBottomGate::default(),
            pending_anchor: Rc::new(RefCell::new(None)),
            _subscription: subscription,
        }
    }

    /// 注册为全局主内容壳层，供页面视图（如 `SettingsView` 深链）请求渲染后锚点滚动。
    pub fn install_global(cx: &mut App, shell: &Entity<Self>) {
        cx.set_global(GlobalViewShell(shell.downgrade()));
    }

    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalViewShell>()
            .and_then(|g| g.0.upgrade())
    }

    /// 请求在下一次内容渲染完成后滚动到锚点：`resolver` 在内容子树 prepaint 之后调用，
    /// 返回锚点元素顶部的窗口坐标；该请求覆盖本帧的视图滚动记忆恢复。
    pub fn scroll_to_anchor_after_render(
        &mut self,
        resolver: impl FnMut(&mut Window, &mut App) -> Option<Pixels> + 'static,
        cx: &mut Context<Self>,
    ) {
        *self.pending_anchor.borrow_mut() = Some(PendingAnchor {
            resolver: Box::new(resolver),
            retries_left: ANCHOR_MAX_RETRY_FRAMES,
        });
        cx.notify();
    }

    pub fn has_pending_anchor(&self) -> bool {
        self.pending_anchor.borrow().is_some()
    }

    /// 消费渲染后锚点请求；目标未就绪时保留请求并请求下一帧重绘，重试耗尽后丢弃。
    fn consume_pending_anchor(
        pending: &RefCell<Option<PendingAnchor>>,
        handle: &ScrollHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(mut req) = pending.borrow_mut().take() else {
            return false;
        };
        match (req.resolver)(window, cx) {
            Some(anchor_top) => {
                let current = (-f32::from(handle.offset().y)).max(0.0);
                let max_scroll = f32::from(handle.max_offset().y).max(0.0);
                let viewport_top = f32::from(handle.bounds().origin.y);
                let target =
                    anchor_scroll_target(current, viewport_top, f32::from(anchor_top), max_scroll);
                handle.set_offset(point(px(0.0), px(-target)));
                crate::frame_trace::count("wake.anchor");
                window.refresh();
                true
            }
            None => {
                if req.retries_left > 0 {
                    req.retries_left -= 1;
                    *pending.borrow_mut() = Some(req);
                    crate::frame_trace::count("wake.anchor");
                    window.refresh();
                }
                false
            }
        }
    }

    /// 内容列当前的宽度；首帧还没有布局时为 `None`。
    pub(crate) fn content_width(window: &Window, cx: &App) -> Option<Pixels> {
        let shell = Self::try_global(cx)?;
        let column = shell.read(cx).scroll_handle.bounds().size.width;
        let scale = YeziTheme::global(cx).ui_scale.factor();
        let gutter = content_gutter(window.viewport_size().width, column, scale);
        (column > gutter * 2.0).then(|| column - gutter * 2.0)
    }

    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    /// 读取当前纵向正偏移量（GPUI `ScrollHandle::offset().y` 向下滚动为负值）。
    pub fn current_scroll_y(&self) -> f32 {
        (-f32::from(self.scroll_handle.offset().y)).max(0.0)
    }

    /// 显式设置当前滚动正偏移量（向下为正，供测试与外部锚点跳转使用）。
    pub fn set_scroll_y(&mut self, offset_y: f32) {
        if offset_y <= 0. {
            self.near_bottom_gate.reset();
        }
        let clamped = if offset_y.is_finite() && offset_y > 0.0 {
            offset_y
        } else {
            0.0
        };
        self.scroll_handle.set_offset(point(px(0.0), px(-clamped)));
        self.memory.clear_pending_restore();
    }

    pub fn memory(&self) -> &ViewScrollMemory {
        &self.memory
    }

    /// 同步 `AppStore` 当前视图切换：保存旧视图滚动位置并恢复目标视图滚动位置。
    pub fn sync_view_transition(&mut self, cx: &mut App) {
        let (next_view, next_searching) = {
            let s = self.app_store.read(cx);
            let v = s.current_view();
            let searching = v == ViewType::Home && !s.catalog.search_query.trim().is_empty();
            (v, searching)
        };

        let (prev_view, prev_searching) = self.memory.active_key();
        let current_y = self.current_scroll_y();
        if let Some(target_from_mem) = self.memory.transition(next_view, next_searching, current_y)
        {
            if !(prev_view == ViewType::Home && prev_searching) {
                self.app_store.update(cx, |store, _| {
                    store.save_scroll_offset(prev_view, current_y);
                });
            }
            let target = self
                .app_store
                .read(cx)
                .scroll_offset(next_view)
                .max(target_from_mem);
            let applied = if next_view == ViewType::Home && next_searching {
                0.0
            } else {
                target
            };
            self.scroll_handle.set_offset(point(px(0.0), px(-applied)));
            self.near_bottom_gate.reset();
        }
    }
}

impl Render for ViewShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frame_trace::count("render.content");
        self.sync_view_transition(cx);

        let content = (self.content_builder)(&self.app_store, window, cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let viewport_w = window.viewport_size().width;
        let scale = theme.ui_scale.factor();
        let pad_x = content_padding_x(viewport_w, scale);
        let pad_y = theme.space(20.0);
        let max_width = theme.space(layout().content_max_width);
        let handle_for_restore = self.scroll_handle.clone();
        let pending_target = self.memory.pending_restore();
        let pending_anchor = Rc::clone(&self.pending_anchor);
        let has_pending_anchor = self.has_pending_anchor();
        let shell_entity = cx.entity().clone();
        let (view, is_searching) = self.memory.active_key();
        let view_key = (view.as_str(), usize::from(is_searching));

        div()
            .id("yezi-view-shell-scroll-root")
            .relative()
            .size_full()
            .min_w_0()
            .bg(palette.bg_canvas)
            .child(
                div()
                    .id("yezi-content-area")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .px(pad_x)
                    .py(pad_y)
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        this.memory.clear_pending_restore();
                        let current = (-f32::from(this.scroll_handle.offset().y)).max(0.0);
                        let max_scroll = f32::from(this.scroll_handle.max_offset().y).max(0.0);
                        if this.near_bottom_gate.observe(current, max_scroll) {
                            let view = this.app_store.read(cx).current_view();
                            this.app_store.update(cx, |s, cx| {
                                s.trigger_app_event(
                                    crate::stores::AppEvent::ViewNearBottom { view },
                                    cx,
                                );
                            });
                        }
                    }))
                    .child(
                        div()
                            .w_full()
                            .max_w(max_width)
                            .mx_auto()
                            .min_w_0()
                            .when(pending_target.is_some() || has_pending_anchor, |this| {
                                this.on_children_prepainted(move |_, window, cx| {
                                    let shell = shell_entity.clone();
                                    if Self::consume_pending_anchor(
                                        &pending_anchor,
                                        &handle_for_restore,
                                        window,
                                        cx,
                                    ) {
                                        cx.defer(move |cx| {
                                            shell.update(cx, |s, _| {
                                                s.memory.clear_pending_restore();
                                            });
                                        });
                                        return;
                                    }
                                    if pending_anchor.borrow().is_some() {
                                        return;
                                    }
                                    let Some(target) = pending_target else {
                                        return;
                                    };
                                    let current =
                                        (-f32::from(handle_for_restore.offset().y)).max(0.0);
                                    if (current - target).abs() <= 1. {
                                        cx.defer(move |cx| {
                                            shell
                                                .update(cx, |s, _| s.memory.clear_pending_restore())
                                        });
                                    } else {
                                        let max_scroll =
                                            f32::from(handle_for_restore.max_offset().y).max(0.0);
                                        if max_scroll >= target - 1.0 {
                                            handle_for_restore
                                                .set_offset(point(px(0.0), px(-target)));
                                            cx.defer(move |cx| {
                                                shell.update(cx, |s, cx| {
                                                    s.memory.clear_pending_restore();
                                                    cx.notify();
                                                });
                                            });
                                        }
                                    }
                                })
                            })
                            .child(content)
                            // 只变透明度：位移会让滚动锚点量到动画中的位置
                            .fade_in(view_key, ENTER_VIEW),
                    ),
            )
            // 内容滚到标题栏下方时渐隐，代替分隔线；静止时落在内容区的顶部留白里
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(theme.space(16.0))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(palette.bg_canvas, 0.0),
                        linear_color_stop(palette.bg_canvas.alpha(0.0), 1.0),
                    )),
            )
            .vertical_scrollbar(&self.scroll_handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{size, AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    #[test]
    fn view_scroll_memory_saves_and_restores_per_view_and_resets_home_search() {
        let mut mem = ViewScrollMemory::new(ViewType::Home, false);
        assert_eq!(mem.transition(ViewType::Latest, false, 320.0), Some(0.0));
        assert_eq!(mem.saved_offset(ViewType::Home), 320.0);

        assert_eq!(mem.transition(ViewType::Home, false, 180.0), Some(320.0));
        assert_eq!(mem.saved_offset(ViewType::Latest), 180.0);

        // Entering Home search always resets scroll to 0 and leaves Home featured offset untouched.
        assert_eq!(mem.transition(ViewType::Home, true, 320.0), Some(0.0));
        assert_eq!(mem.saved_offset(ViewType::Home), 320.0);

        // Returning from Home search restores Home featured offset (320.0).
        assert_eq!(mem.transition(ViewType::Home, false, 95.0), Some(320.0));
    }

    #[test]
    fn regression_compensated_growth_stays_in_the_same_bottom_zone() {
        let mut gate = NearBottomGate::default();
        assert!(gate.observe(1900., 2000.));
        // Twenty local rows inserted above the visible online results.
        assert!(!gate.observe(3060., 3160.));
        assert!(!gate.observe(3160., 3160.));
        assert!(!gate.observe(3160., 4500.));
        assert!(gate.observe(4400., 4500.));
    }

    #[test]
    fn near_bottom_gate_fires_only_on_transition_and_rearms_on_growth_or_reset() {
        let mut gate = NearBottomGate::default();
        assert!(!gate.observe(0.0, 2000.0));
        assert!(gate.observe(1700.0, 2000.0));
        // Repeated wheel ticks while still near bottom must not re-dispatch.
        assert!(!gate.observe(1750.0, 2000.0));
        assert!(!gate.observe(2000.0, 2000.0));
        assert!(!gate.observe(2020.0, 2020.0));
        // Leaving and re-entering the bottom zone re-dispatches.
        assert!(!gate.observe(500.0, 2000.0));
        assert!(gate.observe(1900.0, 2000.0));
        // Content growth (page loaded) re-arms the gate.
        assert!(!gate.observe(1900.0, 4000.0));
        assert!(gate.observe(3800.0, 4000.0));
        gate.reset();
        assert!(gate.observe(3800.0, 4000.0));
        // No scrollable content never dispatches.
        let mut flat = NearBottomGate::default();
        assert!(!flat.observe(0.0, 0.0));
    }

    #[test]
    fn anchor_scroll_target_aligns_anchor_to_viewport_top_and_clamps() {
        assert_eq!(anchor_scroll_target(100.0, 40.0, 540.0, 2000.0), 588.0);
        assert_eq!(anchor_scroll_target(0.0, 40.0, 30.0, 2000.0), 0.0);
        assert_eq!(anchor_scroll_target(0.0, 40.0, 5000.0, 900.0), 900.0);
    }

    #[gpui::test]
    fn view_shell_restores_scroll_offset_across_view_switches_in_headless_window(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            crate::i18n::Locale::init(cx, crate::i18n::Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let shell = cx.update(|cx| {
            let st = store.clone();
            cx.new(|cx| {
                ViewShell::new(
                    st,
                    |app_store, _, cx| {
                        let view = app_store.read(cx).current_view();
                        div()
                            .w_full()
                            .h(px(2400.0))
                            .child(format!("view:{:?}", view))
                            .into_any_element()
                    },
                    cx,
                )
            })
        });

        let shell_for_win = shell.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let s = shell_for_win.clone();

            Root::new(s, window, cx)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1000.0), px(500.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Scroll Home to y = 260px
        shell.update(&mut vcx, |s, cx| {
            s.set_scroll_y(260.0);
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            assert!((shell.read(cx).current_scroll_y() - 260.0).abs() < 1.0);
        });

        // Switch to Latest -> scroll resets to 0.0, Home=260.0 saved in AppStore
        store.update(&mut vcx, |s, cx| {
            s.navigate(ViewType::Latest, cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            assert!((store.read(cx).scroll_offset(ViewType::Home) - 260.0).abs() < 1.0);
            assert!((shell.read(cx).current_scroll_y() - 0.0).abs() < 1.0);
        });

        // Scroll Latest to y = 140px
        shell.update(&mut vcx, |s, cx| {
            s.set_scroll_y(140.0);
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Switch back to Home -> restores 260.0, Latest=140.0 saved
        store.update(&mut vcx, |s, cx| {
            s.navigate(ViewType::Home, cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        cx.read(|cx| {
            assert!((store.read(cx).scroll_offset(ViewType::Latest) - 140.0).abs() < 1.0);
            assert!((shell.read(cx).current_scroll_y() - 260.0).abs() < 1.0);
        });
    }
}
