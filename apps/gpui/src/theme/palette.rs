//! D4 中性单色主题色板、语义通知色与圆角常量（`yezi-gpui` 色值单一真源）。

use gpui::{px, transparent_black, Hsla, Pixels, Rgba};
use gpui_component::{ThemeColor, ThemeMode};

pub use yezi_core::github::DEFAULT_ICON_BG;

/// D4 圆角常量（px）。
pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 6.0;
pub const RADIUS_LG: f32 = 8.0;
pub const RADIUS_XL: f32 = 12.0;
pub const RADIUS_DIALOG: f32 = 12.0;
pub const RADIUS_PILL: f32 = 9999.0;

/// 强类型圆角令牌集合。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YeziRadii {
    pub xs: Pixels,
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
    pub xl: Pixels,
    pub dialog: Pixels,
    pub pill: Pixels,
}

impl Default for YeziRadii {
    fn default() -> Self {
        Self {
            xs: px(RADIUS_XS),
            sm: px(RADIUS_SM),
            md: px(RADIUS_MD),
            lg: px(RADIUS_LG),
            xl: px(RADIUS_XL),
            dialog: px(RADIUS_DIALOG),
            pill: px(RADIUS_PILL),
        }
    }
}

/// 通知与操作反馈的四档语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoticeTone {
    Info,
    Success,
    Warning,
    Error,
}

/// 解析后的单条通知语义配色。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoticeColors {
    pub icon: Hsla,
    pub text: Hsla,
    pub background: Hsla,
    pub border: Hsla,
}

impl NoticeTone {
    /// 从当前 `YeziPalette` 提取对应语义等级的前景、图标、背景与细描边色。
    pub fn colors(self, palette: &YeziPalette) -> NoticeColors {
        match self {
            Self::Info => NoticeColors {
                icon: palette.brand_primary,
                text: palette.text_secondary,
                background: palette.brand_subtle,
                border: palette.brand_primary.alpha(0.24),
            },
            Self::Success => NoticeColors {
                icon: palette.status_success,
                text: palette.status_success,
                background: palette.status_success_bg,
                border: palette.status_success.alpha(0.25),
            },
            Self::Warning => NoticeColors {
                icon: palette.status_warning,
                text: palette.status_warning,
                background: palette.status_warning_bg,
                border: palette.status_warning.alpha(0.28),
            },
            Self::Error => NoticeColors {
                icon: palette.status_danger,
                text: palette.status_danger,
                background: palette.status_danger_bg,
                border: palette.status_danger.alpha(0.28),
            },
        }
    }

    /// `StatusBanner` 边框语义配色（匹配 `components-feedback.css`：info 24% / success 28% / warning 30% / error 30%）。
    pub fn banner_colors(self, palette: &YeziPalette) -> NoticeColors {
        let mut c = self.colors(palette);
        c.border = match self {
            Self::Info => palette.brand_primary.alpha(0.24),
            Self::Success => palette.status_success.alpha(0.28),
            Self::Warning => palette.status_warning.alpha(0.30),
            Self::Error => palette.status_danger.alpha(0.30),
        };
        c
    }
}

