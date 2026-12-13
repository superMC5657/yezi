//! 应用主窗口壳层 [`MainShellView`]：组装 `TitleBar`、`Sidebar`、`ViewShell`（含 `ViewRouter`）、
//! `ToastLayer` 与 `ModalHost` 弹窗层。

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

/// 主窗口根壳层视图。
pub struct MainShellView {
    app_store: Entity<AppStore>,
    titlebar: Entity<TitleBar>,
    sidebar: Entity<Sidebar>,
    view_shell: Entity<ViewShell>,
    view_router: Rc<RefCell<ViewRouter>>,
    modal_host: Entity<ModalHost>,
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
            crate::frame_trace::count("observe.shell");
            this.view_shell.update(cx, |_, cx| cx.notify());
            cx.notify();
        });
        let sub_sidebar = cx.observe(&sidebar, |_, _, cx| {
            crate::frame_trace::count("observe.shell.sidebar");
            cx.notify();
        });
        let sub_modal = cx.observe(&modal_host, |_, _, cx| {
            crate::frame_trace::count("observe.shell.modal_host");
            cx.notify();
        });
        let mut subscriptions = vec![sub_store, sub_sidebar, sub_modal];

        // `ToastLayer` 是 `RenderOnce`，Toast 自动消失 / 手动关闭只会通知 `ToastStore`，需由壳层转发重绘。
        if let Some(toasts) = app_store.read(cx).toast_store() {
            subscriptions.push(cx.observe(&toasts, |_, _, cx| {
                crate::frame_trace::count("observe.shell.toasts");
                cx.notify();
            }));
        }
        // 图标与资产缓存落盘后重绘壳层（标题栏 / 弹窗层中的图标）。
        if let Some(icons) = IconStore::try_global(cx) {
            subscriptions.push(cx.observe(&icons, |_, _, cx| {
                crate::frame_trace::count("observe.shell.icons");
                cx.notify();
            }));
        }
        if let Some(assets) = AssetImageCache::try_global(cx) {
            subscriptions.push(cx.observe(&assets, |_, _, cx| {
                crate::frame_trace::count("observe.shell.assets");
                cx.notify();
            }));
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

    /// 注册或替换视图路由构建器。
    pub fn register_view_route(
        &mut self,
        route: ViewRoute,
        builder: impl Fn(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement + 'static,
    ) {
        self.view_router.borrow_mut().register(route, builder);
    }

    /// 读取当前记录的弹窗指令栈。
    pub fn modal_stack<'a>(&self, cx: &'a App) -> &'a [OpenModal] {
        &self.app_store.read(cx).navigation.modal_stack
    }

    fn render_modal_host_slot(&self, cx: &App) -> Option<AnyElement> {
        if self.app_store.read(cx).navigation.modal_stack.is_empty() {
            return None;
        }
        Some(self.modal_host.clone().into_any_element())
    }
}

impl Render for MainShellView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frame_trace::count("render.shell");
        let toast_store = self.app_store.read(cx).toast_store();
        let modal_overlay = self.render_modal_host_slot(cx);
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
            .when(crate::frame_trace::enabled(), |this| {
                this.child(
                    gpui::canvas(|_, _, _| (), |_, _, _, _| crate::frame_trace::draw()).absolute(),
                )
            })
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

    #[test]
    fn main_shell_navigating_to_installed_view_fits_1mb_stack() {
        std::thread::Builder::new()
            .name("installed-1mb-stack".to_string())
            .stack_size(1024 * 1024)
            .spawn(|| {
                let cx = TestAppContext::build(gpui::TestDispatcher::new(0), None);
                let (store, handle) = cx.update(|cx| {
                    gpui_component::init(cx);
                    crate::shell::titlebar::init_keybindings(cx);
                    Locale::init(cx, Locale::ZhCn);
                    theme::init(cx);
                    let store = AppStore::init(cx);
                    store.update(cx, |s, cx| {
                        s.library
                            .set_installed_apps(vec![yezi_core::models::InstalledApp {
                                app_id: "acme/tool".to_string(),
                                app_name: "Tool".to_string(),
                                version: "1.0.0".to_string(),
                                version_source: yezi_core::models::VersionSource::Manual,
                                installed_at: 1000,
                                install_method: "portable_zip".to_string(),
                                install_scope: None,
                                install_path: "C:\\Apps\\Tool.exe".to_string(),
                                asset_name: "Tool.zip".to_string(),
                                asset_sha256: String::new(),
                                uninstall_command: None,
                                icon: None,
                                icon_bg: None,
                            }]);
                        s.library.updates = vec![yezi_core::models::UpdateItem {
                            app_id: "acme/tool".to_string(),
                            app_name: "Tool".to_string(),
                            current_version: "1.0.0".to_string(),
                            latest_version: "1.1.0".to_string(),
                            changelog: "Bug fixes".to_string(),
                            icon: None,
                            icon_bg: None,
                        }];
                        cx.notify();
                    });

                    let st_win = store.clone();
                    let handle = cx
                        .open_window(Default::default(), |window, cx| {
                            let s = cx.new(|cx| MainShellView::new(st_win, window, cx));
                            cx.new(|cx| Root::new(s, window, cx))
                        })
                        .unwrap();
                    (store, handle)
                });

                let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
                vcx.simulate_resize(size(px(1280.0), px(860.0)));
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });

                store.update(&mut vcx, |s, cx| {
                    s.navigate(crate::stores::ViewType::Installed, cx);
                });
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            })
            .expect("spawn 1 MiB stack thread")
            .join()
            .expect("InstalledView should render within a 1 MiB stack");
    }
}
