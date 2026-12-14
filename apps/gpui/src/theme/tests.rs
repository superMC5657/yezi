//! Linear D4 主题令牌、排版缩放与静态硬编码色守卫测试。

use super::*;
use gpui::{
    px, transparent_black, AppContext as _, EmptyView, Hsla, Rgba, TestAppContext, WindowAppearance,
};
use gpui_component::{Root, Theme, ThemeMode};
use yezi_core::window_size::ui_zoom_factor;

fn assert_rgb(actual: Hsla, expected_hex: u32, name: &str) {
    let rgba: Rgba = actual.into();
    let r = (rgba.r * 255.0).round() as u8;
    let g = (rgba.g * 255.0).round() as u8;
    let b = (rgba.b * 255.0).round() as u8;
    let er = ((expected_hex >> 16) & 0xFF) as u8;
    let eg = ((expected_hex >> 8) & 0xFF) as u8;
    let eb = (expected_hex & 0xFF) as u8;
    assert_eq!(
        (r, g, b),
        (er, eg, eb),
        "{name}: expected #{expected_hex:06X}, got #{r:02X}{g:02X}{b:02X}"
    );
    assert!(
        (rgba.a - 1.0).abs() < 1e-4,
        "{name}: expected opaque alpha 1.0, got {}",
        rgba.a
    );
}

fn assert_rgba(actual: Hsla, er: u8, eg: u8, eb: u8, ea: f32, name: &str) {
    let rgba: Rgba = actual.into();
    let r = (rgba.r * 255.0).round() as u8;
    let g = (rgba.g * 255.0).round() as u8;
    let b = (rgba.b * 255.0).round() as u8;
    assert_eq!(
        (r, g, b),
        (er, eg, eb),
        "{name}: expected rgb({er}, {eg}, {eb}), got rgb({r}, {g}, {b})"
    );
    assert!(
        (rgba.a - ea).abs() < 1e-4,
        "{name}: expected alpha {ea}, got {}",
        rgba.a
    );
}

