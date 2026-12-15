//! 自定义无边框标题栏：
//! 窗口拖拽与三键控制、侧栏折叠按钮、品牌徽标、Linear `Cmd/Ctrl+K` 搜索框（250ms 防抖、IME 安全、历史浮层）、
//! 语言与深浅色快速切换。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::i18n::{t, Locale};
use crate::stores::AppStore;
use crate::theme::{ThemePreference, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    actions, anchored, deferred, div, img, prelude::FluentBuilder as _, px, relative, Anchor, App,
    AppContext as _, AsyncApp, BorrowAppContext as _, Context, Entity, Focusable as _, Global,
    InteractiveElement, IntoElement, KeyBinding, MouseButton, ParentElement as _, Point, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity,
    Window, WindowControlArea, WindowId,
};
use gpui_component::input::{Escape as InputEscape, Input, InputEvent, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon, InteractiveElementExt as _};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// 标题栏固定高度。
pub const TITLEBAR_HEIGHT: f32 = 40.0;
/// 侧栏展开态对应的标题栏左区宽度（与 Tauri `layout-titlebar.css` 218px 对齐）。
pub const TITLEBAR_LEFT_EXPANDED_WIDTH: f32 = 218.0;
/// 侧栏折叠态对应的标题栏左区宽度（36px 居中 28px 按钮，与 60px 折叠侧栏对齐）。
pub const TITLEBAR_LEFT_COLLAPSED_WIDTH: f32 = 36.0;
/// macOS 交通灯避让占位宽度。
pub const MACOS_TRAFFIC_LIGHT_SPACER_WIDTH: f32 = 68.0;
/// 搜索输入防抖延迟（毫秒）。
pub const SEARCH_DEBOUNCE_MS: u64 = 250;

actions!(yezi_titlebar, [FocusSearch, EscapeSearch]);

#[derive(Default)]
struct TitlebarKeybindingsInitialized;
impl Global for TitlebarKeybindingsInitialized {}

#[derive(Default)]
struct ActiveTitleBarRegistry(std::collections::HashMap<WindowId, WeakEntity<TitleBar>>);
impl Global for ActiveTitleBarRegistry {}

/// 幂等注册标题栏全局快捷键（`Cmd+K` / `Ctrl+K` 与 `Escape`）。
pub fn init_keybindings(cx: &mut App) {
    if cx.has_global::<TitlebarKeybindingsInitialized>() {
        return;
    }
    cx.set_global(TitlebarKeybindingsInitialized);
    if !cx.has_global::<ActiveTitleBarRegistry>() {
        cx.set_global(ActiveTitleBarRegistry::default());
    }
    #[cfg(target_os = "macos")]
    let focus_binding = KeyBinding::new("cmd-k", FocusSearch, None);
    #[cfg(not(target_os = "macos"))]
    let focus_binding = KeyBinding::new("ctrl-k", FocusSearch, None);

    cx.bind_keys([
        focus_binding,
        KeyBinding::new("escape", EscapeSearch, Some("YeziSearchBox")),
    ]);

    cx.on_action(|_: &FocusSearch, cx| {
        let target_win = cx
            .active_window()
            .or_else(|| cx.windows().into_iter().next());
        let Some(handle) = target_win else {
            return;
        };
        let weak_tb = cx
            .try_global::<ActiveTitleBarRegistry>()
            .and_then(|reg| reg.0.get(&handle.window_id()).cloned());
        if let Some(weak) = weak_tb {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = weak.update(cx, |tb, cx| {
                        tb.focus_search(window, cx);
                    });
                });
            });
        }
    });
}

/// 自定义无边框标题栏视图。
pub struct TitleBar {
    app_store: Entity<AppStore>,
    search_input: Entity<InputState>,
    focus_handle: gpui::FocusHandle,
    is_sidebar_collapsed: bool,
    is_dropdown_open: bool,
    search_history: Vec<String>,
    draft_query: String,
    last_synced_query: String,
    last_locale: Locale,
    debounce_task: Option<Task<()>>,
    sidebar: Option<WeakEntity<super::Sidebar>>,
    controls: NativeControls,
    _subscriptions: Vec<Subscription>,
}

impl TitleBar {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        init_keybindings(cx);

