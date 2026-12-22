//! 排版字体家族、字重标准、字阶与 `ui_scale` / `font_size` 缩放体系。

use gpui::{font, px, App, Font, FontFallbacks, FontWeight, Pixels, SharedString, Window};
use yezi_core::window_size::ui_zoom_factor;

/// 字重标准：仅使用常规、中等、半粗三档，禁止 700+ 粗体。
pub const FONT_WEIGHT_REGULAR: FontWeight = FontWeight(400.0);
/// 控件与标签的字重。Windows 用常规体：中文回退到微软雅黑，它只有常规与粗体，
/// 系统会把两者之间的字重一律匹配成粗体，使所有标签都像标题。
pub const FONT_WEIGHT_MEDIUM: FontWeight = FontWeight(if cfg!(windows) { 400.0 } else { 510.0 });
pub const FONT_WEIGHT_SEMIBOLD: FontWeight = FontWeight(590.0);

/// Windows 平台无衬线主字体与中文回退栈。
pub const WINDOWS_UI_FONTS: &[&str] = &[
    "Inter",
    "Segoe UI Variable Text",
    "Segoe UI Variable",
    "Segoe UI",
    "Microsoft YaHei UI",
];
/// macOS 平台无衬线主字体与中文回退栈。
pub const MACOS_UI_FONTS: &[&str] = &["Inter", ".AppleSystemUIFont", "PingFang SC"];
/// Linux 平台无衬线主字体与中文回退栈。
pub const LINUX_UI_FONTS: &[&str] = &["Inter", "Noto Sans CJK SC", "Noto Sans"];
/// 跨平台等宽字体候选栈。
pub const MONO_FONTS: &[&str] = &[
    "Cascadia Code",
    "SF Mono",
    "Consolas",
    "DejaVu Sans Mono",
    "Courier New",
];

/// GPUI 虚拟系统字体名，作为所有平台缺省回退兜底以避免文本布局 panic。
const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// 基准字体阶梯（px，对应 `font_size = 14 / standard` 且 `ui_scale = 100`）。
pub const BASE_FONT_XS: f32 = 11.0;
pub const BASE_FONT_SM: f32 = 12.0;
pub const BASE_FONT_BASE: f32 = 13.0;
pub const BASE_FONT_MD: f32 = 14.0;
pub const BASE_FONT_LG: f32 = 16.0;
pub const BASE_FONT_XL: f32 = 18.0;
pub const BASE_FONT_2XL: f32 = 22.0;

/// GPUI 窗口基准 `rem` 尺寸（px）。
pub const DEFAULT_REM_SIZE: f32 = 16.0;

/// 返回当前目标操作系统的主界面字体候选列表。
pub const fn platform_ui_fonts() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        WINDOWS_UI_FONTS
    } else if cfg!(target_os = "macos") {
        MACOS_UI_FONTS
    } else {
        LINUX_UI_FONTS
    }
}

/// 返回等宽字体候选列表（`Cascadia Code` / `SF Mono` / `Consolas` 等）。
pub const fn platform_mono_fonts() -> &'static [&'static str] {
    MONO_FONTS
}

/// 构造包含系统中文回退字体在内的 `FontFallbacks`。
pub fn ui_font_fallbacks() -> FontFallbacks {
    FontFallbacks::from_fonts(
        platform_ui_fonts()
            .iter()
            .map(|name| (*name).to_string())
            .collect(),
    )
}

/// 运行期界面默认字体：首选 `family`，并挂载系统中文回退栈，供窗口根元素 `.font(...)` 使用。
pub fn ui_font_with_fallbacks(family: SharedString) -> Font {
    Font {
        fallbacks: Some(ui_font_fallbacks()),
        ..font(family)
    }
}

fn first_installed_font(candidates: &[&str], installed: &[String], fallback: &str) -> SharedString {
    candidates
        .iter()
        .copied()
        .find(|candidate| installed.iter().any(|name| name == candidate))
        .unwrap_or(fallback)
        .to_string()
        .into()
}

/// 从已安装系统字体中选择当前平台的首选无衬线字体；未找到时回退到 `.SystemUIFont`。
pub fn resolve_ui_font_family(cx: &App) -> SharedString {
    let installed = cx.text_system().all_font_names();
    first_installed_font(platform_ui_fonts(), &installed, SYSTEM_UI_FONT)
}

/// 从已安装系统字体中选择当前平台的首选等宽字体；未找到时回退到 `.SystemUIFont`。
pub fn resolve_mono_font_family(cx: &App) -> SharedString {
    let installed = cx.text_system().all_font_names();
    first_installed_font(platform_mono_fonts(), &installed, SYSTEM_UI_FONT)
}