#[test]
fn light_palette_matches_baseline_tokens_css() {
    let p = YeziPalette::light();

    // 表面层
    assert_rgb(p.bg_canvas, 0xF7F8F8, "light.bg_canvas");
    assert_rgb(p.bg_panel, 0xFFFFFF, "light.bg_panel");
    assert_rgb(p.bg_card, 0xFFFFFF, "light.bg_card");
    assert_rgba(p.bg_card_hover, 0, 0, 0, 0.035, "light.bg_card_hover");
    assert_rgba(p.bg_hover, 0, 0, 0, 0.035, "light.bg_hover");
    assert_rgba(p.bg_input, 0, 0, 0, 0.02, "light.bg_input");
    assert_rgba(p.bg_fill_control, 0, 0, 0, 0.045, "light.bg_fill_control");
    assert_rgba(
        p.bg_fill_control_hover,
        0,
        0,
        0,
        0.07,
        "light.bg_fill_control_hover",
    );
    assert_rgba(p.bg_nav_active, 0, 0, 0, 0.05, "light.bg_nav_active");
    assert_rgb(p.card_bg_subtle, 0xF7F8F8, "light.card_bg_subtle");
    assert_rgb(p.bg_search_box, 0xFFFFFF, "light.bg_search_box");
    assert_rgb(p.bg_hero_banner, 0xFFFFFF, "light.bg_hero_banner");
    assert_rgba(p.overlay_bg, 0, 0, 0, 0.50, "light.overlay_bg");

    // 边框层
    assert_rgba(p.border_subtle, 0, 0, 0, 0.06, "light.border_subtle");
    assert_rgba(p.border_default, 0, 0, 0, 0.10, "light.border_default");
    assert_rgba(p.border_highlight, 0, 0, 0, 0.18, "light.border_highlight");
    assert_rgba(
        p.border_nav_active,
        0,
        0,
        0,
        0.06,
        "light.border_nav_active",
    );
    assert_rgba(
        p.shadow_nav_active,
        255,
        255,
        255,
        0.90,
        "light.shadow_nav_active",
    );

    // 排版与导航文字层
    assert_rgb(p.text_primary, 0x08090A, "light.text_primary");
    assert_rgb(p.text_secondary, 0x565A62, "light.text_secondary");
    assert_rgb(p.text_tertiary, 0x8A8F98, "light.text_tertiary");
    assert_rgb(p.color_nav_active, 0x08090A, "light.color_nav_active");
    assert_rgb(p.placeholder_search, 0x8A8F98, "light.placeholder_search");

    // 去彩单色按钮层
    assert_rgb(p.btn_primary_bg, 0x08090A, "light.btn_primary_bg");
    assert_rgb(p.btn_primary_text, 0xFFFFFF, "light.btn_primary_text");
    assert_rgba(
        p.btn_primary_border,
        0,
        0,
        0,
        0.12,
        "light.btn_primary_border",
    );
    assert_rgb(p.btn_primary_hover, 0x1A1D21, "light.btn_primary_hover");
    assert_rgb(p.btn_primary_active, 0x000000, "light.btn_primary_active");
    assert_rgba(
        p.btn_primary_inset,
        255,
        255,
        255,
        0.15,
        "light.btn_primary_inset",
    );
    assert_eq!(p.btn_secondary_bg, transparent_black());
    assert_rgb(p.btn_secondary_text, 0x565A62, "light.btn_secondary_text");
    assert_rgba(
        p.btn_secondary_border,
        0,
        0,
        0,
        0.08,
        "light.btn_secondary_border",
    );
    assert_rgba(
        p.btn_secondary_hover,
        0,
        0,
        0,
        0.05,
        "light.btn_secondary_hover",
    );
    assert_rgb(
        p.btn_secondary_hover_text,
        0x08090A,
        "light.btn_secondary_hover_text",
    );
    assert_rgba(
        p.btn_secondary_hover_border,
        0,
        0,
        0,
        0.15,
        "light.btn_secondary_hover_border",
    );
    assert_rgba(
        p.btn_secondary_active,
        0,
        0,
        0,
        0.08,
        "light.btn_secondary_active",
    );

    // 品牌与语义点缀层
    assert_rgb(p.brand_primary, 0x5E6AD2, "light.brand_primary");
    assert_rgba(p.brand_subtle, 94, 106, 210, 0.08, "light.brand_subtle");
    assert_rgba(p.brand_glow, 94, 106, 210, 0.20, "light.brand_glow");
    assert_rgba(p.selection_bg, 94, 106, 210, 0.35, "light.selection_bg");
    assert_rgb(p.status_success, 0x1F7A4D, "light.status_success");
    assert_rgba(
        p.status_success_bg,
        31,
        122,
        77,
        0.08,
        "light.status_success_bg",
    );
    assert_rgb(p.status_warning, 0xB7791F, "light.status_warning");
    assert_rgba(
        p.status_warning_bg,
        183,
        121,
        31,
        0.08,
        "light.status_warning_bg",
    );
    assert_rgb(p.status_danger, 0xC93C37, "light.status_danger");
    assert_rgba(
        p.status_danger_bg,
        201,
        60,
        55,
        0.08,
        "light.status_danger_bg",
    );
    assert_rgb(p.accent_star, 0xC28A1E, "light.accent_star");
    assert_rgb(
        p.verified_local_amber,
        0xB7791F,
        "light.verified_local_amber",
    );

    // 阴影与缺省图标渐变
    assert_rgba(p.shadow_rest, 0, 0, 0, 0.04, "light.shadow_rest");
    assert_rgba(p.shadow_hover, 0, 0, 0, 0.06, "light.shadow_hover");
    assert_rgba(p.shadow_modal, 0, 0, 0, 0.15, "light.shadow_modal");
    assert_rgba(
        p.shadow_modal_ring,
        0,
        0,
        0,
        0.08,
        "light.shadow_modal_ring",
    );
    assert_rgb(
        p.default_icon_bg_start,
        0x475569,
        "light.default_icon_bg_start",
    );
    assert_rgb(p.default_icon_bg_end, 0x334155, "light.default_icon_bg_end");
    assert_eq!(DEFAULT_ICON_BG, "linear-gradient(135deg, #475569, #334155)");
}