/// D4 全量语义色盘（Light / Dark 两套，界面色值唯一真源）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YeziPalette {
    // 表面层
    pub bg_canvas: Hsla,
    pub bg_panel: Hsla,
    pub bg_card: Hsla,
    pub bg_card_hover: Hsla,
    /// 菜单、下拉与提示等浮层，深色下比卡片亮一档
    pub bg_popover: Hsla,
    pub bg_hover: Hsla,
    pub bg_input: Hsla,
    pub bg_fill_control: Hsla,
    pub bg_fill_control_hover: Hsla,
    pub bg_nav_active: Hsla,
    pub card_bg_subtle: Hsla,
    pub bg_search_box: Hsla,
    pub bg_hero_banner: Hsla,
    pub hero_glow: Hsla,
    pub overlay_bg: Hsla,

    // 边框层
    pub border_subtle: Hsla,
    pub border_default: Hsla,
    pub border_highlight: Hsla,
    pub border_nav_active: Hsla,
    /// 键盘焦点：中性灰，与各层表面的对比度都不低于 3:1；品牌色只表示选中与开启
    pub focus_ring: Hsla,

    // 排版与导航文字层
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub color_nav_active: Hsla,
    pub placeholder_search: Hsla,

    // 去彩单色按钮层
    pub btn_primary_bg: Hsla,
    pub btn_primary_text: Hsla,
    pub btn_primary_border: Hsla,
    pub btn_primary_hover: Hsla,
    pub btn_primary_active: Hsla,
    pub btn_secondary_bg: Hsla,
    pub btn_secondary_text: Hsla,
    pub btn_secondary_border: Hsla,
    pub btn_secondary_hover: Hsla,
    pub btn_secondary_hover_text: Hsla,
    pub btn_secondary_hover_border: Hsla,
    pub btn_secondary_active: Hsla,

    // 品牌与语义点缀层（D4 唯一允许的彩色来源）
    pub brand_primary: Hsla,
    pub brand_subtle: Hsla,
    pub brand_glow: Hsla,
    pub selection_bg: Hsla,
    pub status_success: Hsla,
    pub status_success_bg: Hsla,
    pub status_warning: Hsla,
    pub status_warning_bg: Hsla,
    pub status_danger: Hsla,
    pub status_danger_bg: Hsla,
    pub danger_foreground: Hsla,
    pub accent_star: Hsla,
    pub verified_local_amber: Hsla,

    // 阴影与缺省图标渐变层
    pub shadow_rest: Hsla,
    pub shadow_modal: Hsla,
    pub shadow_modal_ring: Hsla,
    pub shadow_popover: Hsla,
    pub default_icon_bg_start: Hsla,
    pub default_icon_bg_end: Hsla,

    // 分享徽章固定对比度表面（不随应用主题反转）
    pub badge_preview_dark_surface: Hsla,
    pub badge_preview_light_surface: Hsla,
    pub badge_pill_left_bg: Hsla,
    pub badge_pill_left_fg: Hsla,
    pub badge_pill_dark_right_fg: Hsla,
    pub badge_pill_dark_divider: Hsla,
    pub badge_pill_light_right_bg: Hsla,

    /// 插件图标底色，标识插件本身，两种主题同值；色号由 Core 给出。
    pub plugin_tones: [Hsla; 8],
}

const PLUGIN_TONES: [u32; 8] = [
    0x0093D0, 0x00A166, 0x5F80E0, 0xB47900, 0x956ED2, 0xC65B93, 0xD15C56, 0x00A0A2,
];

fn hex(rgb_u32: u32) -> Hsla {
    gpui::rgb(rgb_u32).into()
}

fn rgba_bytes(r: u8, g: u8, b: u8, alpha: f32) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: alpha,
    }
    .into()
}