        let locale = Locale::current(cx);
        let initial_query = app_store.read(cx).catalog.search_query.clone();
        let search_input = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder(t(locale, "titlebar.search_placeholder"));
            if !initial_query.is_empty() {
                state.set_value(initial_query.clone(), window, cx);
            }
            state
        });

        let sub_input = cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.handle_input_change(state, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.handle_press_enter(cx);
                }
                InputEvent::Focus => {
                    this.is_dropdown_open = true;
                    this.load_search_history(cx);
                    cx.notify();
                }
                InputEvent::Blur => {
                    let _ = window;
                    this.is_dropdown_open = false;
                    cx.notify();
                }
            },
        );

        let sub_store = cx.observe_in(&app_store, window, |this, store, window, cx| {
            crate::frame_trace::count("observe.titlebar");
            let store_query = store.read(cx).catalog.search_query.clone();
            if store_query != this.last_synced_query {
                this.last_synced_query = store_query.clone();
                this.draft_query = store_query.clone();
                if this.search_input.read(cx).value().as_ref() != store_query {
                    this.search_input.update(cx, |state, cx| {
                        state.set_value(store_query, window, cx);
                    });
                }
                cx.notify();
            }
        });

        let mut maximized = window.is_maximized();
        let sub_bounds = cx.observe_window_bounds(window, move |_, window, cx| {
            let next = window.is_maximized();
            if next != maximized {
                maximized = next;
                cx.notify();
            }
        });
        let mut bar = Self {
            app_store,
            search_input,
            focus_handle: cx.focus_handle(),
            is_sidebar_collapsed: false,
            is_dropdown_open: false,
            search_history: Vec::new(),
            draft_query: initial_query.clone(),
            last_synced_query: initial_query,
            last_locale: locale,
            debounce_task: None,
            sidebar: None,
            controls: NativeControls::default(),
            _subscriptions: vec![sub_input, sub_store, sub_bounds],
        };
        let win_id = window.window_handle().window_id();
        let weak_self = cx.weak_entity();
        if !cx.has_global::<ActiveTitleBarRegistry>() {
            cx.set_global(ActiveTitleBarRegistry::default());
        }
        cx.update_global::<ActiveTitleBarRegistry, _>(|reg, _| {
            reg.0.retain(|_, w| w.upgrade().is_some());
            reg.0.insert(win_id, weak_self);
        });
        window.focus(&bar.focus_handle, cx);
        bar.load_search_history(cx);
        bar
    }

    #[cfg(test)]
    pub(crate) fn window_control_at(
        &self,
        position: Point<gpui::Pixels>,
        window: &Window,
    ) -> Option<WindowControlArea> {
        self.controls
            .0
            .borrow()
            .iter()
            .find_map(|(area, hitbox)| hitbox.is_hovered_at(position, window).then_some(*area))
    }

    pub(super) fn native_controls(&self) -> impl IntoElement + use<> {
        let controls = self.controls.clone();
        gpui::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let hitboxes = controls.0.borrow();
                if !hitboxes.is_empty() {
                    crate::frame_trace::count("paint.window_controls");
                }
                for (area, hitbox) in hitboxes.iter() {
                    window.insert_window_control_hitbox(*area, hitbox.clone());
                }
            },
        )
        .absolute()
    }

    pub(super) fn bind_sidebar(
        &mut self,
        sidebar: &Entity<super::Sidebar>,
        cx: &mut Context<Self>,
    ) {
        self.sidebar = Some(sidebar.downgrade());
        self.is_sidebar_collapsed = sidebar.read(cx).is_collapsed();
        self._subscriptions
            .push(cx.observe(sidebar, |this, sidebar, cx| {
                this.set_sidebar_collapsed(sidebar.read(cx).is_collapsed(), cx);
            }));
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.is_sidebar_collapsed != collapsed {
            self.is_sidebar_collapsed = collapsed;
            cx.notify();
        }
    }

    pub fn search_input(&self) -> &Entity<InputState> {
        &self.search_input
    }

    pub fn is_dropdown_open(&self) -> bool {
        self.is_dropdown_open
    }

    pub fn search_history(&self) -> &[String] {
        &self.search_history
    }

    #[cfg(test)]
    pub fn set_search_history_for_test(&mut self, history: Vec<String>, cx: &mut Context<Self>) {
        self.search_history = history;
        cx.notify();
    }

    /// 全局快捷键 `Ctrl/Cmd+K` 响应：若存在打开的模态弹窗则让位给弹窗焦点陷阱。
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_store.read(cx).navigation.has_open_modal() {
            return;
        }
        self.load_search_history(cx);
        self.is_dropdown_open = true;
        self.search_input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    /// 收起历史浮层并使搜索框失焦。
    pub fn escape_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_dropdown_open = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn load_search_history(&mut self, cx: &mut Context<Self>) {
        let Some(fut) = AppStore::search_history_future(cx) else {
            return;
        };
        spawn_core(cx, fut, |this, history, cx| {
            this.search_history = history;
            cx.notify();
        })
        .detach();
    }

    fn record_search_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let Some(fut) = AppStore::record_search_query_future(trimmed, cx) else {
            return;
        };
        spawn_core(cx, fut, |this, history, cx| {
            this.search_history = history;
            cx.notify();
        })
        .detach();
    }

    fn remove_history_item(&mut self, item: &str, cx: &mut Context<Self>) {
        self.search_history.retain(|x| x != item);
        cx.notify();
        if let Some(fut) = AppStore::remove_search_query_future(item.to_string(), cx) {
            spawn_core(cx, fut, |_, _, _| {}).detach();
        }
    }

    fn clear_history(&mut self, cx: &mut Context<Self>) {
        self.search_history.clear();
        cx.notify();
        if let Some(fut) = AppStore::clear_search_history_future(cx) {
            spawn_core(cx, fut, |_, _, _| {}).detach();
        }
    }

    fn handle_input_change(&mut self, state: &Entity<InputState>, cx: &mut Context<Self>) {
        let val = state.read(cx).value().to_string();
        if val == self.last_synced_query && self.draft_query == val {
            return;
        }
        self.draft_query = val.clone();
        self.debounce_task = None;

        if val.trim().is_empty() {
            self.commit_local_search(String::new(), cx);
            cx.notify();
            return;
        }

        // 输入非空时立即清空旧在线搜索残留，再防抖 250ms 触发本地检索并路由至 `ViewType::Home`。
        self.app_store.update(cx, |store, cx| {
            if !store.catalog.online_apps.is_empty() {
                store.set_online_apps(Vec::new(), cx);
            }
        });

        let query_for_debounce = val;
        self.debounce_task = Some(cx.spawn(
            async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor()
                    .timer(Duration::from_millis(SEARCH_DEBOUNCE_MS))
                    .await;
                crate::frame_trace::count("wake.search");
                let _ = this.update(cx, |bar, cx| {
                    bar.commit_local_search(query_for_debounce, cx);
                });
            },
        ));
        cx.notify();
    }

    fn handle_press_enter(&mut self, cx: &mut Context<Self>) {
        // `InputBaseState::enter()` 不拦截 IME 组合态回车，必须显式检查 `is_composing()`。
        if self.search_input.read(cx).is_composing() {
            return;
        }
        self.debounce_task = None;
        self.is_dropdown_open = false;
        let query = self.search_input.read(cx).value().to_string();
        self.draft_query = query.clone();
        self.commit_local_search(query.clone(), cx);
        if !query.trim().is_empty() {
            self.record_search_query(&query, cx);
        }
        cx.notify();
    }

    fn select_history_item(&mut self, item: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.debounce_task = None;
        self.is_dropdown_open = false;
        let query = item.to_string();
        self.draft_query = query.clone();
        self.search_input.update(cx, |state, cx| {
            state.set_value(query.clone(), window, cx);
        });
        self.commit_local_search(query.clone(), cx);
        self.record_search_query(&query, cx);
        cx.notify();
    }

    fn commit_local_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.last_synced_query = query.clone();
        self.app_store.update(cx, |store, cx| {
            store.submit_catalog_search(query, cx);
        });
    }

    /// 切换界面语言并持久化到 `yezi_core` 设置；保存失败时保持原语言并提示错误。
    pub fn toggle_language(&mut self, cx: &mut Context<Self>) {
        let next = Locale::current(cx).toggle();
        let saved = self.app_store.update(cx, |store, cx| {
            store.save_setting("language", next.as_str(), None, cx)
        });
        if let Err(err) = saved {
            log::warn!(target: "app", "Failed to persist language toggle: {err}");
        }
        cx.notify();
    }

    /// 切换明暗主题并持久化；保存失败时保持原主题并提示错误。
    pub fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if YeziTheme::global(cx).is_dark() {
            ThemePreference::Light
        } else {
            ThemePreference::Dark
        };
        let saved = self.app_store.update(cx, |store, cx| {
            store.save_setting("theme", next.as_str(), Some(window), cx)
        });
        if let Err(err) = saved {
            log::warn!(target: "app", "Failed to persist theme toggle: {err}");
        }
        cx.notify();
    }

    fn sync_placeholder_if_locale_changed(
        &mut self,
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.last_locale != locale {
            self.last_locale = locale;
            let ph = t(locale, "titlebar.search_placeholder").to_string();
            self.search_input.update(cx, |state, cx| {
                state.set_placeholder(ph, window, cx);
            });
        }
    }

    fn render_history_popover(
        &self,
        panel_bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Deferred> {
        if !self.is_dropdown_open
            || self.search_history.is_empty()
            || !self.draft_query.trim().is_empty()
        {
            return None;
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let chips: Vec<_> = self
            .search_history
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let item_select = item.clone();
                let item_remove = item.clone();
                let remove_title: SharedString = t(locale, "titlebar.delete_history_item").into();
                h_flex()
                    .id(("search-history-chip", ix))
                    .min_w_0()
                    .max_w_full()
                    .items_center()
                    .gap(px(6.0))
                    .pl(px(8.0))
                    .pr(px(6.0))
                    .py(px(4.0))
                    .rounded(theme.radii.xs)
                    .bg(palette.bg_hover)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_color(palette.text_primary)
                    .text_size(theme.typography.sm)
                    .cursor_pointer()
                    .hover(|s| s.border_color(palette.border_highlight))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.select_history_item(&item_select, window, cx);
                    }))
                    .child(div().min_w_0().truncate().child(item.clone()))
                    .child(
                        div()
                            .id(("search-history-remove", ix))
                            .debug_selector(|| format!("search-history-remove-{ix}"))
                            .size(px(16.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.radii.xs)
                            .text_color(palette.text_tertiary)
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
                            .tooltip(move |window, cx| {
                                Tooltip::new(remove_title.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_history_item(&item_remove, cx);
                            }))
                            .child(Icon::new(YeziIcon::X).size(px(11.0))),
                    )
            })
            .collect();

        let clear_tip: SharedString = t(locale, "titlebar.clear_history_tooltip").into();
        let panel = v_flex()
            .id("search-history-popover")
            .debug_selector(|| "search-history-popover".into())
            .w(theme.space(640.0))
            .max_w(theme.space(640.0))
            .p(px(8.0))
            .gap(px(8.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.shadow_modal_ring)
            .bg(palette.bg_card)
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                // Keep focus on the input without interrupting GPUI's click sequence.
                window.prevent_default();
            })
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .text_color(palette.text_tertiary)
                    .text_size(theme.typography.xs)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                Icon::new(YeziIcon::Clock)
                                    .size(px(12.0))
                                    .text_color(palette.text_tertiary),
                            )
                            .child(div().child(t(locale, "titlebar.search_history").to_string())),
                    )
                    .child(
                        div()
                            .id("search-history-clear-all")
                            .h(theme.space(26.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.radii.sm)
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
                            .tooltip(move |window, cx| {
                                Tooltip::new(clear_tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.clear_history(cx);
                            }))
                            .child(t(locale, "titlebar.clear_all").to_string()),
                    ),
            )
            .child(h_flex().flex_wrap().gap(px(6.0)).children(chips))
            .child(
                gpui::canvas(
                    move |bounds, _, _| panel_bounds.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );

        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .offset(Point::new(px(0.0), theme.space(34.0)))
                    .child(panel),
            )
            .with_priority(2),
        )
    }
}