#[test]
fn dark_palette_matches_baseline_tokens_css() {
    let p = YeziPalette::dark();

    // 表面层
    assert_rgb(p.bg_canvas, 0x1A1A1E, "dark.bg_canvas");
    assert_rgb(p.bg_panel, 0x1A1A1E, "dark.bg_panel");
    assert_rgb(p.bg_card, 0x232327, "dark.bg_card");
    assert_rgb(p.bg_card_hover, 0x2C2C30, "dark.bg_card_hover");
    assert_rgba(p.bg_hover, 255, 255, 255, 0.04, "dark.bg_hover");
    assert_rgba(p.bg_input, 255, 255, 255, 0.03, "dark.bg_input");
    assert_rgba(
        p.bg_fill_control,
        255,
        255,
        255,
        0.045,
        "dark.bg_fill_control",
    );
    assert_rgba(
        p.bg_fill_control_hover,
        255,
        255,
        255,
        0.075,
        "dark.bg_fill_control_hover",
    );
    assert_rgba(p.bg_nav_active, 255, 255, 255, 0.07, "dark.bg_nav_active");
    assert_rgba(p.card_bg_subtle, 255, 255, 255, 0.02, "dark.card_bg_subtle");
    assert_rgba(p.bg_search_box, 255, 255, 255, 0.04, "dark.bg_search_box");
    assert_rgb(p.bg_hero_banner, 0x232327, "dark.bg_hero_banner");
    assert_rgba(p.overlay_bg, 10, 10, 12, 0.60, "dark.overlay_bg");

    // 边框层
    assert_rgba(p.border_subtle, 255, 255, 255, 0.07, "dark.border_subtle");
    assert_rgba(p.border_default, 255, 255, 255, 0.10, "dark.border_default");
    assert_rgba(
        p.border_highlight,
        255,
        255,
        255,
        0.16,
        "dark.border_highlight",
    );
    assert_rgba(
        p.border_nav_active,
        255,
        255,
        255,
        0.06,
        "dark.border_nav_active",
    );
    assert_rgba(
        p.shadow_nav_active,
        255,
        255,
        255,
        0.06,
        "dark.shadow_nav_active",
    );

    // 排版与导航文字层
    assert_rgb(p.text_primary, 0xEDEDF1, "dark.text_primary");
    assert_rgb(p.text_secondary, 0xA8A8B0, "dark.text_secondary");
    assert_rgb(p.text_tertiary, 0x6E6E77, "dark.text_tertiary");
    assert_rgb(p.color_nav_active, 0xEDEDF1, "dark.color_nav_active");
    assert_rgb(p.placeholder_search, 0x6E6E77, "dark.placeholder_search");

    // 去彩单色按钮层
    assert_rgb(p.btn_primary_bg, 0xEDEDF1, "dark.btn_primary_bg");
    assert_rgb(p.btn_primary_text, 0x1A1A1E, "dark.btn_primary_text");
    assert_rgba(
        p.btn_primary_border,
        255,
        255,
        255,
        0.08,
        "dark.btn_primary_border",
    );
    assert_rgb(p.btn_primary_hover, 0xF7F7F9, "dark.btn_primary_hover");
    assert_rgb(p.btn_primary_active, 0xDCDCE2, "dark.btn_primary_active");
    assert_rgba(
        p.btn_primary_inset,
        255,
        255,
        255,
        0.50,
        "dark.btn_primary_inset",
    );
    assert_eq!(p.btn_secondary_bg, transparent_black());
    assert_rgb(p.btn_secondary_text, 0xA8A8B0, "dark.btn_secondary_text");
    assert_rgba(
        p.btn_secondary_border,
        255,
        255,
        255,
        0.08,
        "dark.btn_secondary_border",
    );
    assert_rgba(
        p.btn_secondary_hover,
        255,
        255,
        255,
        0.06,
        "dark.btn_secondary_hover",
    );
    assert_rgb(
        p.btn_secondary_hover_text,
        0xEDEDF1,
        "dark.btn_secondary_hover_text",
    );
    assert_rgba(
        p.btn_secondary_hover_border,
        255,
        255,
        255,
        0.16,
        "dark.btn_secondary_hover_border",
    );
    assert_rgba(
        p.btn_secondary_active,
        255,
        255,
        255,
        0.10,
        "dark.btn_secondary_active",
    );

    // 品牌与语义点缀层
    assert_rgb(p.brand_primary, 0x5E6AD2, "dark.brand_primary");
    assert_rgba(p.brand_subtle, 94, 106, 210, 0.15, "dark.brand_subtle");
    assert_rgba(p.brand_glow, 94, 106, 210, 0.25, "dark.brand_glow");
    assert_rgba(p.selection_bg, 94, 106, 210, 0.35, "dark.selection_bg");
    assert_rgb(p.status_success, 0x4CB782, "dark.status_success");
    assert_rgba(
        p.status_success_bg,
        76,
        183,
        130,
        0.12,
        "dark.status_success_bg",
    );
    assert_rgb(p.status_warning, 0xD9A441, "dark.status_warning");
    assert_rgba(
        p.status_warning_bg,
        217,
        164,
        65,
        0.12,
        "dark.status_warning_bg",
    );
    assert_rgb(p.status_danger, 0xE5534B, "dark.status_danger");
    assert_rgba(
        p.status_danger_bg,
        229,
        83,
        75,
        0.12,
        "dark.status_danger_bg",
    );
    assert_rgb(p.accent_star, 0xD9A441, "dark.accent_star");
    assert_rgb(
        p.verified_local_amber,
        0xD9A441,
        "dark.verified_local_amber",
    );

    // 阴影与缺省图标渐变
    assert_eq!(p.shadow_rest, transparent_black());
    assert_rgba(p.shadow_hover, 0, 0, 0, 0.35, "dark.shadow_hover");
    assert_rgba(p.shadow_modal, 0, 0, 0, 0.70, "dark.shadow_modal");
    assert_rgba(
        p.shadow_modal_ring,
        255,
        255,
        255,
        0.08,
        "dark.shadow_modal_ring",
    );
    assert_rgb(
        p.default_icon_bg_start,
        0x475569,
        "dark.default_icon_bg_start",
    );
    assert_rgb(p.default_icon_bg_end, 0x334155, "dark.default_icon_bg_end");
}

