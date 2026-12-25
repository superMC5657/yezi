//! GPUI 按路径合并后台解码并只唤醒订阅该路径的视图。移除资产也会取消旧加载的发布。
#[cfg(test)]
mod bounded_tests;
mod ico;
mod icon_tone;
mod svg;
#[cfg(test)]
mod svg_tests;

use super::icon_store::{
    is_local_image_path, order::Recency, ASSET_CACHE_MAX_ENTRIES, ICON_PRELOAD_BACKOFF_SECS,
    ICON_STORE_MAX_ENTRIES,
};
use gpui::{
    App, AppContext as _, Asset, Entity, Global, ImageAssetLoader, RenderImage, WeakEntity, Window,
};
use std::future::Future;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

// 仅应用图标在后台解码后采样；色调与该次解码结果一起失效。
pub(crate) struct DecodedImage {
    pub(crate) image: Arc<RenderImage>,
    tone: OnceLock<icon_tone::Tone>,
    pub(crate) svg_aspect_ratio: Option<f32>,
}

impl DecodedImage {
    fn new(image: Arc<RenderImage>) -> Self {
        Self {
            image,
            tone: OnceLock::new(),
            svg_aspect_ratio: None,
        }
    }

    pub(crate) fn needs_contrast_plate(&self, dark_theme: bool) -> bool {
        matches!(
            (self.tone.get(), dark_theme),
            (Some(icon_tone::Tone::Dark), true) | (Some(icon_tone::Tone::Light), false)
        )
    }
}

// GPUI 使用非预乘 BGRA；ICO 和 SVG 与普通位图共用一次通道转换。
fn render_rgba(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

const RASTER_LONG_EDGE: u32 = 4096;
const RASTER_ALLOC_BYTES: u64 = 32 * 1024 * 1024;
const ICON_LONG_EDGE: u32 = 256;

fn decode_icon(path: &Path, renderer: gpui::SvgRenderer) -> Option<DecodedImage> {
    use image::ImageFormat;

    // 图标缓存路径可能沿用旧后缀，格式以本次读到的字节为准。
    let bytes = std::fs::read(path).ok()?;
    let decoded = match image::guess_format(&bytes) {
        Ok(ImageFormat::Ico) => DecodedImage::new(ico::decode(&bytes)?),
        // Preserve animation timing and GPUI's existing frame handling.
        Ok(format @ (ImageFormat::Gif | ImageFormat::WebP)) => {
            let kind = gpui::ImageFormat::from_mime_type(format.to_mime_type())?;
            let image = gpui::Image::from_bytes(kind, bytes)
                .to_image_data(renderer)
                .ok()?;
            DecodedImage::new(image)
        }
        Ok(format) => DecodedImage::new(decode_raster_icon(&bytes, format)?),
        Err(_) => svg::decode(&bytes)?,
    };
    let _ = decoded.tone.set(icon_tone::measure(&decoded.image));
    Some(decoded)
}

fn decode_raster_icon(bytes: &[u8], format: image::ImageFormat) -> Option<Arc<RenderImage>> {
    use image::{ImageDecoder as _, ImageReader, Limits};

    let mut limits = Limits::default();
    limits.max_image_width = Some(RASTER_LONG_EDGE);
    limits.max_image_height = Some(RASTER_LONG_EDGE);
    limits.max_alloc = Some(RASTER_ALLOC_BYTES);
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), format);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;

    let (width, height) = decoder.dimensions();
    limits.check_dimensions(width, height).ok()?;
    // from_decoder does not reserve its output, and some decoders ignore max_alloc.
    let rgba_bytes = u64::from(width) * u64::from(height) * 4;
    limits.reserve(decoder.total_bytes().max(rgba_bytes)).ok()?;
    decoder.set_limits(limits).ok()?;

    let orientation = decoder.orientation().ok()?;
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > ICON_LONG_EDGE {
        image = image.thumbnail(ICON_LONG_EDGE, ICON_LONG_EDGE);
    }
    Some(render_rgba(image.into_rgba8()))
}

// 头像、正文插图和徽章不采用应用图标的尺寸预算。
struct LocalImage<const ICON: bool = true>;
impl<const ICON: bool> Asset for LocalImage<ICON> {
    type Source = PathBuf;
    type Output = (Instant, Option<Arc<DecodedImage>>);
    fn load(path: PathBuf, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        let original = (!ICON).then(|| ImageAssetLoader::load(path.clone().into(), cx));
        async move {
            crate::frame_trace::count("image.background_read");
            let result = match original {
                Some(decode) => decode.await.ok().map(DecodedImage::new),
                None => decode_icon(&path, renderer),
            };
            (Instant::now(), result.map(Arc::new))
        }
    }
}

#[derive(Default)]
struct Images {
    paths: HashMap<PathBuf, WeakEntity<PathBuf>>,
    retained: HashMap<PathBuf, Entity<PathBuf>>,
    recency: Recency<PathBuf>,
}
impl Global for Images {}

