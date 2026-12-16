use super::{render_rgba, DecodedImage};
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, LazyLock};

// 最大常规图标是精选横幅的 96px；以双倍精度光栅化，不让 SVG 自报尺寸控制纹理分配。
const LONG_EDGE: f32 = 192.0;

fn options() -> usvg::Options<'static> {
    static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    });
    let mut options = usvg::Options::default();
    let select = usvg::FontResolver::default_font_selector();
    options.font_resolver.select_font = Box::new(move |font, db| {
        if db.is_empty() {
            *db = FONTS.clone();
        }
        select(font, db).or_else(|| db.faces().next().map(|face| face.id))
    });
    options
}

pub(super) fn decode(bytes: &[u8]) -> Option<DecodedImage> {
    // 与 <img> 一样只渲染自包含的文档；禁止读取 SVG 引用的外部文件。
    let tree = usvg::Tree::from_data_nested(bytes, &options()).ok()?;
    let size = tree.size();
    let ratio = size.width() / size.height();
    let scale = LONG_EDGE / size.width().max(size.height());
    let target = size.scale_by(scale)?.to_int_size();
    let (w, h) = (target.width(), target.height());
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    let transform =
        tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    if !transform.is_valid() || !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let pixels = image::RgbaImage::from_raw(w, h, pixmap.take_demultiplied())?;
    Some(DecodedImage {
        svg_aspect_ratio: Some(ratio),
        ..DecodedImage::new(render_rgba(pixels))
    })
}