// GPUI 复用普通 hitbox，但每帧清空原生窗口控制区。在实际控件内测量，由缓存外画布登记。
#[derive(Default, Clone)]
struct NativeControls(Rc<RefCell<Vec<(WindowControlArea, gpui::Hitbox)>>>);

impl NativeControls {
    fn area(&self, area: WindowControlArea) -> impl IntoElement + use<> {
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
}

/// 标记窗口拖拽区：Windows 依赖 `WindowControlArea::Drag` 命中测试；macOS / Linux 的命中测试为空实现，
/// 需在按下后首次拖动时显式调用 `start_window_move()` 交给系统窗口管理器。
fn window_drag_area<E: InteractiveElement + gpui::ParentElement>(
    controls: &NativeControls,
    element: E,
) -> E {
    let armed = Rc::new(Cell::new(false));
    let on_down = Rc::clone(&armed);
    let on_up = Rc::clone(&armed);
    element
        .child(controls.area(WindowControlArea::Drag))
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
}

fn drag_spacer(
    controls: &NativeControls,
    id: &'static str,
    min_width: gpui::Pixels,
) -> impl IntoElement + use<> {
    window_drag_area(controls, div().id(id).h_full().flex_1().min_w(min_width)).on_double_click(
        |_, window, _| {
            #[cfg(target_os = "macos")]
            window.titlebar_double_click();
            #[cfg(not(target_os = "macos"))]
            window.zoom_window();
        },
    )
}

/// 非 Windows 平台关闭按钮：`remove_window()` 不触发 `on_window_should_close`，需先显式保存窗口尺寸。
fn close_main_window(window: &mut Window, cx: &mut App) {
    if let Some(global) = YeziGlobal::try_global(cx) {
        crate::window::persist_main_window_size(window, &global.core);
    }
    window.remove_window();
}

impl Render for TitleBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frame_trace::count("render.titlebar");
        let locale = Locale::current(cx);
        self.sync_placeholder_if_locale_changed(locale, window, cx);

