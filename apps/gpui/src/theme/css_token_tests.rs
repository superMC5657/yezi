//! Parity against declarations read from the shipped stylesheet, not test copies.
use crate::theme::{
    FontScale, YeziPalette, YeziRadii, BASE_FONT_2XL, BASE_FONT_BASE, BASE_FONT_LG, BASE_FONT_MD,
    BASE_FONT_SM, BASE_FONT_XL, BASE_FONT_XS, DEFAULT_ICON_BG, FONT_WEIGHT_REGULAR,
    FONT_WEIGHT_SEMIBOLD,
};
use gpui::{Hsla, Rgba};
use std::collections::{BTreeMap, BTreeSet};

type Tokens = BTreeMap<String, String>;
type Result<T> = std::result::Result<T, String>;

fn strip_comments(mut css: &str) -> Result<String> {
    let mut source = String::with_capacity(css.len());
    while let Some((before, rest)) = css.split_once("/*") {
        source.push_str(before);
        source.push(' ');
        (_, css) = rest.split_once("*/").ok_or("unclosed CSS comment")?;
    }
    source.push_str(css);
    Ok(source)
}

fn rules(css: &str) -> Result<BTreeMap<String, Tokens>> {
    let source = strip_comments(css)?;
    let mut css = source.trim();
    let mut rules = BTreeMap::<String, Tokens>::new();
    while !css.is_empty() {
        let (selectors, rest) = css.split_once('{').ok_or("missing opening brace")?;
        let (block, rest) = rest.split_once('}').ok_or("missing closing brace")?;
        let mut entries = Tokens::new();
        for declaration in block.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let (key, value) = declaration
                .split_once(':')
                .ok_or("invalid CSS declaration")?;
            let (key, value) = (key.trim(), value.trim());
            if !key.starts_with("--") {
                continue;
            }
            if value.is_empty() || entries.insert(key.into(), value.into()).is_some() {
                return Err(format!("{selectors}: duplicate or empty token {key}"));
            }
        }
        for selector in selectors.split(',').map(str::trim) {
            if selector.is_empty() {
                return Err("empty CSS selector".into());
            }
            if rules.insert(selector.into(), entries.clone()).is_some() {
                return Err(format!("unexpected repeated CSS rule {selector}"));
            }
        }
        css = rest.trim();
    }
    Ok(rules)
}

fn resolve<'a>(tokens: &'a Tokens, token: &str) -> Result<&'a str> {
    let mut name = token;
    let mut visited = BTreeSet::new();
    loop {
        if !visited.insert(name) {
            return Err(format!("CSS token alias cycle at {name}"));
        }
        let value = tokens
            .get(name)
            .ok_or_else(|| format!("missing CSS token {name}"))?;
        if let Some(alias) = value.strip_prefix("var(").and_then(|s| s.strip_suffix(')')) {
            name = alias.trim();
        } else {
            return Ok(value);
        }
    }
}

#[derive(Debug)]
struct Color([u8; 3], f32);

fn color(input: &str) -> Result<Color> {
    if input == "transparent" || input == "none" {
        return Ok(Color([0, 0, 0], 0.0));
    }
    if let Some(hex) = input
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        let bytes = [
            u8::from_str_radix(&hex[..2], 16).unwrap(),
            u8::from_str_radix(&hex[2..4], 16).unwrap(),
            u8::from_str_radix(&hex[4..], 16).unwrap(),
        ];
        return Ok(Color(bytes, 1.0));
    }
    if let Some(args) = input
        .strip_prefix("rgba(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts = args.split(',').map(str::trim).collect::<Vec<_>>();
        if let [r, g, b, alpha] = parts.as_slice() {
            let byte = |s: &str| s.parse::<u8>().map_err(|_| format!("invalid RGB byte {s}"));
            let a = float(alpha)?;
            if !(0.0..=1.0).contains(&a) {
                return Err(format!("invalid alpha in {input}"));
            }
            return Ok(Color([byte(r)?, byte(g)?, byte(b)?], a));
        }
    }
    Err(format!("unsupported CSS color {input:?}"))
}