#[test]
fn notice_tone_colors_follow_notifications_contract() {
    for palette in [YeziPalette::light(), YeziPalette::dark()] {
        let info = NoticeTone::Info.colors(&palette);
        assert_eq!(info.icon, palette.brand_primary);
        assert_eq!(info.text, palette.text_secondary);
        assert_eq!(info.background, palette.brand_subtle);

        let success = NoticeTone::Success.colors(&palette);
        assert_eq!(success.icon, palette.status_success);
        assert_eq!(success.text, palette.status_success);
        assert_eq!(success.background, palette.status_success_bg);

        let warning = NoticeTone::Warning.colors(&palette);
        assert_eq!(warning.icon, palette.status_warning);
        assert_eq!(warning.text, palette.status_warning);
        assert_eq!(warning.background, palette.status_warning_bg);

        let error = NoticeTone::Error.colors(&palette);
        assert_eq!(error.icon, palette.status_danger);
        assert_eq!(error.text, palette.status_danger);
        assert_eq!(error.background, palette.status_danger_bg);
    }
}

#[test]
fn radii_weights_fonts_and_ui_scale_match_spec_and_core() {
    let radii = YeziRadii::default();
    assert_eq!(radii.xs, px(4.0));
    assert_eq!(radii.sm, px(6.0));
    assert_eq!(radii.md, px(6.0));
    assert_eq!(radii.lg, px(8.0));
    assert_eq!(radii.xl, px(8.0));
    assert_eq!(radii.dialog, px(12.0));
    assert_eq!(radii.pill, px(9999.0));

    assert_eq!(FONT_WEIGHT_REGULAR.0, 400.0);
    assert_eq!(FONT_WEIGHT_MEDIUM.0, 510.0);
    assert_eq!(FONT_WEIGHT_SEMIBOLD.0, 590.0);
    const {
        assert!(FONT_WEIGHT_SEMIBOLD.0 < 700.0);
    }

    assert!(!platform_ui_fonts().is_empty());
    assert!(!platform_mono_fonts().is_empty());
    assert!(!ui_font_fallbacks().fallback_list().is_empty());

    // FontScale 映射
    assert!((FontScale::from_setting(Some("12")).factor() - 0.86).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("small")).factor() - 0.86).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("14")).factor() - 1.0).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("standard")).factor() - 1.0).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("16")).factor() - 1.14).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("18")).factor() - 1.14).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("20")).factor() - 1.14).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("medium")).factor() - 1.14).abs() < 1e-6);
    assert!((FontScale::from_setting(Some("large")).factor() - 1.14).abs() < 1e-6);
    assert!((FontScale::from_setting(None).factor() - 1.0).abs() < 1e-6);

    // UiScale 与 yezi_core::window_size::ui_zoom_factor 同口径校验
    for raw in [
        None,
        Some("100"),
        Some("110"),
        Some("125"),
        Some("150"),
        Some(" 125 "),
        Some("bogus"),
        Some(""),
    ] {
        let scale = UiScale::from_setting(raw);
        let core_zoom = ui_zoom_factor(raw);
        assert!(
            (scale.factor_f64() - core_zoom).abs() < f64::EPSILON,
            "UiScale parity mismatch for {raw:?}: {:?} vs {core_zoom}",
            scale
        );
    }

    // Typography 阶梯校验
    let base_typo = YeziTypography::for_scales(UiScale::Scale100, FontScale::Standard);
    assert_eq!(base_typo.xs, px(11.0));
    assert_eq!(base_typo.sm, px(12.0));
    assert_eq!(base_typo.base, px(13.0));
    assert_eq!(base_typo.md, px(14.0));
    assert_eq!(base_typo.lg, px(16.0));
    assert_eq!(base_typo.xl, px(18.0));
    assert_eq!(base_typo.rem_size, px(16.0));

    let scaled_typo = YeziTypography::for_scales(UiScale::Scale125, FontScale::Large);
    assert!((f32::from(scaled_typo.base) - (13.0 * 1.25 * 1.14)).abs() < 1e-4);
    assert_eq!(scaled_typo.rem_size, px(20.0));
}