impl YeziPalette {
    /// 浅色色盘。
    pub fn light() -> Self {
        let text_primary = hex(0x141414);
        let text_secondary = hex(0x5A5A5A);
        let text_tertiary = hex(0x808080);
        let bg_card = hex(0xFFFFFF);

        Self {
            bg_canvas: hex(0xFAFAFA),
            bg_panel: hex(0xF1F1F1),
            bg_card,
            bg_card_hover: hex(0xF5F5F5),
            bg_popover: hex(0xFFFFFF),
            bg_hover: rgba_bytes(0, 0, 0, 0.04),
            bg_input: rgba_bytes(0, 0, 0, 0.02),
            bg_fill_control: rgba_bytes(0, 0, 0, 0.045),
            bg_fill_control_hover: rgba_bytes(0, 0, 0, 0.07),
            bg_nav_active: rgba_bytes(0, 0, 0, 0.07),
            card_bg_subtle: hex(0xF7F7F7),
            bg_search_box: rgba_bytes(0, 0, 0, 0.05),
            bg_hero_banner: hex(0xFFFFFF),
            hero_glow: rgba_bytes(94, 106, 210, 0.16),
            overlay_bg: rgba_bytes(0, 0, 0, 0.50),

            border_subtle: rgba_bytes(0, 0, 0, 0.06),
            border_default: rgba_bytes(0, 0, 0, 0.10),
            border_highlight: rgba_bytes(0, 0, 0, 0.18),
            border_nav_active: rgba_bytes(0, 0, 0, 0.08),
            focus_ring: hex(0x767676),

            text_primary,
            text_secondary,
            text_tertiary,
            color_nav_active: text_primary,
            placeholder_search: text_tertiary,

            btn_primary_bg: hex(0x141414),
            btn_primary_text: hex(0xFFFFFF),
            btn_primary_border: rgba_bytes(0, 0, 0, 0.12),
            btn_primary_hover: hex(0x2A2A2A),
            btn_primary_active: hex(0x000000),
            btn_secondary_bg: transparent_black(),
            btn_secondary_text: text_secondary,
            btn_secondary_border: rgba_bytes(0, 0, 0, 0.08),
            btn_secondary_hover: rgba_bytes(0, 0, 0, 0.05),
            btn_secondary_hover_text: text_primary,
            btn_secondary_hover_border: rgba_bytes(0, 0, 0, 0.15),
            btn_secondary_active: rgba_bytes(0, 0, 0, 0.08),

            brand_primary: hex(0x5E6AD2),
            brand_subtle: rgba_bytes(94, 106, 210, 0.08),
            brand_glow: rgba_bytes(94, 106, 210, 0.20),
            selection_bg: rgba_bytes(94, 106, 210, 0.35),
            status_success: hex(0x1F7A4D),
            status_success_bg: rgba_bytes(31, 122, 77, 0.08),
            status_warning: hex(0xB7791F),
            status_warning_bg: rgba_bytes(183, 121, 31, 0.08),
            status_danger: hex(0xC93C37),
            status_danger_bg: rgba_bytes(201, 60, 55, 0.08),
            danger_foreground: hex(0xFFFFFF),
            accent_star: hex(0xC28A1E),
            verified_local_amber: hex(0xB7791F),

            shadow_rest: rgba_bytes(0, 0, 0, 0.04),
            shadow_modal: rgba_bytes(0, 0, 0, 0.15),
            shadow_modal_ring: rgba_bytes(0, 0, 0, 0.08),
            shadow_popover: rgba_bytes(0, 0, 0, 0.18),
            default_icon_bg_start: hex(0x475569),
            default_icon_bg_end: hex(0x334155),

            badge_preview_dark_surface: hex(0xFFFFFF),
            badge_preview_light_surface: hex(0x141518),
            badge_pill_left_bg: hex(0x111111),
            badge_pill_left_fg: hex(0xFFFFFF),
            badge_pill_dark_right_fg: hex(0xE4E4E7),
            badge_pill_dark_divider: rgba_bytes(255, 255, 255, 0.14),
            badge_pill_light_right_bg: hex(0xF4F4F5),

            plugin_tones: PLUGIN_TONES.map(hex),
        }
    }

    /// 深色色盘。
    pub fn dark() -> Self {
        let bg_canvas = hex(0x0F0F0F);
        let bg_card = hex(0x1D1D1D);
        let text_primary = hex(0xD8D8D8);
        let text_secondary = hex(0xA0A0A0);
        let text_tertiary = hex(0x808080);

        Self {
            bg_canvas,
            bg_panel: hex(0x181818),
            bg_card,
            bg_card_hover: hex(0x262626),
            bg_popover: hex(0x2A2A2A),
            bg_hover: rgba_bytes(255, 255, 255, 0.05),
            bg_input: rgba_bytes(255, 255, 255, 0.04),
            bg_fill_control: rgba_bytes(255, 255, 255, 0.06),
            bg_fill_control_hover: rgba_bytes(255, 255, 255, 0.10),
            bg_nav_active: rgba_bytes(255, 255, 255, 0.10),
            card_bg_subtle: rgba_bytes(255, 255, 255, 0.02),
            bg_search_box: rgba_bytes(255, 255, 255, 0.06),
            bg_hero_banner: bg_card,
            hero_glow: rgba_bytes(94, 106, 210, 0.28),
            overlay_bg: rgba_bytes(0, 0, 0, 0.60),

            border_subtle: rgba_bytes(255, 255, 255, 0.07),
            border_default: rgba_bytes(255, 255, 255, 0.10),
            border_highlight: rgba_bytes(255, 255, 255, 0.16),
            border_nav_active: rgba_bytes(255, 255, 255, 0.10),
            focus_ring: hex(0x8C8C8C),

            text_primary,
            text_secondary,
            text_tertiary,
            color_nav_active: text_primary,
            placeholder_search: text_tertiary,

            btn_primary_bg: hex(0xE4E4E4),
            btn_primary_text: bg_canvas,
            btn_primary_border: rgba_bytes(255, 255, 255, 0.08),
            btn_primary_hover: hex(0xF2F2F2),
            btn_primary_active: hex(0xCFCFCF),
            btn_secondary_bg: transparent_black(),
            btn_secondary_text: text_secondary,
            btn_secondary_border: rgba_bytes(255, 255, 255, 0.08),
            btn_secondary_hover: rgba_bytes(255, 255, 255, 0.06),
            btn_secondary_hover_text: text_primary,
            btn_secondary_hover_border: rgba_bytes(255, 255, 255, 0.16),
            btn_secondary_active: rgba_bytes(255, 255, 255, 0.10),

            brand_primary: hex(0x5E6AD2),
            brand_subtle: rgba_bytes(94, 106, 210, 0.15),
            brand_glow: rgba_bytes(94, 106, 210, 0.25),
            selection_bg: rgba_bytes(94, 106, 210, 0.35),
            status_success: hex(0x4CB782),
            status_success_bg: rgba_bytes(76, 183, 130, 0.12),
            status_warning: hex(0xD9A441),
            status_warning_bg: rgba_bytes(217, 164, 65, 0.12),
            status_danger: hex(0xE5534B),
            status_danger_bg: rgba_bytes(229, 83, 75, 0.12),
            danger_foreground: hex(0xFFFFFF),
            accent_star: hex(0xD9A441),
            verified_local_amber: hex(0xD9A441),

            shadow_rest: transparent_black(),
            shadow_modal: rgba_bytes(0, 0, 0, 0.70),
            shadow_modal_ring: rgba_bytes(255, 255, 255, 0.08),
            shadow_popover: rgba_bytes(0, 0, 0, 0.60),
            default_icon_bg_start: hex(0x475569),
            default_icon_bg_end: hex(0x334155),

            badge_preview_dark_surface: hex(0xFFFFFF),
            badge_preview_light_surface: hex(0x141518),
            badge_pill_left_bg: hex(0x111111),
            badge_pill_left_fg: hex(0xFFFFFF),
            badge_pill_dark_right_fg: hex(0xE4E4E7),
            badge_pill_dark_divider: rgba_bytes(255, 255, 255, 0.14),
            badge_pill_light_right_bg: hex(0xF4F4F5),

            plugin_tones: PLUGIN_TONES.map(hex),
        }
    }

