//! 应用主窗口壳层 [`MainShellView`]：组装 `TitleBar`、`Sidebar`、`ViewShell`（含 `ViewRouter`）、
//! `ToastLayer` 与 `ModalHost` 弹窗层。

use crate::components::ToastLayer;
use crate::modals::ModalHost;
use crate::shell::sidebar::Sidebar;
use crate::shell::sidebar_resize::{resize_handle, resize_overlay};
use crate::shell::titlebar::{FocusSearch, TitleBar, TITLEBAR_HEIGHT};
use crate::shell::window_controls::NativeControls;
use crate::stores::{AppStore, OpenModal};
use crate::theme::motion::slide_to;
use crate::theme::scale::ui_font_with_fallbacks;
use crate::theme::YeziTheme;
use crate::views::{ViewRoute, ViewRouter, ViewShell};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnimationExt as _, AnyElement, App,
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SpringPlayback, StyleRefinement, Styled as _, Window,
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
    review: Entity<super::uninstall_review::ReviewLayer>,
    focus_handle: FocusHandle,
    toast_layer: Option<Entity<ToastLayer>>,
    _appearance: [gpui::Subscription; 2],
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

        titlebar.update(cx, |tb, _| tb.bind_sidebar(&sidebar));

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

        let review =
            cx.new(|cx| super::uninstall_review::ReviewLayer::new(app_store.clone(), window, cx));
        let toast_layer = app_store
            .read(cx)
            .toast_store()
            .map(|store| cx.new(|cx| ToastLayer::new(store, cx)));
        // 语言、配色与字体缩放都会改变所有区域，但未必改变布局边界。
        let appearance = [
            cx.observe_global_in::<crate::i18n::Locale>(window, |_, window, _| window.refresh()),
            cx.observe_global_in::<YeziTheme>(window, |_, window, _| window.refresh()),
        ];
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
            review,
            focus_handle,
            toast_layer,
            _appearance: appearance,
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

    #[cfg(test)]
    pub(crate) fn window_control_at(
        &self,
        position: gpui::Point<gpui::Pixels>,
        window: &Window,
        cx: &App,
    ) -> Option<gpui::WindowControlArea> {
        [
            self.sidebar.read(cx).window_controls(),
            self.titlebar.read(cx).window_controls(),
        ]
        .into_iter()
        .find_map(|controls| controls.at(position, window))
    }

    pub fn has_open_modal(&self, cx: &App) -> bool {
        let store = self.app_store.read(cx);
        store.navigation.has_open_modal() || !store.library.uninstall_reviews.is_empty()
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
}

