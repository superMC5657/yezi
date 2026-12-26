use super::*;
use crate::assets::YeziIcon;
use crate::components::{copy_icon, CopyMark};
use crate::i18n::t;
use gpui::{
    img, relative, ImageSource, MouseButton, ObjectFit, Pixels, Point, RenderImage,
    StyledImage as _,
};
use gpui_component::{button::Button, h_flex, Disableable, Sizable};

pub(super) struct Preview {
    pub(super) dark: bool,
    urls: Vec<String>,
    index: usize,
    zoom: f32,
    pan: ScrollHandle,
    drag: Option<Point<Pixels>>,
    copied: CopyMark<()>,
    copy_task: Option<gpui::Task<()>>,
    failed: bool,
}

impl Preview {
    fn scale(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(0.5, 8.);
    }

    fn select(&mut self, step: isize) {
        self.index = (self.index as isize + step).rem_euclid(self.urls.len() as isize) as usize;
        self.zoom = 1.;
        self.pan.set_offset(point(px(0.), px(0.)));
        self.copied = Default::default();
        self.copy_task = None;
        self.failed = false;
    }
}

// GPUI keeps decoded pixels in BGRA order. Encode the visible asset off the UI thread.
fn clipboard_image(image: Arc<RenderImage>) -> Option<gpui::Image> {
    use image::ImageEncoder;
    let size = image.size(0);
    let mut pixels = image.as_bytes(0)?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &pixels,
            size.width.0 as u32,
            size.height.0 as u32,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(gpui::Image::from_bytes(gpui::ImageFormat::Png, png))
}