fn float(s: &str) -> Result<f32> {
    s.parse::<f32>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("invalid number {s:?}"))
}

fn float_px(s: &str) -> Result<f32> {
    let value = s
        .strip_suffix("px")
        .ok_or_else(|| format!("expected px: {s}"))?;
    float(value)
}

fn shadow_colors(mut value: &str) -> Result<Vec<Color>> {
    if value == "none" {
        return Ok(vec![color(value)?]);
    }
    let mut result = vec![];
    while let Some((_, rest)) = value.split_once("rgba(") {
        let (color_args, tail) = rest.split_once(')').ok_or("unclosed shadow rgba")?;
        result.push(color(&format!("rgba({color_args})"))?);
        value = tail;
    }
    if result.is_empty() {
        return Err("missing shadow colors".into());
    }
    Ok(result)
}

fn assert_color(name: &str, value: Hsla, expected: Color) -> Result<()> {
    let c: Rgba = value.into();
    let bytes = [c.r, c.g, c.b].map(|x| (x * 255.).round() as u8);
    if bytes != expected.0 || (c.a - expected.1).abs() > 1e-4 {
        return Err(format!(
            "{name}: CSS {expected:?}, GPUI {:?}",
            Color(bytes, c.a)
        ));
    }
    Ok(())
}

fn assert_scalar(name: &str, expected: f32, actual: f32) -> Result<()> {
    if (expected - actual).abs() > 1e-4 {
        return Err(format!("{name}: CSS {expected}, GPUI {actual}"));
    }
    Ok(())
}

