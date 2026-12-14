//! Linear D4 去彩单色主题色板、语义通知色与圆角常量（`yezi-gpui` 色值单一真源）。

use gpui::{px, transparent_black, Hsla, Pixels, Rgba};
use gpui_component::{ThemeColor, ThemeMode};

/// 与 `yezi-core` 同值的默认应用图标渐变字符串。
pub const DEFAULT_ICON_BG: &str = "linear-gradient(135deg, #475569, #334155)";

/// Linear D4 圆角常量（px）。
pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 6.0;
pub const RADIUS_LG: f32 = 8.0;
pub const RADIUS_XL: f32 = 8.0;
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

/// 通知与操作反馈四档语义（对应 `docs/guides/notifications.md`）。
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

/// Linear D4 全量语义色盘（Light / Dark 两套，界面色值唯一真源）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YeziPalette {
    // 表面层
    pub bg_canvas: Hsla,
    pub bg_panel: Hsla,
    pub bg_card: Hsla,
    pub bg_card_hover: Hsla,
    pub bg_hover: Hsla,
    pub bg_input: Hsla,
    pub bg_fill_control: Hsla,
    pub bg_fill_control_hover: Hsla,
    pub bg_nav_active: Hsla,
    pub card_bg_subtle: Hsla,
    pub bg_search_box: Hsla,
    pub bg_hero_banner: Hsla,
    pub overlay_bg: Hsla,

    // 边框层
    pub border_subtle: Hsla,
    pub border_default: Hsla,
    pub border_highlight: Hsla,
    pub border_nav_active: Hsla,
    pub shadow_nav_active: Hsla,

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
    pub btn_primary_inset: Hsla,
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
    pub shadow_hover: Hsla,
    pub shadow_modal: Hsla,
    pub shadow_modal_ring: Hsla,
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
}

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
    /// Linear Light 色盘。
    pub fn light() -> Self {
        let text_primary = hex(0x08090A);
        let text_secondary = hex(0x565A62);
        let text_tertiary = hex(0x8A8F98);
        let bg_card = hex(0xFFFFFF);

        Self {
            bg_canvas: hex(0xF7F8F8),
            bg_panel: hex(0xFFFFFF),
            bg_card,
            bg_card_hover: rgba_bytes(0, 0, 0, 0.035),
            bg_hover: rgba_bytes(0, 0, 0, 0.035),
            bg_input: rgba_bytes(0, 0, 0, 0.02),
            bg_fill_control: rgba_bytes(0, 0, 0, 0.045),
            bg_fill_control_hover: rgba_bytes(0, 0, 0, 0.07),
            bg_nav_active: rgba_bytes(0, 0, 0, 0.05),
            card_bg_subtle: hex(0xF7F8F8),
            bg_search_box: hex(0xFFFFFF),
            bg_hero_banner: hex(0xFFFFFF),
            overlay_bg: rgba_bytes(0, 0, 0, 0.50),

            border_subtle: rgba_bytes(0, 0, 0, 0.06),
            border_default: rgba_bytes(0, 0, 0, 0.10),
            border_highlight: rgba_bytes(0, 0, 0, 0.18),
            border_nav_active: rgba_bytes(0, 0, 0, 0.06),
            shadow_nav_active: rgba_bytes(255, 255, 255, 0.90),

            text_primary,
            text_secondary,
            text_tertiary,
            color_nav_active: text_primary,
            placeholder_search: text_tertiary,

            btn_primary_bg: hex(0x08090A),
            btn_primary_text: hex(0xFFFFFF),
            btn_primary_border: rgba_bytes(0, 0, 0, 0.12),
            btn_primary_hover: hex(0x1A1D21),
            btn_primary_active: hex(0x000000),
            btn_primary_inset: rgba_bytes(255, 255, 255, 0.15),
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
            shadow_hover: rgba_bytes(0, 0, 0, 0.06),
            shadow_modal: rgba_bytes(0, 0, 0, 0.15),
            shadow_modal_ring: rgba_bytes(0, 0, 0, 0.08),
            default_icon_bg_start: hex(0x475569),
            default_icon_bg_end: hex(0x334155),

            badge_preview_dark_surface: hex(0xFFFFFF),
            badge_preview_light_surface: hex(0x141518),
            badge_pill_left_bg: hex(0x111111),
            badge_pill_left_fg: hex(0xFFFFFF),
            badge_pill_dark_right_fg: hex(0xE4E4E7),
            badge_pill_dark_divider: rgba_bytes(255, 255, 255, 0.14),
            badge_pill_light_right_bg: hex(0xF4F4F5),
        }
    }

    /// Linear Dark 色盘。
    pub fn dark() -> Self {
        let bg_canvas = hex(0x1A1A1E);
        let bg_card = hex(0x232327);
        let text_primary = hex(0xEDEDF1);
        let text_secondary = hex(0xA8A8B0);
        let text_tertiary = hex(0x6E6E77);

        Self {
            bg_canvas,
            bg_panel: bg_canvas,
            bg_card,
            bg_card_hover: hex(0x2C2C30),
            bg_hover: rgba_bytes(255, 255, 255, 0.04),
            bg_input: rgba_bytes(255, 255, 255, 0.03),
            bg_fill_control: rgba_bytes(255, 255, 255, 0.045),
            bg_fill_control_hover: rgba_bytes(255, 255, 255, 0.075),
            bg_nav_active: rgba_bytes(255, 255, 255, 0.07),
            card_bg_subtle: rgba_bytes(255, 255, 255, 0.02),
            bg_search_box: rgba_bytes(255, 255, 255, 0.04),
            bg_hero_banner: bg_card,
            overlay_bg: rgba_bytes(10, 10, 12, 0.60),

            border_subtle: rgba_bytes(255, 255, 255, 0.07),
            border_default: rgba_bytes(255, 255, 255, 0.10),
            border_highlight: rgba_bytes(255, 255, 255, 0.16),
            border_nav_active: rgba_bytes(255, 255, 255, 0.06),
            shadow_nav_active: rgba_bytes(255, 255, 255, 0.06),

            text_primary,
            text_secondary,
            text_tertiary,
            color_nav_active: text_primary,
            placeholder_search: text_tertiary,

            btn_primary_bg: hex(0xEDEDF1),
            btn_primary_text: bg_canvas,
            btn_primary_border: rgba_bytes(255, 255, 255, 0.08),
            btn_primary_hover: hex(0xF7F7F9),
            btn_primary_active: hex(0xDCDCE2),
            btn_primary_inset: rgba_bytes(255, 255, 255, 0.50),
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
            shadow_hover: rgba_bytes(0, 0, 0, 0.35),
            shadow_modal: rgba_bytes(0, 0, 0, 0.70),
            shadow_modal_ring: rgba_bytes(255, 255, 255, 0.08),
            default_icon_bg_start: hex(0x475569),
            default_icon_bg_end: hex(0x334155),

            badge_preview_dark_surface: hex(0xFFFFFF),
            badge_preview_light_surface: hex(0x141518),
            badge_pill_left_bg: hex(0x111111),
            badge_pill_left_fg: hex(0xFFFFFF),
            badge_pill_dark_right_fg: hex(0xE4E4E7),
            badge_pill_dark_divider: rgba_bytes(255, 255, 255, 0.14),
            badge_pill_light_right_bg: hex(0xF4F4F5),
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
        c.caret = self.brand_primary;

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
        c.popover = self.bg_card;
        c.popover_foreground = self.text_primary;

        c.primary = self.btn_primary_bg;
        c.primary_active = self.btn_primary_active;
        c.primary_foreground = self.btn_primary_text;
        c.primary_hover = self.btn_primary_hover;

        c.progress_bar = self.brand_primary;
        c.ring = self.brand_primary;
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

        c.switch = self.bg_fill_control_hover;
        c.switch_thumb = self.bg_card;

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
