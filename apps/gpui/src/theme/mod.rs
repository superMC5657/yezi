//! YeZi Linear D4 主题系统：`YeziTheme` 全局状态、`gpui_component::Theme` 同步覆写与系统外观监听。

pub mod palette;
pub mod scale;

#[cfg(test)]
mod tests;

pub use palette::{
    NoticeColors, NoticeTone, YeziPalette, YeziRadii, DEFAULT_ICON_BG, RADIUS_DIALOG, RADIUS_LG,
    RADIUS_MD, RADIUS_PILL, RADIUS_SM, RADIUS_XL, RADIUS_XS,
};
pub use scale::{
    apply_window_rem_size, platform_mono_fonts, platform_ui_fonts, rem_size_for,
    resolve_mono_font_family, resolve_ui_font_family, ui_font_fallbacks, FontScale, UiScale,
    YeziTypography, BASE_FONT_BASE, BASE_FONT_LG, BASE_FONT_MD, BASE_FONT_SM, BASE_FONT_XL,
    BASE_FONT_XS, DEFAULT_REM_SIZE, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_REGULAR, FONT_WEIGHT_SEMIBOLD,
    LINUX_UI_FONTS, MACOS_UI_FONTS, MONO_FONTS, WINDOWS_UI_FONTS,
};

use crate::app_runtime::YeziGlobal;
use gpui::{px, App, Global, SharedString, Subscription, Window, WindowAppearance, WindowHandle};
use gpui_component::highlighter::HighlightTheme;
use gpui_component::{Theme, ThemeMode};

const SETTING_KEY_THEME: &str = "theme";
const SETTING_KEY_UI_SCALE: &str = "ui_scale";
const SETTING_KEY_FONT_SIZE: &str = "font_size";

/// 用户主题偏好设置（对应 SQLite `user_settings.theme`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemePreference {
    /// 从设置字符串解析主题偏好（`light` / `dark` / `system`，其余回落 `System`）。
    pub fn from_setting(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("light") => Self::Light,
            Some("dark") => Self::Dark,
            _ => Self::System,
        }
    }

    /// 转为持久化设置值。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    /// 结合系统外观解析实际生效的 `ThemeMode`。
    pub fn resolve_mode(self, appearance: WindowAppearance) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::System => ThemeMode::from(appearance),
        }
    }
}

/// 挂在 GPUI 全局上下文上的 YeZi D4 设计系统状态。
#[derive(Debug, Clone, PartialEq)]
pub struct YeziTheme {
    pub preference: ThemePreference,
    pub mode: ThemeMode,
    pub palette: YeziPalette,
    pub ui_scale: UiScale,
    pub font_scale: FontScale,
    pub typography: YeziTypography,
    pub radii: YeziRadii,
    pub ui_font_family: SharedString,
    pub mono_font_family: SharedString,
}

impl Global for YeziTheme {}

impl YeziTheme {
    /// 读取已注册的全局 `YeziTheme`。
    #[inline(always)]
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// 尝试读取全局 `YeziTheme`（未初始化前返回 `None`）。
    #[inline(always)]
    pub fn try_global(cx: &App) -> Option<&Self> {
        cx.try_global::<Self>()
    }

    /// 当前实际渲染模式是否为深色。
    #[inline(always)]
    pub fn is_dark(&self) -> bool {
        self.mode.is_dark()
    }

    /// GPUI 已将系统 DPI 换算为逻辑像素。固定尺寸仅乘应用缩放。
    pub fn space(&self, base: f32) -> gpui::Pixels {
        gpui::px(base * self.ui_scale.factor())
    }

    /// 文本控件为大字号预留行高，小字号仍保留原命中区。
    pub fn control(&self, base: f32) -> gpui::Pixels {
        self.space(base) * self.font_scale.factor().max(1.0)
    }

    /// 返回当前 `ui_scale` 对应的窗口 `rem_size`。
    #[inline(always)]
    pub fn rem_size(&self) -> gpui::Pixels {
        self.typography.rem_size
    }

    /// 将当前缩放的 `rem_size` 应用到指定窗口。
    pub fn apply_to_window(&self, window: &mut Window) {
        self.typography.apply_to_window(window);
    }
}