fn palette(name: &str, css: &Tokens, p: YeziPalette) -> Result<()> {
    let colors = [
        ("--bg-canvas", p.bg_canvas),
        ("--bg-acrylic", p.bg_panel),
        ("--bg-acrylic-thin", p.bg_panel),
        ("--bg-acrylic-card", p.bg_card),
        ("--bg-card", p.bg_card),
        ("--bg-card-hover", p.bg_card_hover),
        ("--bg-surface-flyout", p.bg_popover),
        ("--bg-acrylic-dialog", p.bg_card),
        ("--bg-acrylic-hover", p.bg_hover),
        ("--bg-input", p.bg_input),
        ("--bg-fill-control", p.bg_fill_control),
        ("--bg-fill-control-hover", p.bg_fill_control_hover),
        ("--bg-nav-active", p.bg_nav_active),
        ("--card-bg-subtle", p.card_bg_subtle),
        ("--bg-search-box", p.bg_search_box),
        ("--bg-hero-banner", p.bg_hero_banner),
        ("--hero-glow", p.hero_glow),
        ("--overlay-bg", p.overlay_bg),
        ("--border-subtle", p.border_subtle),
        ("--border-color", p.border_default),
        ("--border-highlight", p.border_highlight),
        ("--border-nav-active", p.border_nav_active),
        ("--focus-ring", p.focus_ring),
        ("--text-primary", p.text_primary),
        ("--text-secondary", p.text_secondary),
        ("--text-tertiary", p.text_tertiary),
        ("--color-nav-active", p.color_nav_active),
        ("--placeholder-search", p.placeholder_search),
        ("--btn-primary-bg", p.btn_primary_bg),
        ("--btn-primary-text", p.btn_primary_text),
        ("--btn-primary-border", p.btn_primary_border),
        ("--btn-primary-hover", p.btn_primary_hover),
        ("--btn-primary-active", p.btn_primary_active),
        ("--btn-secondary-bg", p.btn_secondary_bg),
        ("--btn-secondary-text", p.btn_secondary_text),
        ("--btn-secondary-border", p.btn_secondary_border),
        ("--btn-secondary-hover", p.btn_secondary_hover),
        ("--btn-secondary-hover-text", p.btn_secondary_hover_text),
        ("--btn-secondary-hover-border", p.btn_secondary_hover_border),
        ("--btn-secondary-active", p.btn_secondary_active),
        ("--brand-primary", p.brand_primary),
        ("--brand-subtle", p.brand_subtle),
        ("--status-success", p.status_success),
        ("--status-success-bg", p.status_success_bg),
        ("--status-warning", p.status_warning),
        ("--status-warning-bg", p.status_warning_bg),
        ("--status-danger", p.status_danger),
        ("--status-danger-bg", p.status_danger_bg),
        ("--accent-star", p.accent_star),
    ];
    let mut checked = BTreeSet::new();
    for (token, actual) in colors {
        checked.insert(token);
        let value = resolve(css, token).map_err(|e| format!("{name}.{token}: {e}"))?;
        let expected = color(value).map_err(|e| format!("{name}.{token}: {e}"))?;
        assert_color(&format!("{name}.{token}"), actual, expected)?;
    }
    for (tone, actual) in p.plugin_tones.into_iter().enumerate() {
        let token = format!("--plugin-tone-{tone}");
        let expected = color(resolve(css, &token)?)?;
        assert_color(&format!("{name}.{token}"), actual, expected)?;
    }
    checked.insert("--shadow-rest");
    let mut tints = shadow_colors(resolve(css, "--shadow-rest")?)?;
    if tints.len() != 1 {
        return Err(format!("{name}.--shadow-rest: expected one tint"));
    }
    assert_color(
        &format!("{name}.--shadow-rest"),
        p.shadow_rest,
        tints.remove(0),
    )?;
    checked.insert("--shadow-focus");
    let focus = resolve(css, "--shadow-focus")?;
    let focus_color = if let Some(start) = focus.rfind("var(") {
        let reference = focus[start..]
            .strip_prefix("var(")
            .and_then(|v| v.strip_suffix(')'))
            .ok_or("invalid focus ring color reference")?;
        color(resolve(css, reference.trim())?)?
    } else {
        color(
            focus
                .split_ascii_whitespace()
                .last()
                .ok_or("missing focus ring color")?,
        )?
    };
    assert_color(&format!("{name}.--shadow-focus"), p.focus_ring, focus_color)?;

    for (token, tint) in [
        ("--shadow-modal", p.shadow_modal),
        ("--shadow-popover", p.shadow_popover),
    ] {
        checked.insert(token);
        let mut colors = shadow_colors(resolve(css, token)?)?.into_iter();
        assert_color(
            &format!("{name}.{token}"),
            tint,
            colors
                .next()
                .ok_or_else(|| format!("{name}.{token}: missing shadow"))?,
        )?;
        let rings: Vec<_> = colors.collect();
        if rings.is_empty() {
            return Err(format!("{name}.{token}: missing ring"));
        }
        for ring in rings {
            assert_color(&format!("{name}.{token}:ring"), p.shadow_modal_ring, ring)?;
        }
    }

    let radii = YeziRadii::default();
    for (token, actual) in [
        ("--radius-xs", radii.xs),
        ("--radius-sm", radii.sm),
        ("--radius-md", radii.md),
        ("--radius-lg", radii.lg),
        ("--radius-xl", radii.xl),
        ("--radius-pill", radii.pill),
        ("--radius-dialog", radii.dialog),
    ] {
        checked.insert(token);
        assert_scalar(
            &format!("{name}.{token}"),
            float_px(resolve(css, token)?)?,
            actual.into(),
        )?;
    }
    for (token, actual) in [
        ("--font-weight-regular", FONT_WEIGHT_REGULAR.0),
        ("--font-weight-semibold", FONT_WEIGHT_SEMIBOLD.0),
        ("--font-scale", FontScale::Standard.factor()),
    ] {
        checked.insert(token);
        assert_scalar(
            &format!("{name}.{token}"),
            float(resolve(css, token)?)?,
            actual,
        )?;
    }
    for (token, actual) in [
        ("--font-xs", BASE_FONT_XS),
        ("--font-sm", BASE_FONT_SM),
        ("--font-base", BASE_FONT_BASE),
        ("--font-md", BASE_FONT_MD),
        ("--font-lg", BASE_FONT_LG),
        ("--font-xl", BASE_FONT_XL),
        ("--font-2xl", BASE_FONT_2XL),
    ] {
        checked.insert(token);
        let value = resolve(css, token)?;
        let base = value
            .strip_prefix("calc(")
            .and_then(|v| v.strip_suffix(')'))
            .and_then(|v| v.split_once('*'))
            .filter(|(_, scale)| scale.trim() == "var(--font-scale)")
            .ok_or_else(|| format!("{name}.{token}: expected px × font scale, got {value}"))?;
        assert_scalar(&format!("{name}.{token}"), float_px(base.0.trim())?, actual)?;
    }

    // These are Web layout/typography/animation or CSS-only shadow geometry, not GPUI palette fields.
    let web_only = [
        "--acrylic-blur-modal",
        "--ease-smooth",
        "--font-mono",
        "--font-sans",
        // GPUI 的中等字重按平台取值，见 `FONT_WEIGHT_MEDIUM`
        "--font-weight-medium",
        "--letter-spacing-tight",
        "--letter-spacing-title",
        "--list-row-gap",
        "--list-row-footer-gap",
        "--list-row-header-gap",
        "--list-row-header-width",
        "--list-row-header-width-md",
        "--list-row-min-height",
        "--list-row-padding",
    ];
    for token in css.keys() {
        if !checked.contains(token.as_str())
            && !web_only.contains(&token.as_str())
            && !token.starts_with("--plugin-tone-")
        {
            return Err(format!(
                "{name}: categorize new CSS token {token} as shared or Web-only"
            ));
        }
    }
    Ok(())
}

