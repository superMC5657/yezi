use super::{AppIcon, AppIconFrame};
use crate::{
    frame_trace,
    stores::local_image,
    theme::{self, ThemePreference, YeziTheme},
};
use gpui::{
    div, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window,
};
use std::{fs, path::PathBuf};

struct Icons {
    path: PathBuf,
    badge: bool,
}

impl Render for Icons {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .child(
                AppIcon::new("Demo")
                    .app_id("plain")
                    .local_path(self.path.clone())
                    .force_badge(self.badge),
            )
            .child(
                AppIconFrame::new("Demo")
                    .app_id("framed")
                    .local_path(Some(self.path.clone()))
                    .force_badge(self.badge),
            )
    }
}

fn open(cx: &mut TestAppContext, path: PathBuf) -> (Entity<Icons>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::set_theme_preference(ThemePreference::Dark, None, cx);
    });
    frame_trace::enable_for_test();
    cx.add_window_view(|_, _| Icons { path, badge: false })
}

use Expected::*;
enum Expected {
    Plate,
    Original,
    Badge,
}

fn check_paint(cx: &mut VisualTestContext, expected: Expected) {
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })
    };
    draw(cx);
    cx.run_until_parked();
    draw(cx);

    let selectors = match expected {
        Badge => ["app-icon-fallback-plain", "app-icon-fallback-framed"],
        _ => ["app-icon-image-plain", "app-icon-image-framed"],
    };
    for (index, selector) in selectors.into_iter().enumerate() {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.update(|w, cx| {
            let palette = &YeziTheme::global(cx).palette;
            let mut fills = Vec::new();
            if index == 1 {
                fills.push(palette.bg_input);
            }
            match expected {
                Plate => fills.push(palette.text_primary.opacity(0.88)),
                Badge => fills.push(palette.bg_fill_control),
                Original => {}
            }
            // GPUI 将圆角矩形拆成多个带裁剪区的图元，取中心实际覆盖的背景层。
            let center = bounds.center().scale(w.scale_factor());
            let painted: Vec<_> = w
                .painted_quads()
                .into_iter()
                .filter(|q| q.bounds.contains(&center) && q.content_mask.bounds.contains(&center))
                .map(|q| q.background.as_solid().unwrap())
                .collect();
            assert_eq!(painted, fills, "{selector}");
        });
    }
}

#[gpui::test]
fn transparent_png_switches_plate_without_rereading_the_icon(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ink.png");
    // 8×8 透明 PNG，中央四列为黑色。
    let png = hex::decode(concat!(
        "89504e470d0a1a0a0000000d4948445200000008000000080806000000c40fbe8b",
        "0000001249444154789c63604080ff6818030c63050041a81fe11a63b078",
        "0000000049454e44ae426082"
    ))
    .unwrap();
    fs::write(&path, png).unwrap();
    let (icons, cx) = open(cx, path);
    check_paint(cx, Plate);
    for (mode, expected) in [
        (ThemePreference::Light, Original),
        (ThemePreference::Dark, Plate),
    ] {
        cx.update(|w, cx| theme::set_theme_preference(mode, Some(w), cx));
        check_paint(cx, expected);
    }
    assert_eq!(frame_trace::value("image.background_read"), 1);
    icons.update(cx, |icons, cx| {
        icons.badge = true;
        cx.notify();
    });
    check_paint(cx, Badge);
}

#[gpui::test]
fn svg_plate_follows_decoded_artwork_after_invalidation(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ink.svg");
    let ink = r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><path fill="black" d="M4 4h8v24H4zM20 4h8v24h-8z"/></svg>"#;
    fs::write(&path, ink).unwrap();
    let (_, cx) = open(cx, path.clone());
    check_paint(cx, Plate);
    for (source, expected) in [
        (ink.replace("black", "blue"), Original),
        (ink.into(), Plate),
        ("broken".into(), Badge),
    ] {
        fs::write(&path, source).unwrap();
        cx.update(|_, cx| local_image::invalidate(&path, cx));
        check_paint(cx, expected);
    }
}

#[gpui::test]
fn pale_svg_gets_a_plate_only_on_light_backgrounds(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outline.svg");
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
        <path d="M16 2L29 10V22L16 30L3 22V10Z" stroke="white" fill="white" fill-opacity=".12"/>
    </svg>"#;
    fs::write(&path, svg).unwrap();
    let (_, cx) = open(cx, path);
    check_paint(cx, Original);
    cx.update(|w, cx| theme::set_theme_preference(ThemePreference::Light, Some(w), cx));
    check_paint(cx, Plate);
    cx.update(|w, cx| theme::set_theme_preference(ThemePreference::Dark, Some(w), cx));
    check_paint(cx, Original);
    assert_eq!(frame_trace::value("image.background_read"), 1);
}
