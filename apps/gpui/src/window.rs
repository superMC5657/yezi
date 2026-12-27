//! 主窗口引导、启动尺寸计算、无边框窗口选项与关闭前尺寸持久化。

use crate::app_runtime::YeziGlobal;
use crate::i18n::Locale;
use crate::shell::{init_keybindings, MainShellView};
use crate::stores::AppStore;
use crate::theme::{
    self,
    material::{self, WindowMaterial},
    YeziTheme,
};
use gpui::{
    point, px, size, transparent_black, App, AppContext as _, Bounds, Context, Render, Styled as _,
    TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowHandle, WindowOptions,
};
use gpui_component::Root;
use yezi_core::runtime::CoreRuntime;
use yezi_core::window_size::{
    startup_size_from_inputs, window_size_to_save, MIN_HEIGHT, MIN_WIDTH,
};

/// 初始化 `gpui-component` 全局组件体系与标题栏/弹窗快捷键。
pub fn init_components(cx: &mut App) {
    gpui_component::init(cx);
    init_keybindings(cx);
    crate::modals::init_keybindings(cx);
}

/// GPUI 已提供逻辑尺寸。没有显示器时传入空工作区，由共享逻辑回退到默认尺寸。
pub fn primary_work_area(cx: &App) -> (f64, f64) {
    cx.primary_display()
        .map(|display| {
            let visible = display.visible_bounds();
            (
                f32::from(visible.size.width) as f64,
                f32::from(visible.size.height) as f64,
            )
        })
        .unwrap_or_default()
}

/// Compute window options from the prepared settings without querying storage.
pub fn compute_main_window_options(
    startup: &yezi_core::services::ShellStartupSettings,
    cx: &App,
) -> WindowOptions {
    main_window_options_for_area(startup, primary_work_area(cx), cx)
}

fn main_window_options_for_area(
    startup: &yezi_core::services::ShellStartupSettings,
    work_area: (f64, f64),
    cx: &App,
) -> WindowOptions {
    let (width, height) = startup_size_from_inputs(
        startup.saved_window_size.as_deref(),
        startup.settings.get("ui_scale").map(String::as_str),
        work_area,
    );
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
        window_background: material::window_background(window_material(cx)),
        ..Default::default()
    }
}

fn window_material(cx: &App) -> WindowMaterial {
    YeziTheme::try_global(cx).map_or_else(WindowMaterial::default, |theme| theme.material)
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

    if let Some(value) = window_size_to_save(logical_size, is_maximized, is_minimized) {
        if let Err(err) = core.settings().save_window_size(&value) {
            log::warn!(target: "app", "save window size failed: {err}");
        }
    }
}

/// 使用自定义根视图构建器打开主窗口，并自动包裹 `gpui_component::Root` 与挂载关闭前尺寸持久化钩子。
pub fn open_main_window_with<V, F>(
    cx: &mut App,
    build_view: F,
) -> gpui::Task<gpui::Result<WindowHandle<Root>>>
where
    V: Render + 'static,
    F: FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
{
    let global = YeziGlobal::global(cx);
    let core = std::sync::Arc::clone(&global.core);
    let options = compute_main_window_options(&global.startup, cx);

    cx.open_window(options, move |window, cx| {
        let core_on_close = std::sync::Arc::clone(&core);
        window.on_window_should_close(cx, move |window, cx| {
            crate::views::settings::storage::commit_focused_directory(window, cx);
            persist_main_window_size(window, &core_on_close);
            true
        });

        let view = cx.new(|cx| build_view(window, cx));
        let has_material = !window_material(cx).is_opaque();
        cx.new(|cx| {
            let root = Root::new(view, window, cx);
            if has_material {
                // `Root` 默认铺满窗口底色，会挡住材质
                root.bg(transparent_black())
            } else {
                root
            }
        })
    })
}