    /// 按 `gpui_component::ThemeMode` 返回对应色盘。
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
        }
    }

    /// 将 `YeziPalette` 全量覆写进 `gpui_component::ThemeColor`（包含 `link` / `selection` / `chart_*` / 基础色等槽位），防止组件内部漏出非 D4 彩色。
    pub fn to_theme_color(&self) -> ThemeColor {
        let mut c = ThemeColor::default();

        c.accent = self.bg_hover;
        c.accent_foreground = self.text_primary;
        c.accordion = self.bg_panel;
        c.background = self.bg_canvas;
        c.border = self.border_default;

        c.button = self.bg_fill_control;
        c.button_active = self.btn_secondary_active;
        c.button_foreground = self.text_primary;
        c.button_hover = self.bg_fill_control_hover;

        c.button_danger = self.status_danger_bg;
        c.button_danger_active = self.status_danger;
        c.button_danger_foreground = self.status_danger;
        c.button_danger_hover = self.status_danger_bg;

        c.button_info = self.brand_subtle;
        c.button_info_active = self.brand_primary;
        c.button_info_foreground = self.brand_primary;
        c.button_info_hover = self.brand_subtle;

        c.button_primary = self.btn_primary_bg;
        c.button_primary_active = self.btn_primary_active;
        c.button_primary_foreground = self.btn_primary_text;
        c.button_primary_hover = self.btn_primary_hover;

        c.button_secondary = self.btn_secondary_bg;
        c.button_secondary_active = self.btn_secondary_active;
        c.button_secondary_foreground = self.btn_secondary_text;
        c.button_secondary_hover = self.btn_secondary_hover;

        c.button_success = self.status_success_bg;
        c.button_success_active = self.status_success;
        c.button_success_foreground = self.status_success;
        c.button_success_hover = self.status_success_bg;

        c.button_warning = self.status_warning_bg;
        c.button_warning_active = self.status_warning;
        c.button_warning_foreground = self.status_warning;
        c.button_warning_hover = self.status_warning_bg;

        c.group_box = self.bg_card;
        c.group_box_foreground = self.text_primary;
        c.caret = self.text_primary;

        c.chart_1 = self.brand_primary;
        c.chart_2 = self.text_primary;
        c.chart_3 = self.text_secondary;
        c.chart_4 = self.text_tertiary;
        c.chart_5 = self.border_highlight;
        c.chart_bullish = self.status_success;
        c.chart_bearish = self.status_danger;
        c.chart_grid = self.border_subtle;

        c.danger = self.status_danger;
        c.danger_active = self.status_danger;
        c.danger_foreground = hex(0xFFFFFF);
        c.danger_hover = self.status_danger;

        c.description_list_label = self.card_bg_subtle;
        c.description_list_label_foreground = self.text_secondary;
        c.drag_border = self.border_highlight;
        c.drop_target = self.brand_subtle;
        c.foreground = self.text_primary;

        c.info = self.brand_primary;
        c.info_active = self.brand_primary;
        c.info_foreground = self.text_primary;
        c.info_hover = self.brand_subtle;

        c.input = self.border_default;

        c.link = self.brand_primary;
        c.link_active = self.brand_primary;
        c.link_hover = self.brand_primary;

        c.list = self.bg_panel;
        c.list_active = self.bg_nav_active;
        c.list_active_border = self.border_nav_active;
        c.list_even = self.bg_panel;
        c.list_head = self.bg_canvas;
        c.list_hover = self.bg_hover;
        c.list_highlight_foreground = self.brand_primary;

        c.muted = self.bg_fill_control;
        c.muted_foreground = self.text_tertiary;
        c.popover = self.bg_popover;
        c.popover_foreground = self.text_primary;

        c.primary = self.btn_primary_bg;
        c.primary_active = self.btn_primary_active;
        c.primary_foreground = self.btn_primary_text;
        c.primary_hover = self.btn_primary_hover;

        c.progress_bar = self.brand_primary;
        c.ring = self.focus_ring;
        c.scrollbar = transparent_black();
        c.scrollbar_thumb = self.border_default;
        c.scrollbar_thumb_hover = self.text_tertiary;

        c.secondary = self.bg_fill_control;
        c.secondary_active = self.btn_secondary_active;
        c.secondary_foreground = self.btn_secondary_text;
        c.secondary_hover = self.btn_secondary_hover;
        c.selection = self.selection_bg;

        c.sidebar = self.bg_panel;
        c.sidebar_accent = self.bg_nav_active;
        c.sidebar_accent_foreground = self.color_nav_active;
        c.sidebar_border = self.border_subtle;
        c.sidebar_foreground = self.text_secondary;
        c.sidebar_primary = self.btn_primary_bg;
        c.sidebar_primary_foreground = self.btn_primary_text;

        c.skeleton = self.bg_hover;
        c.slider_bar = self.btn_primary_bg;
        c.slider_thumb = self.btn_primary_text;

        c.success = self.status_success;
        c.success_foreground = self.btn_primary_text;
        c.success_hover = self.status_success;
        c.success_active = self.status_success;

        c.switch = self.border_highlight;
        c.switch_thumb = gpui::white();

        c.tab = transparent_black();
        c.tab_active = self.bg_card;
        c.tab_active_foreground = self.text_primary;
        c.tab_bar = self.bg_fill_control;
        c.tab_bar_segmented = self.bg_fill_control;
        c.tab_foreground = self.text_secondary;

        c.table = self.bg_panel;
        c.table_active = self.bg_nav_active;
        c.table_active_border = self.border_nav_active;
        c.table_even = self.bg_panel;
        c.table_head = self.bg_panel;
        c.table_head_foreground = self.text_tertiary;
        c.table_foot = self.bg_canvas;
        c.table_foot_foreground = self.text_tertiary;
        c.table_hover = self.bg_hover;
        c.table_row_border = self.border_subtle;

        c.title_bar = self.bg_panel;
        c.title_bar_border = self.border_subtle;
        c.status_bar = self.bg_panel;
        c.status_bar_border = self.border_subtle;

        c.warning = self.status_warning;
        c.warning_active = self.status_warning;
        c.warning_hover = self.status_warning;
        c.warning_foreground = self.btn_primary_text;

        c.overlay = self.overlay_bg;
        c.window_border = self.border_default;

        c.red = self.status_danger;
        c.red_light = self.status_danger_bg;
        c.green = self.status_success;
        c.green_light = self.status_success_bg;
        c.blue = self.brand_primary;
        c.blue_light = self.brand_subtle;
        c.yellow = self.status_warning;
        c.yellow_light = self.status_warning_bg;
        c.magenta = self.text_secondary;
        c.magenta_light = self.bg_hover;
        c.cyan = self.text_secondary;
        c.cyan_light = self.bg_hover;

        c
    }
}
