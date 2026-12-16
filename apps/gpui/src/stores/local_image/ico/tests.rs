use crate::{components::AppIconFrame, frame_trace, stores::local_image, theme};
use gpui::{Context, IntoElement, Render, TestAppContext, Window};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder as _};
use std::path::PathBuf;

// 一张蓝色 Windows DIB（含 AND 掩码）和一张红色 PNG，颜色用于辨认实际选择的帧。
fn dib(side: u8, depth: u8) -> Vec<u8> {
    let n = usize::from(side);
    let mut data = vec![0; 40];
    data[0] = 40;
    data[4] = side;
    data[8] = side * 2;
    data[12] = 1;
    data[14] = depth;
    let pixel = &[255, 0, 0, 255][..usize::from(depth / 8)];
    data.extend(pixel.repeat(n * n));
    data.resize(data.len() + n.div_ceil(32) * 4 * n, 0);
    data
}

fn png(side: u8) -> Vec<u8> {
    let mut data = Vec::new();
    let pixels = [255, 0, 0].repeat(usize::from(side).pow(2));
    PngEncoder::new(&mut data)
        .write_image(&pixels, side.into(), side.into(), ExtendedColorType::Rgb8)
        .unwrap();
    data
}

fn pack(frames: &[(u8, u8, Vec<u8>)]) -> Vec<u8> {
    let mut data = vec![0, 0, 1, 0, frames.len() as u8, 0];
    let mut offset = (6 + frames.len() * 16) as u32;
    for (side, depth, frame) in frames {
        data.extend([*side, *side, 0, 0, 1, 0, *depth, 0]);
        data.extend((frame.len() as u32).to_le_bytes());
        data.extend(offset.to_le_bytes());
        offset += frame.len() as u32;
    }
    for (_, _, frame) in frames {
        data.extend(frame);
    }
    data
}

#[gpui::test]
fn mixed_ico_renders_best_frame_through_app_icon(cx: &mut TestAppContext) {
    struct Icon(PathBuf);
    impl Render for Icon {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            AppIconFrame::new("Mixed")
                .app_id("mixed")
                .local_path(Some(self.0.clone()))
        }
    }
    let dir = tempfile::tempdir().unwrap();
    // 缓存文件的扩展名可能来自 URL，与实际内容不同。
    let path = dir.path().join("cached.png");
    std::fs::write(&path, pack(&[(16, 32, dib(16, 32)), (32, 32, png(32))])).unwrap();
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
    });
    frame_trace::enable_for_test();
    let (_, cx) = cx.add_window_view(|_, _| Icon(path.clone()));
    for _ in 0..2 {
        cx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("app-icon-image-mixed").is_some());
    cx.update(|w, cx| {
        let (_, decoded) = w.get_asset::<local_image::LocalImage>(&path, cx).unwrap();
        let image = decoded.unwrap();
        assert_eq!(usize::from(image.image.size(0).width), 32);
        assert_eq!(&image.image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    });
    assert_eq!(frame_trace::value("image.background_read"), 1);
}

#[test]
fn mixed_ico_prefers_resolution_over_depth_in_either_encoding() {
    for (large, small, color) in [
        (png(32), dib(16, 32), [0, 0, 255, 255]),
        (dib(32, 24), png(16), [255, 0, 0, 255]),
    ] {
        let icon = super::decode(&pack(&[(32, 24, large), (16, 32, small)])).unwrap();
        assert_eq!(usize::from(icon.size(0).width), 32);
        assert_eq!(&icon.as_bytes(0).unwrap()[..4], &color);
        assert_eq!(icon.frame_count(), 1);
    }
}

#[test]
fn invalid_ico_frame_falls_back_to_dib_with_mask_or_rejects_the_icon() {
    let mut blue = dib(16, 32);
    let bottom_left = blue.len() - 16 * 4;
    blue[bottom_left] = 0x80;
    let mut icon = pack(&[(32, 32, png(32)[..16].to_vec()), (16, 32, blue)]);
    let image = super::decode(&icon).unwrap();
    assert_eq!(usize::from(image.size(0).width), 16);
    let pixels = image.as_bytes(0).unwrap();
    assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
    assert_eq!(pixels[15 * 16 * 4 + 3], 0);
    icon.truncate(48);
    assert!(super::decode(&icon).is_none());
    assert!(super::decode(&icon[..5]).is_none());
}

#[test]
fn mixed_ico_prefers_a_visible_frame_but_preserves_intentional_blank_icons() {
    let mut blank = dib(32, 32);
    // 合法的 32 位 DIB：颜色像素中所有 alpha 均为零。
    for pixel in blank[40..40 + 32 * 32 * 4].as_chunks_mut::<4>().0 {
        pixel[3] = 0;
    }
    let mixed = pack(&[(32, 32, blank.clone()), (16, 24, png(16))]);
    let icon = super::decode(&mixed).unwrap();
    assert_eq!(usize::from(icon.size(0).width), 16);
    assert_eq!(&icon.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);

    let icon = super::decode(&pack(&[(32, 32, blank)])).unwrap();
    assert_eq!(usize::from(icon.size(0).width), 32);
    assert!(icon
        .as_bytes(0)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 0));
}