/// 字体缩放档位（映射 `font_size` 设置的像素值与语义名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FontScale {
    Small,
    #[default]
    Standard,
    Large,
}

impl FontScale {
    /// 解析 `font_size` 设置字符串（`12|small => 0.86`, `14|standard => 1.0`, `16|18|20|medium|large => 1.14`）。
    pub fn from_setting(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("12" | "small") => Self::Small,
            Some("16" | "18" | "20" | "medium" | "large") => Self::Large,
            _ => Self::Standard,
        }
    }

    /// 返回对应的字体缩放倍率。
    pub const fn factor(self) -> f32 {
        match self {
            Self::Small => 0.86,
            Self::Standard => 1.0,
            Self::Large => 1.14,
        }
    }

    /// 返回持久化到设置的规范字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Small => "12",
            Self::Standard => "14",
            Self::Large => "16",
        }
    }
}

/// 界面缩放档位（与 `yezi_core::window_size::ui_zoom_factor` 完全同口径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UiScale {
    #[default]
    Scale100,
    Scale110,
    Scale125,
    Scale150,
}

impl UiScale {
    /// 解析 `ui_scale` 设置值；未知值或 `None` 归一化为 `100`（`1.0`）。
    pub fn from_setting(raw: Option<&str>) -> Self {
        let factor = ui_zoom_factor(raw);
        if (factor - 1.1).abs() < 1e-6 {
            Self::Scale110
        } else if (factor - 1.25).abs() < 1e-6 {
            Self::Scale125
        } else if (factor - 1.5).abs() < 1e-6 {
            Self::Scale150
        } else {
            Self::Scale100
        }
    }

    /// 返回界面缩放 `f32` 倍率。
    pub const fn factor(self) -> f32 {
        match self {
            Self::Scale100 => 1.0,
            Self::Scale110 => 1.1,
            Self::Scale125 => 1.25,
            Self::Scale150 => 1.5,
        }
    }

    /// 返回与 `yezi_core::window_size::ui_zoom_factor` 一致的 `f64` 倍率。
    pub const fn factor_f64(self) -> f64 {
        match self {
            Self::Scale100 => 1.0,
            Self::Scale110 => 1.1,
            Self::Scale125 => 1.25,
            Self::Scale150 => 1.5,
        }
    }

    /// 返回规范设置字符串（`"100"` / `"110"` / `"125"` / `"150"`）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scale100 => "100",
            Self::Scale110 => "110",
            Self::Scale125 => "125",
            Self::Scale150 => "150",
        }
    }
}

/// 按 `ui_scale` 与 `font_scale` 解析后的字阶（px）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YeziTypography {
    pub xs: Pixels,
    pub sm: Pixels,
    pub base: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
    pub xl: Pixels,
    pub xxl: Pixels,
    pub rem_size: Pixels,
}

impl Default for YeziTypography {
    fn default() -> Self {
        Self::for_scales(UiScale::Scale100, FontScale::Standard)
    }
}

impl YeziTypography {
    /// 根据 `UiScale` 与 `FontScale` 计算各级字号与窗口 `rem_size`。
    pub fn for_scales(ui_scale: UiScale, font_scale: FontScale) -> Self {
        let text_zoom = ui_scale.factor() * font_scale.factor();
        Self {
            xs: px(BASE_FONT_XS * text_zoom),
            sm: px(BASE_FONT_SM * text_zoom),
            base: px(BASE_FONT_BASE * text_zoom),
            md: px(BASE_FONT_MD * text_zoom),
            lg: px(BASE_FONT_LG * text_zoom),
            xl: px(BASE_FONT_XL * text_zoom),
            xxl: px(BASE_FONT_2XL * text_zoom),
            rem_size: rem_size_for(ui_scale),
        }
    }

    /// 将当前缩放对应的 `rem_size` 写入指定 GPUI `Window`。
    pub fn apply_to_window(&self, window: &mut Window) {
        window.set_rem_size(self.rem_size);
    }
}

/// 计算指定 `UiScale` 对应的 GPUI `rem_size`。
pub fn rem_size_for(ui_scale: UiScale) -> Pixels {
    px(DEFAULT_REM_SIZE * ui_scale.factor())
}

/// 立即更新给定 `Window` 的 `rem_size`，驱动基于 `rems` 的控件同步无失真缩放。
pub fn apply_window_rem_size(window: &mut Window, ui_scale: UiScale) {
    window.set_rem_size(rem_size_for(ui_scale));
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn ui_font_with_fallbacks_carries_cjk_stack() {
        let font = ui_font_with_fallbacks("Inter".into());
        assert_eq!(font.family.as_ref(), "Inter");
        let fallbacks = font.fallbacks.expect("fallback stack attached");
        assert_eq!(fallbacks.fallback_list().len(), platform_ui_fonts().len());
    }
}