impl AppDetailModal {
    pub(crate) fn dismiss_readme_layer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.preview.take().is_none() && !self.readme_contents {
            return false;
        }
        self.readme_contents = false;
        cx.notify();
        true
    }

    pub(super) fn open_readme_link(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(nav) = &self.readme_nav else { return };
        if let Some(&i) = nav.index.picture_links.get(id) {
            let Some(cache) = &self.asset_cache else {
                return;
            };
            let mut urls = Vec::new();
            let mut selected = None;
            for (pos, url) in nav.index.pictures.iter().enumerate() {
                if cache.read(cx).peek_cached(url).is_some() {
                    if pos == i {
                        selected = Some(urls.len());
                    }
                    urls.push(url.clone());
                }
            }
            let Some(index) = selected else { return };
            self.preview = Some(Preview {
                dark: YeziTheme::global(cx).is_dark(),
                urls,
                index,
                zoom: 1.,
                pan: ScrollHandle::new(),
                drag: None,
                copied: Default::default(),
                copy_task: None,
                failed: false,
            });
        } else {
            nav.jump(id, &self.scroll_handle, cx);
        }
        cx.notify();
    }

    fn adjust_preview(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Preview)) {
        if let Some(preview) = &mut self.preview {
            f(preview);
            cx.notify();
        }
    }

    pub(super) fn render_preview(&self, window: &mut Window, cx: &mut Context<Self>) -> ModalShell {
        let p = self.preview.as_ref().unwrap();
        let url = &p.urls[p.index];
        let locale = Locale::current(cx);
        let image = self.asset_cache.as_ref().and_then(|cache| {
            // 预览替代正文时保留图库路径订阅，资源过期则按正文策略重新请求。
            let store = cache.read(cx);
            for item in &p.urls {
                store.track(item, window);
            }
            let path = store.peek_cached(url).or_else(|| {
                if !cache.read(cx).should_request_cached(url)
                    || YeziGlobal::try_global(cx).is_none()
                {
                    return None;
                }
                cache.update(cx, |store, cx| {
                    store.ensure_cached(url, Some(&self.app_id), cx)
                })
            })?;
            crate::stores::local_image::asset_image(
                &path,
                Some(cache),
                Some(url),
                Some(&self.app_id),
                window,
                cx,
            )
        });
        let zoom = p.zoom;
        let mut tools = h_flex().flex_wrap().items_center().gap(px(6.));
        for (id, key, icon, step, factor) in [
            ("prev", "readme.prev", Some(YeziIcon::ArrowLeft), -1, 1.),
            ("next", "readme.next", Some(YeziIcon::ArrowRight), 1, 1.),
            (
                "out",
                "readme.zoom_out",
                Some(YeziIcon::MinusCircle),
                0,
                0.8,
            ),
            ("reset", "readme.reset", None, 0, 0.),
            ("in", "readme.zoom_in", Some(YeziIcon::Plus), 0, 1.25),
        ] {
            tools = tools.child(
                Button::new(id)
                    .small()
                    .tooltip(t(locale, key))
                    .accessibility_label(t(locale, key))
                    .map(|b| {
                        if let Some(icon) = icon {
                            b.icon(icon)
                        } else {
                            b.label(format!("{:.0}%", zoom * 100.))
                        }
                    })
                    .disabled(step != 0 && p.urls.len() == 1)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.adjust_preview(cx, |p| {
                            if step != 0 {
                                p.select(step)
                            } else if factor == 0. {
                                p.zoom = 1.
                            } else {
                                p.scale(factor)
                            }
                        })
                    })),
            );
        }
        let copy_image = image.clone();
        tools = tools.child(
            Button::new("preview-copy")
                .small()
                .disabled(image.is_none())
                .icon(copy_icon(p.copied.is(&()), YeziIcon::Copy, px(13.), cx))
                .label(t(
                    locale,
                    if p.failed {
                        "readme.failed"
                    } else {
                        "readme.copy_image"
                    },
                ))
                .accessibility_label(t(
                    locale,
                    if p.copied.is(&()) {
                        "readme.copied"
                    } else if p.failed {
                        "readme.failed"
                    } else {
                        "readme.copy_image"
                    },
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some(image) = copy_image.clone() else {
                        return;
                    };
                    let Some(p) = &mut this.preview else {
                        return;
                    };
                    let task = cx
                        .background_executor()
                        .spawn(async move { clipboard_image(image) });
                    // 切图、关闭和再次复制都丢弃上一次任务，避免迟到结果写入剪贴板。
                    p.copy_task = Some(cx.spawn(async move |weak, cx| {
                        let result = task.await;
                        let _ = weak.update(cx, |this, cx| {
                            let Some(p) = &mut this.preview else { return };
                            p.failed = result.is_none();
                            if let Some(image) = result {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
                                CopyMark::mark(
                                    this,
                                    |v| v.preview.as_mut().map(|p| &mut p.copied),
                                    (),
                                    cx,
                                );
                            } else {
                                p.copied = Default::default();
                                cx.notify();
                            }
                        });
                    }));
                })),
        );
        #[cfg(all(test, target_os = "windows"))]
        let tools = {
            let visible = image.as_ref().map(|_| p.index);
            tools.on_children_prepainted(move |bounds, _, _| native_smoke::toolbar(bounds, visible))
        };
        let stage = div()
            .id("readme-preview-stage")
            .size_full()
            .min_h_0()
            .overflow_scroll()
            .track_scroll(&p.pan)
            .on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, window, cx| {
                let dy = ev.delta.pixel_delta(window.line_height()).y;
                if dy != px(0.) {
                    this.adjust_preview(cx, |p| p.scale(if dy > px(0.) { 1.25 } else { 0.8 }));
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.adjust_preview(cx, |p| {
                        if ev.click_count == 2 {
                            p.zoom = 1.;
                        }
                        p.drag = Some(ev.position - p.pan.offset());
                    });
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    this.adjust_preview(cx, |p| {
                        if let Some(origin) = p.drag {
                            p.pan.set_offset(ev.position - origin)
                        }
                    });
                }
            }))
            .when_some(image, |el, image| {
                el.child(
                    img(ImageSource::Render(image))
                        .size(relative(zoom))
                        .object_fit(ObjectFit::Contain),
                )
            });
        ModalShell::new("readme-preview")
            .size(ModalSize::Xl)
            .fill_height()
            .focus_handle(self.focus_handle.clone())
            .scrollable_body(false)
            .title(format!(
                "{}  {} / {}",
                t(locale, "readme.preview"),
                p.index + 1,
                p.urls.len()
            ))
            .header_extra(tools)
            .on_close(cx.listener(|this, _, _, cx| {
                this.dismiss_readme_layer(cx);
            }))
            .body(stage)
    }
}

#[cfg(test)]
impl Preview {
    pub(super) fn position(&self) -> usize {
        self.index
    }
    pub(super) fn next(&mut self) {
        self.select(1)
    }
}

#[cfg(all(test, target_os = "windows"))]
mod native_smoke;