fn check(css: &str) -> Result<()> {
    let sheets = rules(css)?;
    let mut light = sheets.get(":root").ok_or("missing CSS :root rule")?.clone();
    let mut dark = light.clone();
    if let Some(overrides) = sheets.get(r#"[data-theme="light"]"#) {
        light.extend(overrides.clone());
    }
    dark.extend(
        sheets
            .get(r#"[data-theme="dark"]"#)
            .ok_or("missing CSS dark theme")?
            .clone(),
    );
    palette("light", &light, YeziPalette::light())?;
    palette("dark", &dark, YeziPalette::dark())?;
    for (label, expected) in [
        ("12", FontScale::Small),
        ("small", FontScale::Small),
        ("14", FontScale::Standard),
        ("standard", FontScale::Standard),
        ("16", FontScale::Large),
        ("18", FontScale::Large),
        ("20", FontScale::Large),
        ("medium", FontScale::Large),
        ("large", FontScale::Large),
    ] {
        let scope = format!(r#"[data-font-size="{label}"]"#);
        let scale = sheets
            .get(&scope)
            .ok_or_else(|| format!("missing {scope}"))?;
        assert_scalar(
            &scope,
            float(resolve(scale, "--font-scale")?)?,
            expected.factor(),
        )?;
    }
    Ok(())
}

#[test]
fn shared_css_tokens_match_both_gpui_palettes_and_scales() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tauri/src/styles/tokens.css");
    let css = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read stylesheet {}: {err}", path.display()));
    check(&css).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

#[test]
fn default_icon_stops_match_the_shared_model_gradient() {
    let gradient = DEFAULT_ICON_BG
        .strip_prefix("linear-gradient(")
        .and_then(|s| s.strip_suffix(')'))
        .expect("model's icon background is a linear gradient");
    let stops: Vec<_> = gradient.split(',').map(str::trim).collect();
    let [_, first, last] = stops.as_slice() else {
        panic!("expected two model gradient stops");
    };
    for (name, palette) in [
        ("light", YeziPalette::light()),
        ("dark", YeziPalette::dark()),
    ] {
        assert_color(name, palette.default_icon_bg_start, color(first).unwrap()).unwrap();
        assert_color(name, palette.default_icon_bg_end, color(last).unwrap()).unwrap();
    }
}
