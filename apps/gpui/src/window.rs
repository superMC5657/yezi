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
    point, px, size, transparent_black, App, AppContext as _, Bounds, Context, Pixels, Render,
    Styled as _, TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowHandle,
    WindowOptions,
};
use gpui_component::Root;
use yezi_core::runtime::CoreRuntime;
use yezi_core::window_size::{
    startup_size_from_inputs, valid_work_area, window_size_to_save, MIN_HEIGHT, MIN_WIDTH,
};

#[cfg(any(target_os = "linux", test))]
mod linux;

/// 初始化 `gpui-component` 全局组件体系与标题栏/弹窗快捷键。
pub fn init_components(cx: &mut App) {
    gpui_component::init(cx);
    init_keybindings(cx);
    crate::modals::init_keybindings(cx);
}

fn primary_work_area(cx: &App) -> Option<Bounds<Pixels>> {
    let primary = cx.primary_display();
    let visible = primary.as_ref().map(|d| d.visible_bounds());
    #[cfg(target_os = "linux")]
    if let Some([x, y, w, h]) = linux::work_area(
        cx.compositor_name(),
        primary.as_ref().map(|d| f32::from(d.bounds().size.width)),
    ) {
        return Some(Bounds::new(point(px(x), px(y)), size(px(w), px(h))));
    }
    // Wayland 没有主显示器概念。合成器未提供工作区时仍可使用输出的逻辑尺寸。
    display_area(visible, || {
        primary.into_iter().map(|d| d.bounds()).chain(
            cx.displays()
                .into_iter()
                .flat_map(|d| [d.visible_bounds(), d.bounds()]),
        )
    })
}

fn display_area<I: Iterator<Item = Bounds<Pixels>>>(
    primary: Option<Bounds<Pixels>>,
    others: impl FnOnce() -> I,
) -> Option<Bounds<Pixels>> {
    let valid = |area: &Bounds<Pixels>| valid_work_area(logical_size(area.size));
    primary.filter(valid).or_else(|| others().find(valid))
}

fn logical_size(size: gpui::Size<Pixels>) -> (f64, f64) {
    (f32::from(size.width) as f64, f32::from(size.height) as f64)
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
    work_area: Option<Bounds<Pixels>>,
    cx: &App,
) -> WindowOptions {
    let (width, height) = startup_size_from_inputs(
        startup.saved_window_size.as_deref(),
        startup.settings.get("ui_scale").map(String::as_str),
        work_area
            .map(|area| logical_size(area.size))
            .unwrap_or_default(),
    );
    options_at(width, height, work_area, cx)
}

#[cfg(all(test, target_os = "windows"))]
pub fn build_main_window_options(width: f64, height: f64, cx: &App) -> WindowOptions {
    options_at(width, height, primary_work_area(cx), cx)
}

fn options_at(
    width: f64,
    height: f64,
    work_area: Option<Bounds<Pixels>>,
    cx: &App,
) -> WindowOptions {
    let win_size = size(px(width as f32), px(height as f32));
    let min_size = size(px(MIN_WIDTH as f32), px(MIN_HEIGHT as f32));
    // Bounds::centered 会再次缩小窗口，覆盖共享核心在小屏幕上保留的最小尺寸。
    let bounds = match work_area {
        Some(area) => Bounds::centered_at(area.center(), win_size),
        None => Bounds::new(point(px(0.), px(0.)), win_size),
    };

    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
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
    if let Some(value) = size_on_close(
        window.window_bounds(),
        window.viewport_size(),
        window.is_maximized() || window.is_fullscreen(),
    ) {
        if let Err(err) = core.settings().save_window_size(&value) {
            log::warn!(target: "app", "save window size failed: {err}");
        }
    }
}

fn size_on_close(
    bounds: WindowBounds,
    viewport: gpui::Size<Pixels>,
    maximized: bool,
) -> Option<String> {
    // 启动时 WindowBounds 包含客户端阴影。视口只用于识别最小化状态。
    let WindowBounds::Windowed(frame) = bounds else {
        return None;
    };
    let minimized = viewport.width <= px(0.) || viewport.height <= px(0.);
    window_size_to_save(logical_size(frame.size), maximized, minimized)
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

    #[test]
    fn invalid_primary_does_not_hide_a_valid_monitor() {
        let empty = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
        let secondary = Bounds::new(point(px(100.), px(20.)), size(px(1440.), px(820.)));
        assert_eq!(
            display_area(Some(empty), || [empty, secondary].into_iter()),
            Some(secondary)
        );
    }

    #[test]
    fn client_shadow_does_not_shrink_the_saved_window_on_each_launch() {
        let mut saved = "1400x900".to_string();
        for _ in 0..3 {
            let (w, h) = startup_size_from_inputs(Some(&saved), None, (1920., 1080.));
            let bounds = WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(w as f32), px(h as f32)),
            ));
            let inner = size(px(w as f32 - 40.), px(h as f32 - 40.));
            saved = size_on_close(bounds, inner, false).unwrap();
            assert_eq!(saved, "1400x900");
        }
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
            let area = |w, h| Some(Bounds::new(point(px(100.), px(20.)), size(px(w), px(h))));
            let startup = &YeziGlobal::global(cx).startup;
            let laptop = main_window_options_for_area(startup, area(1440., 820.), cx);
            assert_eq!(
                laptop.window_bounds.unwrap().get_bounds(),
                Bounds::new(point(px(180.), px(61.)), size(px(1280.), px(738.)))
            );
            let small = main_window_options_for_area(startup, area(1024., 700.), cx);
            assert_eq!(
                small.window_bounds.unwrap().get_bounds().size,
                size(px(1120.), px(720.))
            );

            // Verify saved size overrides default when present in yezi.db.
            core.state
                .db()
                .unwrap()
                .set_setting(SAVED_SIZE_KEY, "1400x900")
                .unwrap();
            let saved = crate::prepare_startup(&core);
            let restored = compute_main_window_options(&saved, cx);
            let no_display = main_window_options_for_area(&saved, None, cx);
            assert_eq!(
                no_display.window_bounds.unwrap().get_bounds().size,
                size(px(1400.), px(900.))
            );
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