// 活跃视图独立持有引用；LRU 保留最近使用且暂时离屏的图片。
fn retain_image(path: &PathBuf, window: &mut Window, cx: &mut App) {
    let active = cx
        .default_global::<Images>()
        .paths
        .get(path)
        .and_then(WeakEntity::upgrade);
    let handle = active.unwrap_or_else(|| {
        let handle = cx.new(|_| path.clone());
        let weak = handle.downgrade();
        cx.observe_release(&handle, move |path, cx| {
            let images = cx.default_global::<Images>();
            // 清空会话后，同一路径可能已经交给新的加载任务。
            if images.paths.get(path) == Some(&weak) {
                images.paths.remove(path);
                invalidate(path, cx);
            }
        })
        .detach();
        cx.default_global::<Images>()
            .paths
            .insert(path.clone(), handle.downgrade());
        handle
    });
    let evicted = {
        let images = cx.default_global::<Images>();
        images.recency.touch(path);
        if !images.retained.contains_key(path) {
            images.retained.insert(path.clone(), handle.clone());
        }
        if images.retained.len() > ICON_STORE_MAX_ENTRIES + ASSET_CACHE_MAX_ENTRIES {
            images
                .recency
                .pop_oldest()
                .and_then(|key| images.retained.remove(&key))
        } else {
            None
        }
    };
    drop(evicted);
    window.with_global_id(("local-image", handle.entity_id()).into(), |id, window| {
        window.with_element_state(id, |_: Option<Entity<PathBuf>>, _| ((), handle));
    });
}

pub(crate) fn clear(cx: &mut App) {
    let images = std::mem::take(cx.default_global::<Images>());
    for path in images.paths.into_keys() {
        invalidate(&path, cx);
    }
}

pub(crate) fn invalidate(path: &Path, cx: &mut App) {
    let path = path.to_owned();
    cx.remove_asset::<LocalImage<true>>(&path);
    cx.remove_asset::<LocalImage<false>>(&path);
}

/// 加载中和失败均显示占位。仅在消费者再次出现时复核，不启动周期定时器。
pub(crate) fn local_image(
    path: &PathBuf,
    window: &mut Window,
    cx: &mut App,
    failed: impl FnOnce(&mut App),
) -> Option<Arc<DecodedImage>> {
    local_image_at::<true>(path, window, cx, Instant::now(), failed)
}

fn local_image_at<const ICON: bool>(
    path: &PathBuf,
    window: &mut Window,
    cx: &mut App,
    now: Instant,
    failed: impl FnOnce(&mut App),
) -> Option<Arc<DecodedImage>> {
    if !is_local_image_path(path) {
        return None;
    }
    retain_image(path, window, cx);
    let (checked, image) = window.use_asset::<LocalImage<ICON>>(path, cx)?;
    if should_reload::<ICON>(image.is_some(), now.saturating_duration_since(checked)) {
        cx.remove_asset::<LocalImage<ICON>>(path);
        window.use_asset::<LocalImage<ICON>>(path, cx);
    } else if image.is_none() {
        failed(cx);
    }
    image
}

fn should_reload<const ICON: bool>(loaded: bool, elapsed: Duration) -> bool {
    if !loaded {
        elapsed >= Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS)
    } else {
        // Static icons are replaced by explicit disk-cache invalidation. Other media
        // (including dynamic badges) keep their existing refresh interval.
        !ICON && elapsed >= Duration::from_secs(300)
    }
}