#[gpui::test]
fn theme_preference_switching_and_system_appearance_sync_gpui_component(cx: &mut TestAppContext) {
    let handle = cx.update(|cx| {
        gpui_component::init(cx);
        init(cx);

        cx.open_window(Default::default(), |window, cx| {
            observe_window(window, cx).detach();
            let view = cx.new(|_| EmptyView);
            cx.new(|cx| Root::new(view, window, cx))
        })
        .unwrap()
    });

    // 1. 显式切换 Light -> Dark，校验 gpui_component::ThemeColor 全部槽位为 D4 值
    cx.update(|cx| {
        set_theme_preference(ThemePreference::Light, None, cx);
        let yezi = YeziTheme::global(cx);
        let theme = Theme::global(cx);
        assert_eq!(yezi.mode, ThemeMode::Light);
        assert_eq!(theme.mode, ThemeMode::Light);
        assert_eq!(theme.colors.background, yezi.palette.bg_canvas);
        assert_eq!(theme.colors.sidebar, yezi.palette.bg_panel);
        assert_eq!(theme.colors.popover, yezi.palette.bg_card);
        assert_eq!(theme.colors.primary, yezi.palette.btn_primary_bg);
        assert_eq!(theme.colors.link, yezi.palette.brand_primary);
        assert_eq!(theme.colors.selection, yezi.palette.selection_bg);
        assert_eq!(theme.colors.chart_1, yezi.palette.brand_primary);
        assert_eq!(theme.colors.chart_2, yezi.palette.text_primary);
        assert_eq!(theme.colors.info, yezi.palette.brand_primary);
        assert_eq!(theme.colors.list_active, yezi.palette.bg_nav_active);
        assert_eq!(theme.colors.drag_border, yezi.palette.border_highlight);
        assert_eq!(theme.colors.ring, yezi.palette.brand_primary);
        assert_eq!(theme.colors.cyan, yezi.palette.text_secondary);
        assert_eq!(theme.radius, px(6.0));
        assert_eq!(theme.radius_lg, px(8.0));

        set_theme_preference(ThemePreference::Dark, None, cx);
        let yezi = YeziTheme::global(cx);
        let theme = Theme::global(cx);
        assert_eq!(yezi.mode, ThemeMode::Dark);
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert_eq!(theme.colors.background, yezi.palette.bg_canvas);
        assert_eq!(theme.colors.popover, yezi.palette.bg_card);
        assert_eq!(theme.colors.primary, yezi.palette.btn_primary_bg);
        assert_eq!(
            theme.colors.primary_foreground,
            yezi.palette.btn_primary_text
        );
        assert_eq!(theme.colors.selection, yezi.palette.selection_bg);
        assert_eq!(theme.colors.danger, yezi.palette.status_danger);
    });

    // 2. 显式 Light 下系统外观变更不覆盖用户偏好
    let _ = handle.update(cx, |_, window, cx| {
        set_theme_preference(ThemePreference::Light, Some(window), cx);
        sync_system_appearance_with(WindowAppearance::Dark, Some(window), cx);
        assert_eq!(YeziTheme::global(cx).mode, ThemeMode::Light);
        assert_eq!(Theme::global(cx).mode, ThemeMode::Light);
    });

    // 3. 切回 System 后实时跟随系统外观变更（VibrantDark / Light）
    let _ = handle.update(cx, |_, window, cx| {
        set_theme_preference(ThemePreference::System, Some(window), cx);
        sync_system_appearance_with(WindowAppearance::VibrantDark, Some(window), cx);
        assert_eq!(YeziTheme::global(cx).mode, ThemeMode::Dark);
        assert_eq!(Theme::global(cx).mode, ThemeMode::Dark);
        assert_eq!(
            Theme::global(cx).colors.background,
            YeziPalette::dark().bg_canvas
        );

        sync_system_appearance_with(WindowAppearance::Light, Some(window), cx);
        assert_eq!(YeziTheme::global(cx).mode, ThemeMode::Light);
        assert_eq!(Theme::global(cx).mode, ThemeMode::Light);
        assert_eq!(
            Theme::global(cx).colors.background,
            YeziPalette::light().bg_canvas
        );
    });
}

