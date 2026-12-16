//! ICO 是同一图标的不同尺寸，不是动画。优先使用面积最大的可见帧，同尺寸优先高色深。
use gpui::RenderImage;
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use std::{cmp::Reverse, io::Cursor, sync::Arc};

const HEADER: usize = 6;
const ENTRY: usize = 16;
const FRAME_LIMIT: usize = 5 * 1024 * 1024;
const MAX_ATTEMPTS: usize = 16;

fn side(value: u8) -> u32 {
    if value == 0 {
        256
    } else {
        u32::from(value)
    }
}

pub(super) fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let count = u16::from_le_bytes(bytes.get(4..HEADER)?.try_into().ok()?);
    let end = HEADER + usize::from(count) * ENTRY;
    let mut entries: Vec<_> = bytes
        .get(HEADER..end)?
        .as_chunks::<ENTRY>()
        .0
        .iter()
        .collect();
    entries.sort_by_key(|e| Reverse((side(e[0]) * side(e[1]), u16::from_le_bytes([e[6], e[7]]))));

    let mut blank = None;
    // 控制坏帧的重试成本；只在解码时读取该条目的数据，不展开整个目录。
    let visible = entries.into_iter().take(MAX_ATTEMPTS).find_map(|entry| {
        let len = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        if offset < end || len > FRAME_LIMIT {
            return None;
        }
        let payload = bytes.get(offset..offset.checked_add(len)?)?;
        let frame = decode_frame(entry, payload)?;
        if frame.pixels().any(|pixel| pixel.0[3] != 0) {
            Some(frame)
        } else {
            blank.get_or_insert(frame);
            None
        }
    });
    visible.or(blank).map(super::render_rgba)
}

fn decode_frame(entry: &[u8], payload: &[u8]) -> Option<RgbaImage> {
    let single;
    let (data, format) = if matches!(image::guess_format(payload), Ok(ImageFormat::Png)) {
        // 直接解 PNG，以兼容 image 的 ICO 解码器不接受的 RGB / 索引色帧。
        (payload, ImageFormat::Png)
    } else {
        // DIB 帧需要由 ICO 解码器处理双倍高度和 AND 掩码。只包装这一帧，避免串读相邻数据。
        let mut ico = Vec::with_capacity(HEADER + ENTRY + payload.len());
        ico.extend([0, 0, 1, 0, 1, 0]);
        ico.extend_from_slice(&entry[..12]);
        ico.extend(((HEADER + ENTRY) as u32).to_le_bytes());
        ico.extend_from_slice(payload);
        single = ico;
        (single.as_slice(), ImageFormat::Ico)
    };
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let frame = reader.decode().ok()?;
    if frame.width().min(256) != side(entry[0]) || frame.height().min(256) != side(entry[1]) {
        return None;
    }
    Some(frame.into_rgba8())
}

#[cfg(test)]
mod tests;