impl Render for MainShellView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frame_trace::count("render.shell");
        let theme = YeziTheme::global(cx);
        let sidebar = self.sidebar.read(cx);
        let sidebar_width = sidebar.width() * theme.ui_scale.factor();
        let resizing = sidebar.is_resizing();
        let resizable = !sidebar.is_collapsed();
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
            .font_features(crate::components::count_badge::tabular_nums())
            .text_size(theme.typography.base)
            .line_height(relative(1.5))
            .text_color(palette.text_primary)
            .when(crate::frame_trace::enabled(), |this| {
                this.child(
                    gpui::canvas(|_, _, _| (), |_, _, _, _| crate::frame_trace::draw()).absolute(),
                )
            })
            .child(NativeControls::layer(vec![
                self.sidebar.read(cx).window_controls().clone(),
                self.titlebar.read(cx).window_controls().clone(),
            ]))
            // 全高侧栏 + 右侧内容列（标题栏在上，视图在下）。两列各自铺底，窗口材质只从侧栏透出
            .child(
                h_flex()
                    .size_full()
                    .items_start()
                    // 侧栏内容立即按目标宽度布局，外框滑动到位并裁切多出的部分
                    .child(
                        div()
                            .h_full()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .bg(theme.sidebar_surface())
                            .child(
                                self.sidebar.clone().cached(
                                    StyleRefinement::default()
                                        .w(sidebar_width)
                                        .h_full()
                                        .flex_shrink_0(),
                                ),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .right_0()
                                    .bottom_0()
                                    .w(px(1.0))
                                    .bg(palette.border_subtle),
                            )
                            .when(resizable, |frame| {
                                frame.child(resize_handle(&self.sidebar, cx))
                            })
                            .with_spring(
                                "yezi-sidebar-width",
                                // 拖动时直接跟手，折叠、复位等其余变化才滑动
                                slide_to(sidebar_width).playback(if resizing {
                                    SpringPlayback::Completed
                                } else {
                                    SpringPlayback::Running
                                }),
                                |frame, width| frame.w(width),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(palette.bg_canvas)
                            .child(
                                self.titlebar.clone().cached(
                                    StyleRefinement::default()
                                        .w_full()
                                        .h(theme.space(TITLEBAR_HEIGHT))
                                        .flex_shrink_0(),
                                ),
                            )
                            .child(
                                self.view_shell
                                    .clone()
                                    .cached(StyleRefinement::default().flex_1().min_h_0().w_full()),
                            ),
                    ),
            )
            // Keep the host attached above content and below review/toasts. Its empty
            // render is an inert div; the host can invalidate itself without shell notify.
            .child(
                self.modal_host
                    .clone()
                    .cached(StyleRefinement::default().absolute().inset_0().size_full()),
            )
            .child(self.review.clone())
            .children(self.toast_layer.clone())
            .when(resizing, |shell| shell.child(resize_overlay(&self.sidebar)))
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
        let ((store, shell), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                crate::shell::titlebar::init_keybindings(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);

                let st_win = store.clone();

                let s = cx.new(|cx| MainShellView::new(st_win, window, cx));

                ((store, s.clone()), Root::new(s, window, cx))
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
    fn main_shell_navigation_search_and_detail_fit_1mb_stack() {
        std::thread::Builder::new()
            .name("shell-1mb-stack".to_string())
            .stack_size(1024 * 1024)
            .spawn(|| {
                let mut cx = TestAppContext::build(gpui::TestDispatcher::new(0), None);
                let (store, handle) =
                    crate::window::test_window(&mut cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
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
                            s.library
                                .replace_updates(vec![yezi_core::models::UpdateItem {
                                    release_target: None,
                                    app_id: "acme/tool".to_string(),
                                    app_name: "Tool".to_string(),
                                    current_version: "1.0.0".to_string(),
                                    latest_version: "1.1.0".to_string(),
                                    changelog: "Bug fixes".to_string(),
                                    icon: None,
                                    icon_bg: None,
                                }
                                .into()]);
                            cx.notify();
                        });

                        let st_win = store.clone();

                        let s = cx.new(|cx| MainShellView::new(st_win, window, cx));

                        (store, Root::new(s, window, cx))
                    });

                let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
                vcx.simulate_resize(size(px(1280.0), px(860.0)));
                for view in crate::stores::VIEW_TYPES {
                    store.update(&mut vcx, |s, cx| s.navigate(view, cx));
                    vcx.update(|window, cx| {
                        assert_eq!(store.read(cx).current_view(), view);
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                }
                store.update(&mut vcx, |s, cx| {
                    s.navigate(crate::stores::ViewType::Home, cx);
                    s.set_search_query("tool", cx);
                });
                vcx.update(|window, cx| {
                    assert_eq!(ViewRoute::from_store(store.read(cx)), ViewRoute::HomeSearch);
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
                store.update(&mut vcx, |s, cx| {
                    s.open_modal(
                        OpenModal::AppDetail {
                            app_id: "acme/tool".into(),
                            force_refresh: false,
                        },
                        cx,
                    );
                });
                vcx.update(|window, cx| {
                    assert_eq!(store.read(cx).navigation.modal_stack.len(), 1);
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            })
            .expect("spawn 1 MiB stack thread")
            .join()
            .expect("shell should render within a 1 MiB stack");
    }
}