        let history_bounds = Rc::new(Cell::new(None));
        let history_popover = self.render_history_popover(Rc::clone(&history_bounds), cx);
        let search_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let is_dark = theme.is_dark();
        let is_macos = cfg!(target_os = "macos");
        let is_windows = cfg!(target_os = "windows");
        let is_maximized = window.is_maximized();
        self.controls.0.borrow_mut().clear();

        let toggle_tip: SharedString = if self.is_sidebar_collapsed {
            t(locale, "titlebar.nav_toggle_expand").into()
        } else {
            t(locale, "titlebar.nav_toggle_collapse").into()
        };
        let shortcut_tip: SharedString = t(locale, "titlebar.search_shortcut_title").into();
        let lang_tip: SharedString = t(locale, "titlebar.lang_toggle_tooltip").into();
        let theme_tip: SharedString = t(locale, "titlebar.theme_toggle").into();
        let kbd_label = "⌘K";
        let lang_label: SharedString = if locale == Locale::EnUs {
            t(locale, "titlebar.lang_target_zh").into()
        } else {
            "EN".into()
        };

        let left_width = if self.is_sidebar_collapsed {
            theme.space(TITLEBAR_LEFT_COLLAPSED_WIDTH)
        } else {
            theme.space(TITLEBAR_LEFT_EXPANDED_WIDTH)
        };

