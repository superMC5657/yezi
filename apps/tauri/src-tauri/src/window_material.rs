//! 创建主窗口：系统有可用材质时窗口透明并垫上材质，否则与配置一致，窗口不透明。

use tauri::window::{Effect, EffectsBuilder};
use tauri::{App, Runtime, WebviewWindow, WebviewWindowBuilder};
use yezi_core::window_material::WindowMaterial;
use yezi_core::window_size::MAIN_WINDOW_LABEL;

/// 按 `tauri.conf.json` 创建主窗口。透明与否只能在创建时决定，所以配置里关闭了自动创建。
pub fn create_main_window<R: Runtime>(app: &App<R>) -> tauri::Result<WebviewWindow<R>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_WINDOW_LABEL)
        .ok_or(tauri::Error::WindowNotFound)?;
    let mut builder = WebviewWindowBuilder::from_config(app.handle(), config)?;

    let material = WindowMaterial::detect();
    if let Some(effect) = effect_for(material) {
        // 前端据此让侧栏透出材质（见 `main.tsx`）
        let script = format!("window.__YEZI_WINDOW_MATERIAL__ = '{}';", material.as_str());
        builder = builder
            .transparent(true)
            .effects(EffectsBuilder::new().effect(effect).build())
            .initialization_script(script);
    }
    // 取得窗口所在显示器并完成尺寸适配后再显示，避免先闪出配置里的默认尺寸。
    builder.visible(false).build()
}

/// 材质对应的 Tauri 窗口效果；`None` 表示窗口不透明。Tauri 在 Linux 上没有窗口效果。
fn effect_for(material: WindowMaterial) -> Option<Effect> {
    match material {
        WindowMaterial::Mica => Some(Effect::Mica),
        WindowMaterial::Vibrancy => Some(Effect::Sidebar),
        WindowMaterial::Blur | WindowMaterial::Opaque => None,
    }
}