fn read_db_settings(cx: &App) -> (ThemePreference, UiScale, FontScale) {
    let Some(global) = YeziGlobal::try_global(cx) else {
        return (
            ThemePreference::default(),
            UiScale::default(),
            FontScale::default(),
        );
    };
    let Ok(db) = global.core.state.db() else {
        return (
            ThemePreference::default(),
            UiScale::default(),
            FontScale::default(),
        );
    };

    let theme_pref = db.get_setting(SETTING_KEY_THEME).ok().flatten();
    let ui_scale = db.get_setting(SETTING_KEY_UI_SCALE).ok().flatten();
    let font_size = db.get_setting(SETTING_KEY_FONT_SIZE).ok().flatten();

    (
        ThemePreference::from_setting(theme_pref.as_deref()),
        UiScale::from_setting(ui_scale.as_deref()),
        FontScale::from_setting(font_size.as_deref()),
    )
}

fn build_yezi_theme(
    preference: ThemePreference,
    ui_scale: UiScale,
    font_scale: FontScale,
    appearance: WindowAppearance,
    ui_font_family: SharedString,
    mono_font_family: SharedString,
) -> YeziTheme {
    let mode = preference.resolve_mode(appearance);
    YeziTheme {
        preference,
        mode,
        palette: YeziPalette::for_mode(mode),
        ui_scale,
        font_scale,
        typography: YeziTypography::for_scales(ui_scale, font_scale),
        radii: YeziRadii::default(),
        ui_font_family,
        mono_font_family,
    }
}

fn sync_gpui_component_theme(yezi: &YeziTheme, window: Option<&mut Window>, cx: &mut App) {
    if !cx.has_global::<Theme>() {
        gpui_component::init(cx);
    }

    // 先切换模式再在第二次更新中写入 D4 色盘，避免 `Theme::edit` 内的 `apply_config` 覆盖自定义颜色。
    if Theme::global(cx).mode != yezi.mode {
        Theme::change(yezi.mode, None, cx);
    }

    let colors = yezi.palette.to_theme_color();
    let highlight_theme = if yezi.is_dark() {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };

    Theme::update(cx, |theme| {
        theme.colors = colors;
        theme.highlight_theme = highlight_theme;
        theme.font_family = yezi.ui_font_family.clone();
        theme.mono_font_family = yezi.mono_font_family.clone();
        theme.font_size = yezi.typography.rem_size;
        theme.mono_font_size = yezi.typography.base;
        theme.radius = yezi.radii.md;
        theme.radius_lg = yezi.radii.lg;
        theme.window_radius = px(0.0);
        theme.shadow = !yezi.is_dark();
    });

    if let Some(window) = window {
        yezi.apply_to_window(window);
    } else {
        let rem_size = yezi.rem_size();
        for handle in cx.windows() {
            let _ = handle.update(cx, |_, window, _| {
                window.set_rem_size(rem_size);
            });
        }
    }
}

fn apply_state(
    preference: ThemePreference,
    ui_scale: UiScale,
    font_scale: FontScale,
    appearance: WindowAppearance,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let (ui_font_family, mono_font_family) = if let Some(existing) = YeziTheme::try_global(cx) {
        (
            existing.ui_font_family.clone(),
            existing.mono_font_family.clone(),
        )
    } else {
        (resolve_ui_font_family(cx), resolve_mono_font_family(cx))
    };

    let yezi = build_yezi_theme(
        preference,
        ui_scale,
        font_scale,
        appearance,
        ui_font_family,
        mono_font_family,
    );
    cx.set_global(yezi.clone());
    sync_gpui_component_theme(&yezi, window, cx);
}

/// 初始化全局 `YeziTheme` 并把 Linear D4 设计令牌同步进 `gpui_component::Theme`。
pub fn init(cx: &mut App) {
    let (preference, ui_scale, font_scale) = read_db_settings(cx);
    let appearance = cx.window_appearance();
    apply_state(preference, ui_scale, font_scale, appearance, None, cx);
}