#[gpui::test]
fn theme_init_reads_persisted_db_settings(cx: &mut TestAppContext) {
    let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut opts = yezi_core::runtime::BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();

    {
        let db = core.state.db().unwrap();
        db.set_setting("theme", "dark").unwrap();
        db.set_setting("ui_scale", "125").unwrap();
        db.set_setting("font_size", "16").unwrap();
    }

    cx.update(|cx| {
        gpui_component::init(cx);
        crate::app_runtime::YeziGlobal::init(cx, core, tokio);
        init(cx);

        let yezi = YeziTheme::global(cx);
        let theme = Theme::global(cx);
        assert_eq!(yezi.preference, ThemePreference::Dark);
        assert_eq!(yezi.mode, ThemeMode::Dark);
        assert_eq!(yezi.ui_scale, UiScale::Scale125);
        assert_eq!(yezi.font_scale, FontScale::Large);
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert_eq!(theme.font_size, px(20.0));
        assert!((f32::from(theme.mono_font_size) - (13.0 * 1.25 * 1.14)).abs() < 1e-4);
    });
}

#[gpui::test]
fn ui_scale_and_font_size_changes_sync_rem_size_and_theme(cx: &mut TestAppContext) {
    let handle = cx.update(|cx| {
        gpui_component::init(cx);
        init(cx);

        cx.open_window(Default::default(), |window, cx| {
            observe_window(window, cx).detach();
            let view = cx.new(|_| EmptyView);
            cx.new(|cx| Root::new(view, window, cx))
        })
        .unwrap()
    });

    let _ = handle.update(cx, |_, window, cx| {
        assert_eq!(window.rem_size(), px(16.0));
        assert_eq!(Theme::global(cx).font_size, px(16.0));
        assert_eq!(Theme::global(cx).mono_font_size, px(13.0));

        set_ui_scale(UiScale::Scale125, Some(window), cx);
        assert_eq!(window.rem_size(), px(20.0));
        assert_eq!(Theme::global(cx).font_size, px(20.0));
        assert_eq!(YeziTheme::global(cx).ui_scale, UiScale::Scale125);
        assert!((f32::from(YeziTheme::global(cx).typography.base) - 16.25).abs() < 1e-4);

        set_font_scale(FontScale::Large, Some(window), cx);
        let expected_base = 13.0 * 1.25 * 1.14;
        assert!((f32::from(YeziTheme::global(cx).typography.base) - expected_base).abs() < 1e-4);
        assert!((f32::from(Theme::global(cx).mono_font_size) - expected_base).abs() < 1e-4);
        assert_eq!(window.rem_size(), px(20.0));

        set_ui_scale(UiScale::Scale150, Some(window), cx);
        set_font_scale(FontScale::Small, Some(window), cx);
        let expected_small = 13.0 * 1.5 * 0.86;
        assert_eq!(window.rem_size(), px(24.0));
        assert_eq!(Theme::global(cx).font_size, px(24.0));
        assert!((f32::from(YeziTheme::global(cx).typography.base) - expected_small).abs() < 1e-4);
        assert!((f32::from(Theme::global(cx).mono_font_size) - expected_small).abs() < 1e-4);
    });
}

