//! 主窗口引导、启动尺寸计算、无边框窗口选项与关闭前尺寸持久化。

use crate::app_runtime::YeziGlobal;
use gpui::{
    div, point, px, size, App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, TitlebarOptions, Window, WindowBounds,
    WindowControlArea, WindowDecorations, WindowHandle, WindowOptions,
};
use gpui_component::Root;
use yezi_core::runtime::CoreRuntime;
use yezi_core::window_size::{
    compute_startup_window_size, persist_window_size, DEFAULT_HEIGHT, DEFAULT_WIDTH, MIN_HEIGHT,
    MIN_WIDTH,
};

/// 最小占位根视图（Group 2 Issue 06 将其替换为完整 `AppShell`）。
pub struct BootstrapShellView;

impl Render for BootstrapShellView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(38.))
                    .w_full()
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .window_control_area(WindowControlArea::Drag)
                    .child(format!("YeZi v{}", env!("CARGO_PKG_VERSION"))),
            )
            .child(div().flex_1().min_h_0())
    }
}

/// 初始化 `gpui-component` 全局组件体系。
pub fn init_components(cx: &mut App) {
    gpui_component::init(cx);
}

/// 读取主显示器可用工作区逻辑尺寸（排除任务栏/Dock）；无可用显示器时回退默认尺寸。
pub fn primary_work_area(cx: &App) -> (f64, f64) {
    cx.primary_display()
        .map(|display| {
            let visible = display.visible_bounds();
            (
                f32::from(visible.size.width) as f64,
                f32::from(visible.size.height) as f64,
            )
        })
        .unwrap_or((DEFAULT_WIDTH, DEFAULT_HEIGHT))
}

/// 根据 SQLite `window_size` / `ui_scale` 与当前屏幕工作区生成主窗口 `WindowOptions`。
pub fn compute_main_window_options(core: &CoreRuntime, cx: &App) -> WindowOptions {
    let work_area = primary_work_area(cx);
    let (width, height) = core
        .state
        .db()
        .map(|db| compute_startup_window_size(&db, work_area))
        .unwrap_or((DEFAULT_WIDTH, DEFAULT_HEIGHT));
    build_main_window_options(width, height, cx)
}

/// 按给定逻辑宽高构造居中、无边框（`WindowDecorations::Client`）、最小 `1120×720` 的 `WindowOptions`。
pub fn build_main_window_options(width: f64, height: f64, cx: &App) -> WindowOptions {
    let win_size = size(px(width as f32), px(height as f32));
    let min_size = size(px(MIN_WIDTH as f32), px(MIN_HEIGHT as f32));

    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, win_size, cx))),
        titlebar: Some(TitlebarOptions {
            title: Some("YeZi".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(12.), px(12.))),
        }),
        window_min_size: Some(min_size),
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}

/// 从当前 `Window` 采样逻辑尺寸与最大化/最小化状态并写入 `window_size` 设置。
pub fn persist_main_window_size(window: &Window, core: &CoreRuntime) {
    let inner_bounds = window.inner_window_bounds();
    let is_maximized = window.is_maximized()
        || window.is_fullscreen()
        || !matches!(inner_bounds, WindowBounds::Windowed(_));
    let viewport = window.viewport_size();
    let is_minimized = viewport.width <= px(0.) || viewport.height <= px(0.);
    let bounds_size = inner_bounds.get_bounds().size;
    let logical_size = (
        f32::from(bounds_size.width) as f64,
        f32::from(bounds_size.height) as f64,
    );

    if let Ok(db) = core.state.db() {
        persist_window_size(&db, logical_size, is_maximized, is_minimized);
    }
}

/// 使用自定义根视图构建器打开主窗口，并自动包裹 `gpui_component::Root` 与挂载关闭前尺寸持久化钩子。
pub fn open_main_window_with<V, F>(cx: &mut App, build_view: F) -> gpui::Result<WindowHandle<Root>>
where
    V: Render + 'static,
    F: FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
{
    let core = std::sync::Arc::clone(&YeziGlobal::global(cx).core);
    let options = compute_main_window_options(&core, cx);

    let handle = cx.open_window(options, move |window, cx| {
        let core_on_close = std::sync::Arc::clone(&core);
        window.on_window_should_close(cx, move |window, _cx| {
            persist_main_window_size(window, &core_on_close);
            true
        });

        let view: Entity<V> = cx.new(|cx| build_view(window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    })?;

    Ok(handle)
}

/// 打开默认主窗口（当前为最小占位视图，后续由 Issue 06 切换为完整 `AppShell`）。
pub fn open_main_window(cx: &mut App) -> gpui::Result<WindowHandle<Root>> {
    open_main_window_with(cx, |_, _| BootstrapShellView)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::{bootstrap_core, build_tokio_runtime};
    use gpui::{TestAppContext, VisualTestContext};
    use yezi_core::runtime::BootstrapOptions;
    use yezi_core::window_size::SAVED_SIZE_KEY;

    fn test_core() -> (
        tempfile::TempDir,
        std::sync::Arc<tokio::runtime::Runtime>,
        std::sync::Arc<CoreRuntime>,
    ) {
        let tokio = build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = bootstrap_core(&tokio, opts).unwrap();
        (dir, tokio, core)
    }

    #[gpui::test]
    fn main_window_options_use_expected_defaults_and_saved_size(cx: &mut TestAppContext) {
        let (_dir, tokio, core) = test_core();

        cx.update(|cx| {
            init_components(cx);
            YeziGlobal::init(cx, std::sync::Arc::clone(&core), tokio);

            let opts = compute_main_window_options(&core, cx);
            assert_eq!(
                opts.window_min_size,
                Some(size(px(MIN_WIDTH as f32), px(MIN_HEIGHT as f32)))
            );
            assert_eq!(opts.window_decorations, Some(WindowDecorations::Client));
            let titlebar = opts.titlebar.as_ref().expect("titlebar options");
            assert!(titlebar.appears_transparent);
            assert_eq!(
                titlebar.traffic_light_position,
                Some(point(px(12.), px(12.)))
            );
            let bounds = opts.window_bounds.expect("window_bounds").get_bounds();
            assert_eq!(
                bounds.size,
                size(px(DEFAULT_WIDTH as f32), px(DEFAULT_HEIGHT as f32))
            );

            // Verify saved size overrides default when present in yezi.db.
            core.state
                .db()
                .unwrap()
                .set_setting(SAVED_SIZE_KEY, "1400x900")
                .unwrap();
            let restored = compute_main_window_options(&core, cx);
            assert_eq!(
                restored.window_bounds.unwrap().get_bounds().size,
                size(px(1400.), px(900.))
            );
        });
    }

    #[gpui::test]
    fn open_main_window_mounts_root_and_persists_size_on_close(cx: &mut TestAppContext) {
        let (_dir, tokio, core) = test_core();

        let handle = cx.update(|cx| {
            init_components(cx);
            YeziGlobal::init(cx, std::sync::Arc::clone(&core), tokio);
            open_main_window(cx).unwrap()
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1360.), px(880.)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            assert_eq!(window.viewport_size(), size(px(1360.), px(880.)));
            persist_main_window_size(window, &core);
        });

        let saved = core
            .state
            .db()
            .unwrap()
            .get_setting(SAVED_SIZE_KEY)
            .unwrap();
        assert_eq!(saved.as_deref(), Some("1360x880"));
    }
}