pub(crate) fn asset_image(
    path: &PathBuf,
    cache: Option<&gpui::Entity<super::AssetImageCache>>,
    url: Option<&str>,
    app_id: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let result = local_image_at::<false>(path, window, cx, Instant::now(), |cx| {
        if let (Some(cache), Some(url)) = (cache, url) {
            if super::is_remote_http_url(url)
                && cache.read(cx).peek_cached(url).as_ref() == Some(path)
            {
                cache.update(cx, |c, cx| c.report_decode_failure(url, app_id, cx));
            }
        }
    });
    if let (Some(cache), Some(url), Some(_)) = (cache, url, &result) {
        cache.read(cx).decoded(url);
    }
    result.map(|decoded| decoded.image.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{frame_trace, stores::AssetImageCache};
    use gpui::{Context, IntoElement, Render, TestAppContext, VisualTestContext};

    #[gpui::test]
    async fn active_images_survive_decode_capacity_until_removed(cx: &mut TestAppContext) {
        struct Gallery {
            paths: Vec<PathBuf>,
            ready: usize,
        }
        impl Render for Gallery {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.ready = self
                    .paths
                    .iter()
                    .filter(|path| local_image(path, window, cx, |_| panic!("valid PNG")).is_some())
                    .count();
                gpui::div()
            }
        }
        let count = ICON_STORE_MAX_ENTRIES + ASSET_CACHE_MAX_ENTRIES + 1;
        let dir = tempfile::tempdir().unwrap();
        let png = include_bytes!("../../../../assets/brand/icons/32x32.png");
        let paths: Vec<_> = (0..count)
            .map(|i| {
                let path = dir.path().join(format!("{i}.png"));
                std::fs::write(&path, png).unwrap();
                path
            })
            .collect();
        let first = paths[0].clone();
        let second = paths[1].clone();
        let last = paths[count - 1].clone();
        frame_trace::enable_for_test();
        let view = cx.new(|_| Gallery { paths, ready: 0 });
        let opening = cx.update(|cx| {
            let view = view.clone();
            cx.open_window(Default::default(), move |_, _| view)
        });
        let handle = opening.await.unwrap();
        let mut window = VisualTestContext::from_window(handle.into(), cx);
        let draw = |w: &mut VisualTestContext| {
            w.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        };
        draw(&mut window);
        window.update(|_, cx| assert!(cx.has_asset::<LocalImage>(&first)));
        for _ in 0..3 {
            window.run_until_parked();
            draw(&mut window);
            assert_eq!(view.read_with(&window, |v, _| v.ready), count);
        }
        assert_eq!(frame_trace::value("image.background_read"), count as u64);
        // The oldest insertion is still in use. Touching it must retain it
        // when subsequent frames release all the gallery's strong references.
        view.update(&mut window, |v, cx| {
            v.paths = vec![first.clone()];
            cx.notify();
        });
        draw(&mut window);
        assert_eq!(view.read_with(&window, |v, _| v.ready), 1);
        assert_eq!(frame_trace::value("image.background_read"), count as u64);
        view.update(&mut window, |v, cx| {
            v.paths.clear();
            cx.notify();
        });
        draw(&mut window);
        window.run_until_parked();
        window.update(|_, cx| {
            assert!(cx.has_asset::<LocalImage>(&first));
            assert!(!cx.has_asset::<LocalImage>(&second));
            assert!(cx.has_asset::<LocalImage>(&last));
            clear(cx);
            assert!(!cx.has_asset::<LocalImage>(&last));
        });
    }

    struct Preview {
        path: PathBuf,
        ready: bool,
        failed: bool,
        recheck: bool,
    }
    impl Render for Preview {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            for url in ["HTTP://a", "https://b", "data:image/png;base64,0"] {
                assert!(local_image(&PathBuf::from(url), w, cx, |_| panic!()).is_none());
            }
            let mut now = Instant::now();
            if std::mem::take(&mut self.recheck) {
                now += Duration::from_secs(305);
            }
            for _ in 0..3 {
                self.ready = local_image_at::<true>(&self.path, w, cx, now, |_| self.failed = true)
                    .is_some();
            }
            gpui::div()
        }
    }

    #[gpui::test]
    async fn icon_store_local_decode_is_single_flight_and_uses_explicit_invalidation(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cached.png");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/icons/32x32.png"),
            &path,
        )
        .unwrap();
        frame_trace::enable_for_test();
        let view = cx.new(|_| Preview {
            path: path.clone(),
            ready: false,
            failed: false,
            recheck: false,
        });
        let opening = cx.update(|cx| {
            let view = view.clone();
            cx.open_window(Default::default(), move |_, _| view)
        });
        let handle = opening.await.unwrap();
        let mut window = VisualTestContext::from_window(handle.into(), cx);
        let draw = |w: &mut VisualTestContext| {
            w.run_until_parked();
            w.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            });
        };
        draw(&mut window);
        assert!(view.read_with(&window, |v, _| v.ready));
        assert_eq!(frame_trace::value("image.background_read"), 1);
        std::fs::remove_file(&path).unwrap();
        for _ in 0..10 {
            draw(&mut window);
        }
        assert!(view.read_with(&window, |v, _| v.ready));
        assert_eq!(frame_trace::value("image.background_read"), 1);
        view.update(&mut window, |v, cx| {
            v.recheck = true;
            cx.notify();
        });
        draw(&mut window);
        draw(&mut window);
        assert!(view.read_with(&window, |v, _| v.ready && !v.failed));
        assert_eq!(frame_trace::value("image.background_read"), 1);
        std::fs::write(&path, b"not an image").unwrap();
        view.update(&mut window, |v, cx| {
            invalidate(&path, cx);
            v.failed = false;
            cx.notify();
        });
        draw(&mut window);
        draw(&mut window);
        assert!(view.read_with(&window, |v, _| v.failed && !v.ready));
        let cache = cx.new(|_| AssetImageCache::new());
        let url = "https://example.invalid/a";
        cache.update(&mut window, |c, cx| {
            for retry in [true, false] {
                c.insert_cached(url, path.clone());
                assert_eq!(c.report_decode_failure(url, None, cx), retry);
                assert!(c.peek_cached(url).is_none());
            }
            assert!(c.is_failed_backoff(url));
            assert!(!c.should_request_cached(url));
            clear(cx);
            assert!(!cx.has_asset::<LocalImage>(&path));
        });
        assert_eq!(frame_trace::value("image.background_read"), 2);
    }
}