/// 将单文件非测试、非注释的代码部分提取出来，并在每个字符串字面量与普通代码段做字面色检查。
fn scan_source_for_literal_colors(rel_path: &str, src: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let lines: Vec<&str> = src.lines().collect();

    let mut in_block_comment = false;
    let mut pending_cfg_test = false;
    let mut test_brace_depth: Option<i32> = None;

    for (idx, raw_line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        if let Some(depth) = test_brace_depth.as_mut() {
            for ch in raw_line.chars() {
                if ch == '{' {
                    *depth += 1;
                } else if ch == '}' {
                    *depth -= 1;
                }
            }
            if *depth <= 0 {
                test_brace_depth = None;
            }
            continue;
        }

        if trimmed.starts_with("#[cfg(test)]") {
            pending_cfg_test = true;
            if raw_line.contains('{') {
                let open = raw_line.matches('{').count() as i32;
                let close = raw_line.matches('}').count() as i32;
                let net = open - close;
                if net > 0 {
                    test_brace_depth = Some(net);
                }
                pending_cfg_test = false;
            }
            continue;
        }

        if pending_cfg_test {
            if raw_line.contains('{') {
                let open = raw_line.matches('{').count() as i32;
                let close = raw_line.matches('}').count() as i32;
                let net = open - close;
                if net > 0 {
                    test_brace_depth = Some(net);
                }
                pending_cfg_test = false;
            } else if trimmed.ends_with(';') {
                pending_cfg_test = false;
            }
            continue;
        }

        // 剥离块注释与行注释，并分别提取非注释代码与字符串字面量
        let mut code_chars = String::new();
        let mut string_literals = Vec::new();
        let chars: Vec<char> = raw_line.chars().collect();
        let mut i = 0;
        let mut in_string = false;
        let mut current_string = String::new();

        while i < chars.len() {
            if in_block_comment {
                if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '/' {
                    in_block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }

            if in_string {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    current_string.push(chars[i]);
                    current_string.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    in_string = false;
                    string_literals.push(std::mem::take(&mut current_string));
                    code_chars.push('"');
                    i += 1;
                    continue;
                }
                current_string.push(chars[i]);
                i += 1;
                continue;
            }

            if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '/' {
                break;
            }
            if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '*' {
                in_block_comment = true;
                i += 2;
                continue;
            }
            if chars[i] == '"' {
                in_string = true;
                code_chars.push('"');
                i += 1;
                continue;
            }

            code_chars.push(chars[i]);
            i += 1;
        }

        let code_lower = code_chars.to_ascii_lowercase();
        if contains_banned_color_call(&code_lower, "rgb")
            || contains_banned_color_call(&code_lower, "rgba")
            || contains_banned_color_call(&code_lower, "hsla")
        {
            violations.push(format!("{rel_path}:{line_no}: {}", trimmed));
            continue;
        }

        if string_literals
            .iter()
            .any(|s| contains_hex_color_literal(s))
        {
            violations.push(format!("{rel_path}:{line_no}: {}", trimmed));
        }
    }

    violations
}

