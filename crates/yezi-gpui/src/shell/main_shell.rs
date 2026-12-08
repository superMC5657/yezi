//! 应用主窗口壳层 [`MainShellView`]：组装 `TitleBar`、`Sidebar`、`ViewShell`（含 `ViewRouter`）、
//! `ToastLayer` 与可插拔 `ModalHost` 插槽。

use crate::components::ToastLayer;
use crate::modals::ModalHost;
use crate::shell::sidebar::Sidebar;
use crate::shell::titlebar::{FocusSearch, TitleBar};
use crate::stores::{AppStore, AssetImageCache, IconStore, OpenModal};
use crate::theme::scale::ui_font_with_fallbacks;
use crate::theme::YeziTheme;
use crate::views::{ViewRoute, ViewRouter, ViewShell};
use gpui::{
    prelude::FluentBuilder as _, AnyElement, App, AppContext as _, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window,
};
use gpui_component::{h_flex, v_flex};
use std::cell::RefCell;
use std::rc::Rc;

/// Group 5 弹窗宿主插槽回调类型。
pub type ModalHostRenderer =
    Rc<dyn Fn(&[OpenModal], &Entity<AppStore>, &mut Window, &mut App) -> AnyElement>;

/// 主窗口根壳层视图。
pub struct MainShellView {
    app_store: Entity<AppStore>,
    titlebar: Entity<TitleBar>,
    sidebar: Entity<Sidebar>,
    view_shell: Entity<ViewShell>,
    view_router: Rc<RefCell<ViewRouter>>,
    modal_host: Entity<ModalHost>,
    modal_host_renderer: Option<ModalHostRenderer>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl MainShellView {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_router(app_store, ViewRouter::with_all_routes(), window, cx)
    }

    pub fn with_router(
        app_store: Entity<AppStore>,
        router: ViewRouter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let view_router = Rc::new(RefCell::new(router));
        let sidebar = cx.new(|cx| Sidebar::new(app_store.clone(), cx));
        let titlebar = cx.new(|cx| TitleBar::new(app_store.clone(), window, cx));

        let sidebar_for_toggle = sidebar.downgrade();
        let titlebar_weak = titlebar.downgrade();
        titlebar.update(cx, |tb, _| {
            tb.set_on_toggle_sidebar(move |_, cx| {
                let mut next_collapsed = false;
                let _ = sidebar_for_toggle.update(cx, |sb, cx| {
                    next_collapsed = sb.toggle_collapsed(cx);
                });
                let _ = titlebar_weak.update(cx, |tb, cx| {
                    tb.set_sidebar_collapsed(next_collapsed, cx);
                });
            });
        });

        let router_for_shell = Rc::clone(&view_router);
        let store_for_shell = app_store.clone();
        let view_shell = cx.new(|cx| {
            ViewShell::new(
                store_for_shell,
                move |store, window, cx| router_for_shell.borrow().render_active(store, window, cx),
                cx,
            )
        });
        let modal_host = cx.new(|cx| ModalHost::new(app_store.clone(), window, cx));

        let sub_store = cx.observe(&app_store, |this, _, cx| {
            this.view_shell.update(cx, |_, cx| cx.notify());
            cx.notify();
        });
        let sub_sidebar = cx.observe(&sidebar, |_, _, cx| cx.notify());
        let sub_modal = cx.observe(&modal_host, |_, _, cx| cx.notify());
        let mut subscriptions = vec![sub_store, sub_sidebar, sub_modal];

        // `ToastLayer` 是 `RenderOnce`，Toast 自动消失 / 手动关闭只会通知 `ToastStore`，需由壳层转发重绘。
        if let Some(toasts) = app_store.read(cx).toast_store() {
            subscriptions.push(cx.observe(&toasts, |_, _, cx| cx.notify()));
        }
        // 图标与资产缓存落盘后重绘壳层（标题栏 / 弹窗层中的图标）。
        if let Some(icons) = IconStore::try_global(cx) {
            subscriptions.push(cx.observe(&icons, |_, _, cx| cx.notify()));
        }
        if let Some(assets) = AssetImageCache::try_global(cx) {
            subscriptions.push(cx.observe(&assets, |_, _, cx| cx.notify()));
        }
        ViewShell::install_global(cx, &view_shell);

        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);