/// 打开主窗口并挂载 [`MainShellView`] 到 `gpui_component::Root`。
pub fn open_main_window(cx: &mut App) -> gpui::Task<gpui::Result<WindowHandle<Root>>> {
    if !cx.has_global::<Locale>() {
        Locale::init(cx, Locale::default());
    }
    if YeziTheme::try_global(cx).is_none() {
        theme::init(cx);
    }
    let app_store = match AppStore::try_global(cx) {
        Some(store) => store,
        None => AppStore::init(cx),
    };

    open_main_window_with(cx, move |window, cx| {
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                theme::motion::sync_with_system(cx);
            }
        })
        .detach();
        MainShellView::new(app_store, window, cx)
    })
}

/// 在测试窗口构建时一并返回需要断言的视图或状态。
#[cfg(test)]
pub(crate) fn test_window<V: Render + 'static, T>(
    cx: &mut gpui::TestAppContext,
    size: gpui::Size<gpui::Pixels>,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> (T, V),
) -> (T, WindowHandle<V>) {
    let mut state = None;
    let handle = cx.open_window(size, |window, cx| {
        let (value, root) = build(window, cx);
        state = Some(value);
        root
    });
    (state.unwrap(), handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::build_tokio_runtime;
    use gpui::{TestAppContext, VisualTestContext, WindowBackgroundAppearance};
    use yezi_core::runtime::BootstrapOptions;
    use yezi_core::window_size::{DEFAULT_HEIGHT, DEFAULT_WIDTH, SAVED_SIZE_KEY};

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
        let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        (dir, tokio, core)
    }

    #[gpui::test]
    fn main_window_options_use_expected_defaults_and_saved_size(cx: &mut TestAppContext) {
        let (_dir, tokio, core) = test_core();

        cx.update(|cx| {
            init_components(cx);
            YeziGlobal::init(cx, std::sync::Arc::clone(&core), tokio);

            let opts = compute_main_window_options(&YeziGlobal::global(cx).startup, cx);
            assert_eq!(
                opts.window_min_size,
                Some(size(px(MIN_WIDTH as f32), px(MIN_HEIGHT as f32)))
            );
            assert_eq!(opts.window_decorations, Some(WindowDecorations::Client));
            assert_eq!(opts.window_background, WindowBackgroundAppearance::Opaque);
            theme::set_window_material(WindowMaterial::Mica, cx);
            assert_eq!(
                compute_main_window_options(&YeziGlobal::global(cx).startup, cx).window_background,
                WindowBackgroundAppearance::MicaBackdrop
            );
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
            let laptop =
                main_window_options_for_area(&YeziGlobal::global(cx).startup, (1440.0, 820.0), cx);
            assert_eq!(
                laptop.window_bounds.unwrap().get_bounds().size,
                size(px(1280.), px(738.))
            );

            // Verify saved size overrides default when present in yezi.db.
            core.state
                .db()
                .unwrap()
                .set_setting(SAVED_SIZE_KEY, "1400x900")
                .unwrap();
            let restored = compute_main_window_options(&crate::prepare_startup(&core), cx);
            assert_eq!(
                restored.window_bounds.unwrap().get_bounds().size,
                size(px(1400.), px(900.))
            );
        });
    }

    #[gpui::test]
    async fn open_main_window_mounts_root_and_persists_size_on_close(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (_dir, tokio, core) = test_core();

        let opening = cx.update(|cx| {
            init_components(cx);
            YeziGlobal::init(cx, std::sync::Arc::clone(&core), tokio);
            open_main_window(cx)
        });
        assert!(cx.windows().is_empty());
        let handle = opening.await.unwrap();
        assert_eq!(cx.windows(), vec![handle.into()]);

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1280.), px(790.)));
        vcx.simulate_resize(size(px(1360.), px(880.)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            assert_eq!(window.viewport_size(), size(px(1360.), px(880.)));
        });
        assert!(vcx.simulate_close());

        core.settings().flush_window_size().unwrap();
        let saved = yezi_core::db::Database::open(core.paths.data_dir.join("yezi.db"))
            .unwrap()
            .get_setting(SAVED_SIZE_KEY)
            .unwrap();
        assert_eq!(saved.as_deref(), Some("1360x880"));
    }
}
