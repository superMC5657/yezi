//! 窗口材质：系统支持时侧栏透出桌面，内容列始终实色；不支持时整个窗口不透明。

use gpui::{App, Hsla, WindowBackgroundAppearance};
pub use yezi_core::window_material::WindowMaterial;

use super::YeziPalette;

/// GPUI 的模糊不带底色，侧栏叠一层自己的颜色，桌面杂乱时文字仍然清楚。
const BLUR_TINT: f32 = 0.85;

/// 当前系统和窗口环境能用的材质。
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn detect(_cx: &App) -> WindowMaterial {
    WindowMaterial::detect()
}

/// 当前系统和窗口环境能用的材质。「降低透明度」打开时，系统改为给毛玻璃铺实色，
/// 而 GPUI 会去掉这层底色，所以直接用不透明窗口。
#[cfg(target_os = "macos")]
pub fn detect(_cx: &App) -> WindowMaterial {
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    if workspace.accessibilityDisplayShouldReduceTransparency() {
        WindowMaterial::Opaque
    } else {
        WindowMaterial::detect()
    }
}

/// 当前系统和窗口环境能用的材质。X11 没有通用的模糊接口，只有 Wayland 需要询问合成器。
#[cfg(target_os = "linux")]
pub fn detect(cx: &App) -> WindowMaterial {
    if cx.compositor_name() == "Wayland" && wayland::supports_blur() {
        WindowMaterial::Blur
    } else {
        WindowMaterial::Opaque
    }
}

/// 向 GPUI 申请材质所用的窗口背景。
pub fn window_background(material: WindowMaterial) -> WindowBackgroundAppearance {
    match material {
        WindowMaterial::Opaque => WindowBackgroundAppearance::Opaque,
        WindowMaterial::Mica => WindowBackgroundAppearance::MicaBackdrop,
        WindowMaterial::Vibrancy | WindowMaterial::Blur => WindowBackgroundAppearance::Blurred,
    }
}

/// 侧栏底色。Mica 自带底色，不再叠加。
pub fn sidebar_surface(material: WindowMaterial, palette: &YeziPalette) -> Hsla {
    match material {
        WindowMaterial::Opaque => palette.bg_panel,
        WindowMaterial::Mica => gpui::transparent_black(),
        WindowMaterial::Vibrancy | WindowMaterial::Blur => palette.bg_panel.alpha(BLUR_TINT),
    }
}

/// GPUI 会向 Wayland 合成器申请模糊，但不告知对方是否支持，因此另开一个连接查询。
#[cfg(target_os = "linux")]
mod wayland {
    use wayland_client::{
        globals::{registry_queue_init, GlobalListContents},
        protocol::wl_registry::{self, WlRegistry},
        Connection, Dispatch, QueueHandle, WEnum,
    };
    use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{
        Capability, Event, ExtBackgroundEffectManagerV1,
    };

    const KDE_BLUR_MANAGER: &str = "org_kde_kwin_blur_manager";

    #[derive(Default)]
    struct Probe {
        blur: bool,
    }

    pub fn supports_blur() -> bool {
        probe().unwrap_or_else(|err| {
            log::warn!(target: "app", "wayland blur probe failed: {err}");
            false
        })
    }

    fn probe() -> Result<bool, Box<dyn std::error::Error>> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Probe>(&connection)?;
        // 两个协议都在时 GPUI 只用新协议，这里保持一致
        if globals
            .bind::<ExtBackgroundEffectManagerV1, _, _>(&queue.handle(), 1..=1, ())
            .is_ok()
        {
            let mut probe = Probe::default();
            queue.roundtrip(&mut probe)?;
            return Ok(probe.blur);
        }
        Ok(globals.contents().with_list(|list| {
            list.iter()
                .any(|global| global.interface == KDE_BLUR_MANAGER)
        }))
    }

    impl Dispatch<ExtBackgroundEffectManagerV1, ()> for Probe {
        fn event(
            probe: &mut Self,
            _: &ExtBackgroundEffectManagerV1,
            event: Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let Event::Capabilities { flags } = event {
                probe.blur =
                    matches!(flags, WEnum::Value(flags) if flags.contains(Capability::Blur));
            }
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Probe {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
}