fn contains_banned_color_call(code: &str, fn_name: &str) -> bool {
    let mut search_from = 0;
    while let Some(pos) = code[search_from..].find(fn_name) {
        let abs_pos = search_from + pos;
        let prev_ok = abs_pos == 0
            || !code[..abs_pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let after = &code[abs_pos + fn_name.len()..];
        let trimmed_after = after.trim_start();
        if prev_ok && trimmed_after.starts_with('(') {
            if fn_name == "hsla" {
                return true;
            }
            let inside = trimmed_after[1..].trim_start();
            if inside.starts_with("0x") {
                return true;
            }
        }
        search_from = abs_pos + fn_name.len();
    }
    false
}

fn contains_hex_color_literal(literal: &str) -> bool {
    let bytes = literal.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b != b'#' {
            continue;
        }
        let rest = &bytes[idx + 1..];
        let hex_len = rest.iter().take_while(|c| c.is_ascii_hexdigit()).count();
        if (hex_len == 6 || hex_len == 8)
            && !rest
                .get(hex_len)
                .is_some_and(|next| next.is_ascii_alphanumeric())
        {
            return true;
        }
    }
    false
}

#[test]
fn static_guard_forbids_hardcoded_literal_colors_outside_palette_and_language_table() {
    let allowlisted_files = [
        "theme/palette.rs",
        "theme/tests.rs",
        "modals/developer_profile/model.rs",
    ];

    let mut offenders = Vec::new();
    for file in crate::utils::source_scan::crate_source_files() {
        if allowlisted_files.contains(&file.rel_path.as_str()) {
            continue;
        }
        offenders.extend(scan_source_for_literal_colors(
            &file.rel_path,
            &file.content,
        ));
    }

    assert!(
        offenders.is_empty(),
        "Hardcoded literal colors found outside palette.rs / developer_profile/model.rs:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn static_guard_detector_catches_rgb_hsla_and_hex_but_ignores_comments_and_tests() {
    let sample = r##"
// rgb(0xFF0000) hsla(0.5, 0.5, 0.5, 1.0) "#112233"
#[derive(Debug)]
pub fn ok() {
    let url = "https://github.com/superMC5657/yezi";
    let _ = url;
}
pub fn bad_rgb() { let _ = rgb(0x123456); }
pub fn bad_hsla() { let _ = hsla(0.1, 0.2, 0.3, 1.0); }
pub fn bad_hex() { let _ = "#AABBCC"; }
#[cfg(test)]
mod tests {
    fn ignored_in_test() { let _ = rgb(0xFFFFFF); }
}
"##;
    let found = scan_source_for_literal_colors("sample.rs", sample);
    assert_eq!(found.len(), 3);
    assert!(found[0].contains("bad_rgb"));
    assert!(found[1].contains("bad_hsla"));
    assert!(found[2].contains("bad_hex"));
}

#[gpui::test]
fn controls_cover_all_ui_and_font_scales(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::window::init_components(cx);
        super::init(cx);
        for ui in [
            UiScale::Scale100,
            UiScale::Scale110,
            UiScale::Scale125,
            UiScale::Scale150,
        ] {
            super::set_ui_scale(ui, None, cx);
            for font in [FontScale::Small, FontScale::Standard, FontScale::Large] {
                super::set_font_scale(font, None, cx);
                let t = YeziTheme::global(cx);
                assert_eq!(t.space(36.), gpui::px(36. * ui.factor()));
                assert_eq!(
                    t.control(18.),
                    gpui::px(18. * ui.factor() * font.factor().max(1.))
                );
                assert!(t.control(18.) >= t.typography.xs + t.space(6.));
                assert!(t.control(26.) >= t.typography.base * 1.4 + t.space(6.));
                assert_eq!(t.rem_size(), t.space(16.));
            }
        }
    });
}
