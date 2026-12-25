use super::*;
use gpui::TestAppContext;
use image::{ImageFormat, Rgba, RgbaImage};

#[gpui::test]
fn large_transparent_png_keeps_ratio_and_background_tone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    let pixels = RgbaImage::from_fn(2048, 1024, |x, y| {
        if (64..1984).contains(&x) && (64..960).contains(&y) {
            Rgba([20, 35, 50, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    pixels.save_with_format(&path, ImageFormat::Png).unwrap();
    let decoded = cx.update(|cx| decode_icon(&path, cx.svg_renderer()).unwrap());
    let size = decoded.image.size(0);
    assert_eq!(
        (usize::from(size.width), usize::from(size.height)),
        (256, 128)
    );
    let bytes = decoded.image.as_bytes(0).unwrap();
    assert_eq!(bytes.len(), 256 * 128 * 4);
    assert_eq!(bytes[3], 0);
    assert_eq!(bytes[(64 * 256 + 128) * 4 + 3], 255);
    assert_eq!(decoded.tone.get(), Some(&icon_tone::Tone::Dark));
    assert!(decoded.needs_contrast_plate(true));
    assert!(!decoded.needs_contrast_plate(false));
}

#[gpui::test]
fn raster_limits_reject_large_or_malformed_png_before_paint(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    RgbaImage::from_pixel(RASTER_LONG_EDGE + 1, 1, Rgba([0, 0, 0, 255]))
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
    cx.update(|cx| assert!(decode_icon(&path, cx.svg_renderer()).is_none()));
    let mut bytes = std::fs::read(&path).unwrap();
    // Invalid PNG header with out-of-policy dimensions and no pixel payload.
    bytes[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    bytes.truncate(33);
    std::fs::write(&path, bytes).unwrap();
    cx.update(|cx| assert!(decode_icon(&path, cx.svg_renderer()).is_none()));
}

#[test]
fn icon_age_does_not_evict_success_and_does_keep_the_failure_backoff() {
    assert!(!should_reload::<true>(true, Duration::from_secs(305)));
    assert!(!should_reload::<true>(
        true,
        Duration::from_secs(24 * 60 * 60)
    ));
    assert!(should_reload::<false>(true, Duration::from_secs(305)));
    let backoff = Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS);
    assert!(!should_reload::<true>(
        false,
        backoff - Duration::from_millis(1)
    ));
    assert!(should_reload::<true>(false, backoff));
}
