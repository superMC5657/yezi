//! 对齐 Tauri services/iconTone.ts。仅采样已解码的首帧，不修改渲染用像素。
use gpui::RenderImage;
use std::array;

const SIDE: usize = 32;
const TRANSPARENT_ALPHA: u8 = 16;
const MIN_SOLID_ROW_SHARE: f64 = 0.85;
const VISIBLE_LUMA: f64 = 0.45;
const MIN_VISIBLE_CHROMA: f64 = 0.25;
const MAX_VISIBLE_SHARE: f64 = 0.1;
const MIN_SOLID_DETAIL_SHARE: f64 = 0.01;
const DETAIL_LUMA_DELTA: f64 = 0.12;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Dark,
    Light,
    Neutral,
}

pub(super) fn measure(image: &RenderImage) -> Tone {
    let size = image.size(0);
    let Some(bytes) = image.as_bytes(0) else {
        return Tone::Neutral;
    };
    let (width, height) = (usize::from(size.width), usize::from(size.height));
    if bytes.is_empty()
        || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(bytes.len())
    {
        return Tone::Neutral;
    }
    classify(&sample(bytes, width, height))
}

type Bgra = [u8; 4];
type Grid = [[Bgra; SIDE]; SIDE];

// 小图按像素中心做双线性插值；大图在每格内分区取样，避免格间细笔画被整条漏掉。
// 每格最多读取 4×4 个像素，与原图尺寸无关。
fn axis(len: usize) -> ([[(usize, f64); 4]; SIDE], usize) {
    let scale = len as f64 / SIDE as f64;
    let count = len.div_ceil(SIDE).clamp(2, 4);
    let mut axis = [[(0, 0.0); 4]; SIDE];
    for (i, taps) in axis.iter_mut().enumerate() {
        if count == 2 {
            let pos = ((i as f64 + 0.5) * scale - 0.5).max(0.0);
            let lo = pos as usize;
            taps[0] = (lo, 1.0 - pos.fract());
            taps[1] = ((lo + 1).min(len - 1), pos.fract());
        } else {
            let weight = 1.0 / count as f64;
            for (j, tap) in taps[..count].iter_mut().enumerate() {
                let pos = (i as f64 + (j as f64 + 0.5) * weight) * scale;
                *tap = (pos as usize, weight);
            }
        }
    }
    (axis, count)
}

// 按预乘 alpha 插值，防止透明边缘残留的 RGB 被当作图案。
fn sample(bytes: &[u8], width: usize, height: usize) -> Grid {
    let (xs, nx) = axis(width);
    let (ys, ny) = axis(height);
    array::from_fn(|y| {
        array::from_fn(|x| {
            let mut alpha = 0.0;
            let mut channels = [0.0; 3];
            for &(row, wy) in &ys[y][..ny] {
                for &(col, wx) in &xs[x][..nx] {
                    let offset = 4 * (row * width + col);
                    let weight = f64::from(bytes[offset + 3]) * wx * wy;
                    alpha += weight;
                    for (i, channel) in channels.iter_mut().enumerate() {
                        *channel += f64::from(bytes[offset + i]) * weight;
                    }
                }
            }
            if alpha == 0.0 {
                return [0; 4];
            }
            let [b, g, r] = channels.map(|v| (v / alpha).round() as u8);
            [b, g, r, alpha.round() as u8]
        })
    })
}