/// 从 `YeziGlobal` 数据库设置重新同步当前主题与缩放配置。
pub fn sync_from_settings(cx: &mut App, window: Option<&mut Window>) {
    let (preference, ui_scale, font_scale) = read_db_settings(cx);
    let appearance = window
        .as_ref()
        .map(|w| w.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    apply_state(preference, ui_scale, font_scale, appearance, window, cx);
}

/// 切换 `ThemePreference`（`Light` / `Dark` / `System`）并即时同步 `gpui_component::Theme`。
pub fn set_theme_preference(
    preference: ThemePreference,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let (ui_scale, font_scale) = YeziTheme::try_global(cx)
        .map(|t| (t.ui_scale, t.font_scale))
        .unwrap_or_default();
    let appearance = window
        .as_ref()
        .map(|w| w.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    apply_state(preference, ui_scale, font_scale, appearance, window, cx);
}

/// 切换 `UiScale`（`100` / `110` / `125` / `150`）并更新 `window.set_rem_size` 与字阶。
pub fn set_ui_scale(ui_scale: UiScale, window: Option<&mut Window>, cx: &mut App) {
    let (preference, font_scale) = YeziTheme::try_global(cx)
        .map(|t| (t.preference, t.font_scale))
        .unwrap_or_default();
    let appearance = window
        .as_ref()
        .map(|w| w.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    apply_state(preference, ui_scale, font_scale, appearance, window, cx);
}

/// 切换 `FontScale`（`12|small` / `14|standard` / `16|18|20|medium|large`）并同步字阶。
pub fn set_font_scale(font_scale: FontScale, window: Option<&mut Window>, cx: &mut App) {
    let (preference, ui_scale) = YeziTheme::try_global(cx)
        .map(|t| (t.preference, t.ui_scale))
        .unwrap_or_default();
    let appearance = window
        .as_ref()
        .map(|w| w.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    apply_state(preference, ui_scale, font_scale, appearance, window, cx);
}

/// 一次性应用完整主题与排版缩放设置。
pub fn apply_theme_settings(
    preference: ThemePreference,
    ui_scale: UiScale,
    font_scale: FontScale,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let appearance = window
        .as_ref()
        .map(|w| w.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    apply_state(preference, ui_scale, font_scale, appearance, window, cx);
}

/// 响应指定系统外观值：仅当 `preference == ThemePreference::System` 时跟随刷新色盘。
pub fn sync_system_appearance_with(
    appearance: WindowAppearance,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let Some(current) = YeziTheme::try_global(cx).cloned() else {
        return;
    };
    if current.preference != ThemePreference::System {
        return;
    }
    let next_mode = current.preference.resolve_mode(appearance);
    if next_mode == current.mode {
        return;
    }
    apply_state(
        current.preference,
        current.ui_scale,
        current.font_scale,
        appearance,
        window,
        cx,
    );
}

/// 响应系统外观变更：仅当 `preference == ThemePreference::System` 时跟随窗口外观刷新色盘。
pub fn handle_window_appearance_change(window: &mut Window, cx: &mut App) {
    let appearance = window.appearance();
    sync_system_appearance_with(appearance, Some(window), cx);
}

/// 同步当前窗口的 `rem_size`、初始系统外观，并注册 `window.observe_window_appearance` 监听。
pub fn observe_window(window: &mut Window, cx: &mut App) -> Subscription {
    if let Some(current) = YeziTheme::try_global(cx).cloned() {
        if current.preference == ThemePreference::System {
            let appearance = window.appearance();
            apply_state(
                current.preference,
                current.ui_scale,
                current.font_scale,
                appearance,
                Some(window),
                cx,
            );
        } else {
            current.apply_to_window(window);
        }
    }

    window.observe_window_appearance(|window, cx| {
        handle_window_appearance_change(window, cx);
    })
}

/// 为已打开的主窗口挂载 `rem_size` 同步与系统外观实时监听。
pub fn attach_window<V: 'static>(handle: &WindowHandle<V>, cx: &mut App) {
    let _ = handle.update(cx, |_, window, cx| {
        observe_window(window, cx).detach();
    });
}