        h_flex()
            .id("yezi-titlebar")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.focus_search(window, cx);
            }))
            .w_full()
            .h(theme.space(TITLEBAR_HEIGHT))
            .min_h(theme.space(TITLEBAR_HEIGHT))
            .max_h(theme.space(TITLEBAR_HEIGHT))
            .px(theme.space(12.0))
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .when(is_macos, |this| {
                this.child(window_drag_area(
                    &self.controls,
                    div()
                        .id("macos-traffic-light-spacer")
                        .w(px(MACOS_TRAFFIC_LIGHT_SPACER_WIDTH))
                        .h_full()
                        .flex_shrink_0(),
                ))
            })
            // 左侧：侧栏折叠按钮 + 品牌徽标
            .child(
                h_flex()
                    .id("titlebar-left")
                    .w(left_width)
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .gap(if self.is_sidebar_collapsed {
                        px(0.0)
                    } else {
                        px(8.0)
                    })
                    .when(self.is_sidebar_collapsed, |this| this.justify_center())
                    .child(
                        div()
                            .id("titlebar-sidebar-toggle")
                            .debug_selector(|| "titlebar-sidebar-toggle".into())
                            .size(theme.space(28.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .text_color(palette.text_secondary)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.bg_hover)
                                    .border_color(palette.border_subtle)
                                    .text_color(palette.text_primary)
                            })
                            .tooltip(move |window, cx| {
                                Tooltip::new(toggle_tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(sidebar) = &this.sidebar {
                                    let _ = sidebar.update(cx, |sb, cx| sb.toggle_collapsed(cx));
                                }
                            }))
                            .child(Icon::new(YeziIcon::Menu).size(px(14.0))),
                    )
                    .when(!self.is_sidebar_collapsed, |this| {
                        this.child(
                            window_drag_area(
                                &self.controls,
                                h_flex()
                                    .id("titlebar-brand-badge")
                                    .flex_1()
                                    .h_full()
                                    .items_center()
                                    .gap(px(8.0)),
                            )
                            .on_double_click(|_, window, _| {
                                #[cfg(target_os = "macos")]
                                window.titlebar_double_click();
                                #[cfg(not(target_os = "macos"))]
                                window.zoom_window();
                            })
                            .child(
                                img(YeziIcon::BrandSprout.path())
                                    .size(theme.space(22.0))
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child("YeZi"),
                            ),
                        )
                    }),
            )
            .child(drag_spacer(
                &self.controls,
                "titlebar-drag-left",
                theme.space(16.0),
            ))
            // 中部：Linear Cmd+K 搜索框 + 历史浮层（flex-basis 640 + shrink 保证优先撑满 640px 且两端拖拽区互不遮挡）
            .child(
                div()
                    .id("titlebar-search-wrapper")
                    .relative()
                    .flex_basis(theme.space(640.0))
                    .flex_shrink(1.0)
                    .max_w(theme.space(640.0))
                    .min_w(theme.space(120.0))
                    .key_context("YeziSearchBox")
                    .on_action(cx.listener(|this, _: &InputEscape, window, cx| {
                        this.escape_search(window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &EscapeSearch, window, cx| {
                        this.escape_search(window, cx);
                    }))
                    .on_mouse_down_out(cx.listener(
                        move |this, event: &gpui::MouseDownEvent, _, cx| {
                            // The deferred menu lies outside the input wrapper, but clicks
                            // inside it should not dismiss the menu before the click lands.
                            if this.is_dropdown_open
                                && !history_bounds
                                    .get()
                                    .is_some_and(|bounds| bounds.contains(&event.position))
                            {
                                this.is_dropdown_open = false;
                                cx.notify();
                            }
                        },
                    ))
                    .child(
                        h_flex()
                            .id("titlebar-search-box")
                            .debug_selector(|| "titlebar-search-box".into())
                            .w_full()
                            .h(theme.space(30.0))
                            .px(px(8.0))
                            .gap(px(6.0))
                            .items_center()
                            .rounded(theme.radii.sm)
                            .bg(palette.bg_search_box)
                            .when(!is_dark && !search_focused, |d| d.shadow_2xs())
                            .when(search_focused, |d| {
                                d.border_2().border_color(palette.brand_primary)
                            })
                            .when(!search_focused, |d| {
                                d.border_1()
                                    .border_color(palette.border_default)
                                    .hover(|s| s.border_color(palette.border_highlight))
                            })
                            .child(Icon::new(YeziIcon::Search).size(px(14.0)).text_color(
                                if search_focused {
                                    palette.brand_primary
                                } else {
                                    palette.text_tertiary
                                },
                            ))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.search_input)
                                        .appearance(false)
                                        .bordered(false)
                                        .focus_bordered(false)
                                        .cleanable(false)
                                        .text_size(theme.typography.sm)
                                        .h(theme.space(26.0)),
                                ),
                            )
                            .child(
                                div()
                                    .id("titlebar-search-kbd")
                                    .px(px(4.0))
                                    .py(px(1.0))
                                    .rounded(theme.radii.xs)
                                    .bg(palette.bg_hover)
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .font_family(theme.mono_font_family.clone())
                                    .text_color(palette.text_tertiary)
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .line_height(relative(1.2))
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.text_color(palette.text_primary)
                                            .border_color(palette.border_highlight)
                                    })
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(shortcut_tip.clone()).build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_search(window, cx);
                                    }))
                                    .child(kbd_label),
                            ),
                    )
                    .when_some(history_popover, |this, pop| this.child(pop)),
            )
            .child(drag_spacer(
                &self.controls,
                "titlebar-drag-right",
                theme.space(16.0),
            ))
            // 右侧：语言切换 + 主题切换 + Windows/Linux 窗口三键
            .child(
                h_flex()
                    .id("titlebar-right")
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id("titlebar-lang-toggle")
                            .debug_selector(|| "titlebar-lang-toggle".into())
                            .w(theme.space(40.0))
                            .h(theme.space(28.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.xs)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.bg_hover)
                                    .text_color(palette.text_primary)
                                    .border_color(palette.border_subtle)
                            })
                            .tooltip(move |window, cx| {
                                Tooltip::new(lang_tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_language(cx);
                            }))
                            .child(lang_label),
                    )
                    .child(
                        div()
                            .id("titlebar-theme-toggle")
                            .size(theme.space(28.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .text_color(palette.text_secondary)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.bg_hover)
                                    .border_color(palette.border_subtle)
                                    .text_color(palette.text_primary)
                            })
                            .tooltip(move |window, cx| {
                                Tooltip::new(theme_tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_theme(window, cx);
                            }))
                            .child(
                                Icon::new(if is_dark {
                                    YeziIcon::Sun
                                } else {
                                    YeziIcon::Moon
                                })
                                .size(px(14.0)),
                            ),
                    )
                    .when(!is_macos, |this| {
                        let min_tip: SharedString = t(locale, "titlebar.minimize").into();
                        let max_tip: SharedString = if is_maximized {
                            t(locale, "titlebar.restore").into()
                        } else {
                            t(locale, "titlebar.maximize").into()
                        };
                        let close_tip: SharedString = t(locale, "titlebar.close").into();
                        let max_icon = if is_maximized {
                            YeziIcon::WindowRestore
                        } else {
                            YeziIcon::WindowMaximize
                        };
                        #[cfg(test)]
                        crate::frame_trace::count(match &max_icon {
                            YeziIcon::WindowRestore => "glyph.restore",
                            YeziIcon::WindowMaximize => "glyph.maximize",
                            _ => unreachable!(),
                        });

                        this.child(
                            h_flex()
                                .id("titlebar-win-controls")
                                .ml(px(6.0))
                                .h_full()
                                .items_center()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .id("win-btn-minimize")
                                        .w(theme.space(32.0))
                                        .h(theme.space(28.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(theme.radii.xs)
                                        .text_color(palette.text_secondary)
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(palette.bg_hover).text_color(palette.text_primary)
                                        })
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(min_tip.clone()).build(window, cx)
                                        })
                                        .when(is_windows, |d| {
                                            d.child(self.controls.area(WindowControlArea::Min))
                                        })
                                        .when(!is_windows, |d| {
                                            d.on_click(|_, window, _| window.minimize_window())
                                        })
                                        .child(Icon::new(YeziIcon::WindowMinimize).size(px(10.0))),
                                )
                                .child(
                                    div()
                                        .id("win-btn-maximize")
                                        .w(theme.space(32.0))
                                        .h(theme.space(28.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(theme.radii.xs)
                                        .text_color(palette.text_secondary)
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(palette.bg_hover).text_color(palette.text_primary)
                                        })
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(max_tip.clone()).build(window, cx)
                                        })
                                        .when(is_windows, |d| {
                                            d.child(self.controls.area(WindowControlArea::Max))
                                        })
                                        .when(!is_windows, |d| {
                                            d.on_click(|_, window, _| window.zoom_window())
                                        })
                                        .child(Icon::new(max_icon).size(px(10.0))),
                                )
                                .child(
                                    div()
                                        .id("win-btn-close")
                                        .w(theme.space(32.0))
                                        .h(theme.space(28.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(theme.radii.xs)
                                        .text_color(palette.text_secondary)
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(palette.status_danger)
                                                .text_color(palette.danger_foreground)
                                        })
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(close_tip.clone()).build(window, cx)
                                        })
                                        .when(is_windows, |d| {
                                            d.child(self.controls.area(WindowControlArea::Close))
                                        })
                                        .when(!is_windows, |d| {
                                            d.on_click(|_, window, cx| {
                                                close_main_window(window, cx)
                                            })
                                        })
                                        .child(Icon::new(YeziIcon::WindowClose).size(px(10.0))),
                                ),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::{bootstrap_core, build_tokio_runtime};
    use crate::stores::ViewType;
    use crate::theme;
    use gpui::{size, Keystroke, Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::sync::Arc;
    use yezi_core::models::{AppCore, AppSummary};
    use yezi_core::runtime::BootstrapOptions;

    fn sample_catalog_app(id: &str, name: &str) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: name.to_string(),
                description_en: Some(format!("Desc for {name}")),
                owner: "acme".to_string(),
                repo: name.to_lowercase(),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("{name} 简介"),
                stars: 100,
                forks: 10,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: true,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[gpui::test]
    fn submit_catalog_search_keeps_online_results_on_same_query_and_unlocks_local_flag(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, _| {
                s.catalog
                    .set_full_catalog_apps(vec![sample_catalog_app("acme/rustdesk", "RustDesk")]);
            });
            store
        });

        store.update(cx, |s, cx| s.submit_catalog_search("rustdesk".into(), cx));
        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.current_view(), ViewType::Home);
            assert!(!s.search.is_searching_local);
            assert_eq!(s.catalog.search_local_apps.len(), 1);
        });

        // Re-submitting the same query (Enter after debounce) must keep online results.
        store.update(cx, |s, cx| {
            s.set_online_apps(vec![sample_catalog_app("x/online", "Online")], cx);
            s.submit_catalog_search("rustdesk ".into(), cx);
        });
        cx.read(|cx| assert_eq!(store.read(cx).catalog.online_apps.len(), 1));

        // A different query clears stale online results.
        store.update(cx, |s, cx| s.submit_catalog_search("other".into(), cx));
        cx.read(|cx| {
            let s = store.read(cx);
            assert!(s.catalog.online_apps.is_empty());
            assert!(!s.search.is_searching_local);
        });
    }

    #[gpui::test]
    fn titlebar_shortcut_ime_guard_and_submit_route_to_home_search(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tokio = build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);

        let (store, titlebar, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.catalog
                    .set_full_catalog_apps(vec![sample_catalog_app("acme/rustdesk", "RustDesk")]);
                s.navigate(ViewType::Latest, cx);
            });

            let mut tb_entity = None;
            let st_for_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let tb = cx.new(|cx| TitleBar::new(st_for_win, window, cx));
                    tb_entity = Some(tb.clone());
                    cx.new(|cx| Root::new(tb, window, cx))
                })
                .unwrap();
            (store, tb_entity.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.0), px(120.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // 1. Ctrl/Cmd+K focuses the search input when no modal is open.
        #[cfg(target_os = "macos")]
        let shortcut = "cmd-k";
        #[cfg(not(target_os = "macos"))]
        let shortcut = "ctrl-k";
        vcx.simulate_keystrokes(shortcut);
        vcx.update(|window, cx| {
            let focused = titlebar
                .read(cx)
                .search_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            assert!(focused, "Ctrl/Cmd+K must focus search input");
        });

        // 2. IME composition: PressEnter while `ime_marked_range` is active must NOT submit.
        let input_entity = titlebar.read_with(&vcx, |tb, _| tb.search_input().clone());
        vcx.update(|window, cx| {
            input_entity.update(cx, |state, cx| {
                use gpui::EntityInputHandler as _;
                state.replace_and_mark_text_in_range(None, "pin", None, window, cx);
                assert!(state.is_composing());
            });
            window.dispatch_keystroke(
                Keystroke {
                    key: "enter".to_string(),
                    key_char: None,
                    modifiers: Modifiers::none(),
                },
                cx,
            );
        });
        cx.run_until_parked();

        cx.read(|cx| {
            assert_eq!(store.read(cx).current_view(), ViewType::Latest);
            assert!(store.read(cx).catalog.search_query.is_empty());
        });

        // 3. Commit composition & press Enter -> routes to ViewType::Home and sets AppStore search_query.
        vcx.update(|window, cx| {
            input_entity.update(cx, |state, cx| {
                use gpui::EntityInputHandler as _;
                state.replace_text_in_range(None, "rustdesk", window, cx);
                assert!(!state.is_composing());
            });
            window.dispatch_keystroke(
                Keystroke {
                    key: "enter".to_string(),
                    key_char: None,
                    modifiers: Modifiers::none(),
                },
                cx,
            );
        });
        cx.run_until_parked();

        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.current_view(), ViewType::Home);
            assert_eq!(s.catalog.search_query, "rustdesk");
        });

        // 4. Escape blurs search input and closes history dropdown.
        vcx.update(|window, cx| {
            window.dispatch_keystroke(
                Keystroke {
                    key: "escape".to_string(),
                    key_char: None,
                    modifiers: Modifiers::none(),
                },
                cx,
            );
        });
        vcx.update(|window, cx| {
            let tb = titlebar.read(cx);
            assert!(!tb.is_dropdown_open());
            assert!(!tb
                .search_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window));
        });

        // 5. Modal focus-trap deferral: when a modal is open, FocusSearch does not steal focus.
        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                crate::stores::OpenModal::AppDetail {
                    app_id: "acme/rustdesk".to_string(),
                    force_refresh: false,
                },
                cx,
            );
        });
        vcx.simulate_keystrokes(shortcut);
        vcx.update(|window, cx| {
            let focused = titlebar
                .read(cx)
                .search_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            assert!(
                !focused,
                "Ctrl/Cmd+K must defer to modal focus trap when a modal is open"
            );
        });
    }

    #[gpui::test]
    fn long_search_history_keeps_its_remove_button_inside_the_popover(cx: &mut TestAppContext) {
        let (titlebar, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let mut slot = None;
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let titlebar = cx.new(|cx| TitleBar::new(store, window, cx));
                    slot = Some(titlebar.clone());
                    cx.new(|cx| Root::new(titlebar, window, cx))
                })
                .unwrap();
            (slot.unwrap(), handle)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        let long_query = format!(
            "https://example.invalid/{}",
            "long-project-name-".repeat(25)
        );
        for (width, scale, locale) in [
            (1120., theme::UiScale::Scale150, Locale::EnUs),
            (2560., theme::UiScale::Scale100, Locale::ZhCn),
        ] {
            vcx.simulate_resize(size(px(width), px(720.)));
            vcx.update(|window, cx| {
                Locale::set(cx, locale);
                theme::set_ui_scale(scale, Some(window), cx);
                theme::set_font_scale(theme::FontScale::Large, Some(window), cx);
                titlebar.update(cx, |bar, cx| {
                    bar.set_search_history_for_test(vec![long_query.clone(), "short".into()], cx);
                    bar.focus_search(window, cx);
                });
                window.draw(cx).clear(cx);
            });
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
            let panel = vcx.debug_bounds("search-history-popover").unwrap();
            let remove = vcx.debug_bounds("search-history-remove-0").unwrap();
            assert!(
                panel.contains(&remove.center())
                    && remove.left() >= panel.left()
                    && remove.right() <= panel.right()
                    && remove.right() <= px(width),
                "at width {width}, remove control {remove:?} is outside panel {panel:?}",
            );
            vcx.simulate_mouse_down(remove.center(), MouseButton::Left, Modifiers::none());
            vcx.simulate_mouse_up(
                gpui::point(panel.left(), panel.top()),
                MouseButton::Left,
                Modifiers::none(),
            );
            assert_eq!(
                titlebar.read_with(&vcx, |bar, _| bar.search_history().len()),
                2
            );
            vcx.simulate_click(remove.center(), Modifiers::none());
            titlebar.read_with(&vcx, |bar, _| {
                assert_eq!(bar.search_history(), &["short".to_owned()]);
                assert!(
                    bar.is_dropdown_open(),
                    "delete must not select the long query"
                );
            });
            vcx.simulate_click(gpui::point(px(width / 2.), px(650.)), Modifiers::none());
            assert!(!titlebar.read_with(&vcx, |bar, _| bar.is_dropdown_open()));
        }
    }

    #[gpui::test]
    fn titlebar_debounce_history_and_theme_lang_toggles_work(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tokio = build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);

        let (store, titlebar, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.catalog
                    .set_full_catalog_apps(vec![sample_catalog_app("acme/localsend", "LocalSend")]);
                s.set_online_apps(vec![sample_catalog_app("old/online", "OldOnline")], cx);
                s.navigate(ViewType::Trends, cx);
            });

            let mut tb_entity = None;
            let st_for_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let tb = cx.new(|cx| TitleBar::new(st_for_win, window, cx));
                    tb_entity = Some(tb.clone());
                    cx.new(|cx| Root::new(tb, window, cx))
                })
                .unwrap();
            (store, tb_entity.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.0), px(120.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // 1. Typing triggers immediate clearing of stale online apps and 250ms debounced local search.
        let input_entity = titlebar.read_with(&vcx, |tb, _| tb.search_input().clone());
        vcx.update(|window, cx| {
            input_entity.update(cx, |state, cx| {
                use gpui::EntityInputHandler as _;
                state.focus(window, cx);
                state.replace_text_in_range(None, "localsend", window, cx);
            });
        });
        cx.read(|cx| {
            assert!(
                store.read(cx).catalog.online_apps.is_empty(),
                "typing non-empty draft must clear stale online search immediately"
            );
            assert_eq!(store.read(cx).current_view(), ViewType::Trends);
        });

        cx.executor()
            .advance_clock(Duration::from_millis(SEARCH_DEBOUNCE_MS));
        cx.run_until_parked();

        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.current_view(), ViewType::Home);
            assert_eq!(s.catalog.search_query, "localsend");
        });

        // 2. Enter records history; remove_history_item & clear_history mutate core + state.
        vcx.update(|window, cx| {
            input_entity.update(cx, |state, cx| {
                state.focus(window, cx);
            });
            window.dispatch_keystroke(
                Keystroke {
                    key: "enter".to_string(),
                    key_char: None,
                    modifiers: Modifiers::none(),
                },
                cx,
            );
        });
        crate::test_support::wait_until(cx, |cx| {
            titlebar
                .read(cx)
                .search_history()
                .iter()
                .any(|q| q == "localsend")
        });

        titlebar.update(&mut vcx, |tb, cx| {
            tb.remove_history_item("localsend", cx);
        });
        cx.run_until_parked();
        titlebar.read_with(&vcx, |tb, _| {
            assert!(!tb.search_history().iter().any(|q| q == "localsend"));
        });

        titlebar.update(&mut vcx, |tb, cx| {
            tb.set_search_history_for_test(vec!["alpha".into(), "beta".into()], cx);
            tb.clear_history(cx);
        });
        cx.run_until_parked();
        titlebar.read_with(&vcx, |tb, _| {
            assert!(tb.search_history().is_empty());
        });

        // 3. Language & Theme toggles update Locale, YeziTheme, and AppStore.
        titlebar.update(&mut vcx, |tb, cx| {
            tb.toggle_language(cx);
        });
        cx.read(|cx| {
            assert_eq!(Locale::current(cx), Locale::EnUs);
            assert_eq!(store.read(cx).library.settings.language, Locale::EnUs);
        });

        vcx.update(|window, cx| {
            titlebar.update(cx, |tb, cx| {
                tb.toggle_theme(window, cx);
            });
            let expected_dark = YeziTheme::global(cx).is_dark();
            assert_eq!(
                store.read(cx).library.settings.theme,
                if expected_dark {
                    ThemePreference::Dark
                } else {
                    ThemePreference::Light
                }
            );
        });
    }
}