fn color([b, g, r, _]: Bgra) -> (f64, bool) {
    let luma = (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0;
    let chroma = f64::from(r.max(g).max(b) - r.min(g).min(b)) / 255.0;
    (luma, chroma > MIN_VISIBLE_CHROMA)
}

fn classify(grid: &Grid) -> Tone {
    let mut first_row = SIDE;
    let mut last_row = 0;
    let mut solid_rows = 0;
    let mut total = 0.0;
    let mut luma_sum = 0.0;
    let mut on_dark = 0.0;
    let mut on_light = 0.0;
    for (y, row) in grid.iter().enumerate() {
        let mut first = SIDE;
        let mut last = 0;
        let mut count = 0;
        for (x, &pixel) in row.iter().enumerate() {
            if pixel[3] < TRANSPARENT_ALPHA {
                continue;
            }
            first = first.min(x);
            last = x;
            count += 1;
            let weight = f64::from(pixel[3]);
            let (luma, colorful) = color(pixel);
            total += weight;
            luma_sum += luma * weight;
            if colorful || luma > VISIBLE_LUMA {
                on_dark += weight;
            }
            if colorful || luma < 1.0 - VISIBLE_LUMA {
                on_light += weight;
            }
        }
        if count > 0 {
            first_row = first_row.min(y);
            last_row = y;
            if count == last - first + 1 {
                solid_rows += 1;
            }
        }
    }
    if total == 0.0 {
        return Tone::Neutral;
    }
    // 实心底上的小字形也算反差细节；无细节的实心剪影仍需判断明暗。
    if f64::from(solid_rows) / (last_row - first_row + 1) as f64 >= MIN_SOLID_ROW_SHARE {
        let mean = luma_sum / total;
        let mut detail = 0.0;
        for &pixel in grid.iter().flatten().filter(|p| p[3] >= TRANSPARENT_ALPHA) {
            let (luma, colorful) = color(pixel);
            if colorful || (luma - mean).abs() > DETAIL_LUMA_DELTA {
                detail += f64::from(pixel[3]);
            }
        }
        if detail / total >= MIN_SOLID_DETAIL_SHARE {
            return Tone::Neutral;
        }
    }
    if on_dark / total < MAX_VISIBLE_SHARE {
        Tone::Dark
    } else if on_light / total < MAX_VISIBLE_SHARE {
        Tone::Light
    } else {
        Tone::Neutral
    }
}

#[cfg(test)]
mod tests {
    use super::{classify, sample, Tone::*, SIDE};

    const CLEAR: [u8; 4] = [0; 4];
    const INK: [u8; 4] = [20, 20, 20, 255];
    const WHITE: [u8; 4] = [245, 245, 245, 255];

    #[test]
    fn strokes_use_alpha_weight_and_a_strict_ten_percent_visibility_cutoff() {
        let mut grid = [[CLEAR; SIDE]; SIDE];
        assert_eq!(classify(&grid), Neutral);
        for row in &mut grid[6..26] {
            row[5] = INK;
            row[25] = INK;
        }
        assert_eq!(classify(&grid), Dark);
        for row in &mut grid[6..9] {
            row[5] = WHITE;
        }
        assert_eq!(classify(&grid), Dark);
        grid[9][5] = WHITE;
        assert_eq!(classify(&grid), Neutral);
        for row in &mut grid[6..26] {
            row[5] = [255, 255, 255, 20];
        }
        assert_eq!(classify(&grid), Dark);
    }

    #[test]
    fn solid_silhouettes_need_contrast_unless_they_have_detail() {
        let mut grid = [[CLEAR; SIDE]; SIDE];
        for row in &mut grid[6..26] {
            row[10..15].fill(INK);
        }
        assert_eq!(classify(&grid), Dark);
        grid[15][12] = WHITE;
        assert_eq!(classify(&grid), Neutral); // 正好 1% 细节
        for row in &mut grid[6..9] {
            row[12] = CLEAR;
        }
        assert_eq!(classify(&grid), Neutral); // 正好 85% 行无缺口
        grid[9][12] = CLEAR;
        assert_eq!(classify(&grid), Dark);
        assert_eq!(classify(&[[WHITE; SIDE]; SIDE]), Light);
    }

    #[test]
    fn bgra_luma_chroma_and_alpha_boundaries() {
        for (pixel, expected) in [
            ([0, 0, 0, 15], Neutral),
            ([0, 0, 0, 16], Dark),
            ([63, 0, 0, 255], Dark),
            ([64, 0, 0, 255], Neutral),
            ([100, 110, 160, 255], Neutral),
            ([160, 110, 100, 255], Dark),
            ([114, 114, 114, 255], Dark),
            ([115, 115, 115, 255], Neutral),
        ] {
            assert_eq!(classify(&[[pixel; SIDE]; SIDE]), expected, "{pixel:?}");
        }
    }

    #[test]
    fn downsampling_preserves_strokes_between_sample_centers() {
        for (background, stroke, expected) in [(CLEAR, INK, Dark), (INK, WHITE, Neutral)] {
            let mut pixels = vec![background; 512 * 512];
            for row in pixels.as_chunks_mut::<512>().0 {
                row[252..260].fill(stroke);
            }
            assert_eq!(classify(&sample(pixels.as_flattened(), 512, 512)), expected);
        }
    }

    #[test]
    fn interpolation_ignores_hidden_rgb_but_keeps_visible_detail() {
        let bytes = [255, 255, 255, 0, 0, 0, 0, 255];
        assert_eq!(classify(&sample(&bytes, 2, 1)), Dark);
        let mut pixels = [INK; 64 * 64];
        for y in 25..39 {
            pixels[y * 64 + 32] = WHITE;
            pixels[y * 64 + 33] = WHITE;
            pixels[y * 64 + 34] = WHITE;
        }
        assert_eq!(classify(&sample(pixels.as_flattened(), 64, 64)), Neutral);
    }
}