        Self {
            app_store,
            titlebar,
            sidebar,
            view_shell,
            view_router,
            modal_host,
            modal_host_renderer: None,
            focus_handle,
            _subscriptions: subscriptions,
        }
    }

    pub fn app_store(&self) -> &Entity<AppStore> {
        &self.app_store
    }

    pub fn titlebar(&self) -> &Entity<TitleBar> {
        &self.titlebar
    }

    pub fn sidebar(&self) -> &Entity<Sidebar> {
        &self.sidebar
    }

    pub fn view_shell(&self) -> &Entity<ViewShell> {
        &self.view_shell
    }

    pub fn modal_host(&self) -> &Entity<ModalHost> {
        &self.modal_host
    }

    pub fn has_open_modal(&self, cx: &App) -> bool {
        self.app_store.read(cx).navigation.has_open_modal()
    }

    /// 注册视图路由构建器（供 Group 3 / 4 接入具体页面时调用）。
    pub fn register_view_route(
        &mut self,
        route: ViewRoute,
        builder: impl Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement + 'static,
    ) {
        self.view_router.borrow_mut().register(route, builder);
    }

    /// 注入自定义弹窗宿主渲染器（供 Group 5 替换占位弹窗层）。
    pub fn set_modal_host_renderer(
        &mut self,
        renderer: impl Fn(&[OpenModal], &Entity<AppStore>, &mut Window, &mut App) -> AnyElement
            + 'static,
    ) {
        self.modal_host_renderer = Some(Rc::new(renderer));
    }

    /// 读取当前记录的弹窗指令栈（Group 5 完成前供测试与宿主观察）。
    pub fn modal_stack<'a>(&self, cx: &'a App) -> &'a [OpenModal] {
        &self.app_store.read(cx).navigation.modal_stack
    }

    fn render_modal_host_slot(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let stack = self.app_store.read(cx).navigation.modal_stack.clone();
        if stack.is_empty() {
            return None;
        }
        if let Some(renderer) = &self.modal_host_renderer {
            return Some(renderer(&stack, &self.app_store, window, cx));
        }
        Some(self.modal_host.clone().into_any_element())
    }
}

impl Render for MainShellView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toast_store = self.app_store.read(cx).toast_store();
        let modal_overlay = self.render_modal_host_slot(window, cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        v_flex()
            .id("yezi-main-shell")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if this.has_open_modal(cx) {
                    return;
                }
                this.titlebar.update(cx, |tb, cx| {
                    tb.focus_search(window, cx);
                });
            }))
            .relative()
            .size_full()
            .font(ui_font_with_fallbacks(theme.ui_font_family.clone()))
            .bg(palette.bg_canvas)
            .text_color(palette.text_primary)
            .child(self.titlebar.clone())
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.sidebar.clone())
                    .child(self.view_shell.clone()),
            )
            // 弹窗托管层位于主内容上方、`ToastLayer` 下方（GPUI 后子元素绘制在最前）
            .when_some(modal_overlay, |this, modal| this.child(modal))
            .when_some(toast_store, |this, store| {
                this.child(ToastLayer::new(store))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::theme;
    use gpui::{px, size, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    #[gpui::test]
    fn main_shell_mounts_titlebar_sidebar_view_shell_toast_and_modal_slot(cx: &mut TestAppContext) {
        let (store, shell, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            crate::shell::titlebar::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);

            let mut shell_entity = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let s = cx.new(|cx| MainShellView::new(st_win, window, cx));
                    shell_entity = Some(s.clone());
                    cx.new(|cx| Root::new(s, window, cx))
                })
                .unwrap();
            (store, shell_entity.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1280.0), px(860.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Verify ToastLayer and ModalHost slot respond to AppStore updates.
        store.update(&mut vcx, |s, cx| {
            s.emit_toast("Shell mounted", crate::theme::NoticeTone::Info, cx);
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/demo".to_string(),
                    force_refresh: false,
                },
                cx,
            );
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        cx.read(|cx| {
            assert_eq!(shell.read(cx).modal_stack(cx).len(), 1);
        });

        store.update(&mut vcx, |s, cx| {
            s.close_top_modal(cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            assert!(shell.read(cx).modal_stack(cx).is_empty());
        });
    }
}
