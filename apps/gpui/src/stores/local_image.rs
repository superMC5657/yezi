//! GPUI 按路径合并后台解码并只唤醒订阅该路径的视图。移除资产也会取消旧加载的发布。
use super::icon_store::{
    is_local_image_path, ASSET_CACHE_MAX_ENTRIES, ICON_PRELOAD_BACKOFF_SECS, ICON_STORE_MAX_ENTRIES,
};
use gpui::{App, Asset, Global, ImageAssetLoader, RenderImage, Window};
use std::future::Future;
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

struct LocalImage;
impl Asset for LocalImage {
    type Source = PathBuf;
    type Output = (Instant, Option<Arc<RenderImage>>);
    fn load(path: PathBuf, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let decode = ImageAssetLoader::load(path.into(), cx);
        async move {
            crate::frame_trace::count("image.background_read");
            let result = decode.await.ok();
            (Instant::now(), result)
        }
    }
}

#[derive(Default)]
struct Images {
    paths: HashSet<PathBuf>,
    order: VecDeque<PathBuf>,
}
impl Global for Images {}

pub(crate) fn clear(cx: &mut App) {
    let images = std::mem::take(cx.default_global::<Images>());
    for path in images.paths {
        cx.remove_asset::<LocalImage>(&path);
    }
}

pub(crate) fn invalidate(path: &Path, cx: &mut App) {
    cx.remove_asset::<LocalImage>(&path.to_owned());
}

/// 加载中和失败均显示占位。仅在消费者再次出现时复核，不启动周期定时器。
pub(crate) fn local_image(
    path: &PathBuf,
    window: &mut Window,
    cx: &mut App,
    failed: impl FnOnce(&mut App),
) -> Option<Arc<RenderImage>> {
    local_image_at(path, window, cx, Instant::now(), failed)
}

fn local_image_at(
    path: &PathBuf,
    window: &mut Window,
    cx: &mut App,
    now: Instant,
    failed: impl FnOnce(&mut App),
) -> Option<Arc<RenderImage>> {
    if !is_local_image_path(path) {
        return None;
    }
    let images = cx.default_global::<Images>();
    if !images.paths.contains(path) {
        images.paths.insert(path.clone());
        images.order.push_back(path.clone());
        if images.order.len() > ICON_STORE_MAX_ENTRIES + ASSET_CACHE_MAX_ENTRIES {
            let old = images.order.pop_front().unwrap();
            images.paths.remove(&old);
            cx.remove_asset::<LocalImage>(&old);
        }
    }
    let (checked, image) = window.use_asset::<LocalImage>(path, cx)?;
    let ttl = if image.is_some() {
        Duration::from_secs(300)
    } else {
        Duration::from_secs(ICON_PRELOAD_BACKOFF_SECS)
    };
    if now.saturating_duration_since(checked) >= ttl {
        cx.remove_asset::<LocalImage>(path);
        window.use_asset::<LocalImage>(path, cx);
    } else if image.is_none() {
        failed(cx);
    }
    image
}

pub(crate) fn asset_image(
    path: &PathBuf,
    cache: Option<&gpui::Entity<super::AssetImageCache>>,
    url: Option<&str>,
    app_id: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let result = local_image(path, window, cx, |cx| {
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
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{frame_trace, stores::AssetImageCache};
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, VisualTestContext};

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
                self.ready =
                    local_image_at(&self.path, w, cx, now, |_| self.failed = true).is_some();
            }
            gpui::div()
        }
    }

    #[gpui::test]
    fn icon_store_local_decode_is_single_flight_and_rechecks_removed_files(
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
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |_, _| view.clone())
                .unwrap()
        });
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
        assert!(view.read_with(&window, |v, _| v.failed && !v.ready));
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
        assert_eq!(frame_trace::value("image.background_read"), 3);
    }
}
