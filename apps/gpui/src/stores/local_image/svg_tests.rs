use super::LocalImage;
use crate::{
    components::{AppIcon, AppIconFrame, AppIconFrameSize},
    frame_trace, theme,
};
use gpui::{
    div, px, size, AppContext as _, Context, DevicePixels, HeadlessAppContext, HeadlessAtlas,
    IntoElement, NoopTextSystem, ParentElement as _, PlatformAtlas, PlatformHeadlessRenderer,
    PolychromeSprite, Render, RenderImage, Scene, Size, Styled as _, Window,
};
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc, sync::Arc};

// 只记录 GPUI 最终提交的图元，不需要 GPU，也不把布局坐标误当作实际绘制范围。
#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Vec<PolychromeSprite>>>);
impl PlatformHeadlessRenderer for Recorder {
    fn render_scene(&mut self, scene: &Scene, _: Size<DevicePixels>) -> gpui::Result<()> {
        self.0.borrow_mut().clone_from(&scene.polychrome_sprites);
        Ok(())
    }

    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> gpui::Result<image::RgbaImage> {
        self.render_scene(scene, size)?;
        Ok(image::RgbaImage::default())
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        Arc::new(HeadlessAtlas::default())
    }
}

struct Icons(PathBuf);

impl Render for Icons {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .child(
                AppIcon::new("Dock")
                    .size(px(22.0))
                    .app_id("dock")
                    .local_path(self.0.clone()),
            )
            .child(
                AppIconFrame::new("Frame")
                    .size(AppIconFrameSize::Lg)
                    .app_id("frame")
                    .local_path(Some(self.0.clone())),
            )
    }
}

fn open(svg: &str) -> (Arc<RenderImage>, Vec<PolychromeSprite>, f32) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("cached.png");
    fs::write(&path, svg).unwrap();
    let recorder = Recorder::default();
    let renderer = recorder.clone();
    let mut cx =
        HeadlessAppContext::with_platform(Arc::new(NoopTextSystem), Arc::new(()), move || {
            Ok(Some(Box::new(renderer.clone())))
        });
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
    });
    frame_trace::enable_for_test();
    let window = cx
        .open_window(size(px(128.), px(96.)), |_, cx| {
            cx.new(|_| Icons(path.clone()))
        })
        .unwrap();
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })
        .unwrap();
    }
    let (image, scale) = cx
        .update_window(window.into(), |_, w, cx| {
            let image = w
                .get_asset::<LocalImage>(&path, cx)
                .unwrap()
                .1
                .unwrap()
                .image
                .clone();
            assert!(w.has_image_atlas_entry(&image));
            (image, w.scale_factor())
        })
        .unwrap();
    cx.capture_screenshot(window.into()).unwrap();
    let mut sprites = recorder.0.take();
    sprites.sort_by_key(|s| s.bounds.center().x);
    assert_eq!(sprites.len(), 2);
    assert_eq!(frame_trace::value("image.background_read"), 1);
    (image, sprites, scale)
}

fn pixel(image: &RenderImage, x: f32, y: f32) -> [u8; 4] {
    let size = image.size(0);
    let (w, h) = (usize::from(size.width), usize::from(size.height));
    let offset = 4 * ((h as f32 * y) as usize * w + (w as f32 * x) as usize);
    image.as_bytes(0).unwrap()[offset..offset + 4]
        .try_into()
        .unwrap()
}

#[test]
fn xml_doctype_and_fractional_pc_render_inherited_gradient() {
    let (image, ..) = open(
        r##"<?xml version="1.0"?>
<!DOCTYPE svg>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
     width="0.375pc" height="0.25pc" viewBox="0 0 48 32">
  <defs>
    <linearGradient id="colors"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient>
    <linearGradient id="g" xlink:href="#colors" gradientUnits="userSpaceOnUse" x2="1pc" gradientTransform="scale(3)"/>
  </defs>
  <rect width="48" height="32" fill="url(#g)"/>
</svg>"##,
    );
    let size = image.size(0);
    assert_eq!(usize::from(size.width) * 2, usize::from(size.height) * 3);
    // 小视口仍需足够的分辨率，不把渐变压成几列色块。
    assert!(usize::from(size.width) >= 96);
    assert!(matches!(
        pixel(&image, 0.25, 0.5),
        [55..=75, 0, 180..=200, 255]
    ));
    assert!(matches!(
        pixel(&image, 0.75, 0.5),
        [180..=200, 0, 55..=75, 255]
    ));
}

#[test]
fn svg_filter_offset_and_blur_preserve_color_and_alpha() {
    let (image, ..) = open(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48">
  <filter id="g" x="-50%" y="-50%" width="300%" height="200%">
    <feOffset dx="24"/><feGaussianBlur stdDeviation="1.5"/>
  </filter>
  <rect width="24" height="48" fill="red" filter="url(#g)"/>
</svg>"#,
    );
    assert_eq!(pixel(&image, 0.25, 0.5), [0; 4]);
    assert_eq!(pixel(&image, 0.75, 0.5), [0, 0, 255, 255]);
    assert!(matches!(
        pixel(&image, 0.5, 0.5),
        [0, 0, 250..=255, 80..=180]
    ));
}

#[test]
fn svg_text_logo_remains_visible() {
    let (image, ..) = open(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 32">
  <text x="4" y="24" font-family="sans-serif" font-size="24">A</text>
</svg>"#,
    );
    assert!(image
        .as_bytes(0)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[3] > 128));
}

fn check_banner(sprites: &[PolychromeSprite], image: &RenderImage, scale: f32, ratio: f32) {
    // 22px 分类缩略图、48px 应用详情图标框（两边各留白 4px）。
    for (sprite, (x, y, edge)) in sprites
        .iter()
        .zip([(11.0, 11.0, 22.0_f32), (46.0, 24.0, 40.0)])
    {
        assert_eq!(sprite.tile.bounds.size, image.size(0));
        let art = sprite.bounds;
        assert!(
            (art.center().x.as_f32() - x * scale).abs() <= 0.5,
            "{art:?}"
        );
        assert!(
            (art.center().y.as_f32() - y * scale).abs() <= 0.5,
            "{art:?}"
        );
        let edge = edge * scale;
        for (actual, expected) in [
            (art.size.width, edge * ratio.min(1.0)),
            (art.size.height, edge * ratio.recip().min(1.0)),
        ] {
            assert!(actual.as_f32() >= 1.0);
            assert!(
                (actual.as_f32() - expected.max(1.0)).abs() <= 1.0,
                "{art:?} vs {expected}"
            );
        }
    }
}

#[test]
fn wide_svg_keeps_both_ends_and_a_visible_short_edge() {
    let (image, sprites, scale) = open(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="3000" height="10">
  <rect width="1500" height="10" fill="red"/><rect x="1500" width="1500" height="10" fill="blue"/>
</svg>"#,
    );
    assert_eq!(pixel(&image, 0.25, 0.5), [0, 0, 255, 255]);
    assert_eq!(pixel(&image, 0.75, 0.5), [255, 0, 0, 255]);
    check_banner(&sprites, &image, scale, 300.0);
}

#[test]
fn tall_svg_with_subpixel_width_stays_centered_and_proportional() {
    let (image, sprites, scale) = open(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width=".25" height="1.5" viewBox="0 0 8 48">
  <rect width="8" height="48" fill="blue"/>
</svg>"#,
    );
    assert_eq!(pixel(&image, 0.5, 0.5), [255, 0, 0, 255]);
    check_banner(&sprites, &image, scale, 1.0 / 6.0);
}
