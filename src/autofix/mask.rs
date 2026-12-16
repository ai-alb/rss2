//! Edge map of a piece's page area turned by a quarter turn (html `afMask`, 3071-3095).

use super::bed::PageBox;
use super::shift::Mask;
use crate::io::thumb::Thumb;

/// Gradients below this never set the contrast scale.
const FLOOR: f32 = 6.0;

/// Grey copy of the `area` of an RGBA picture averaged to `tw` x `th`.
fn luma(pic: &Thumb, area: &PageBox, tw: usize, th: usize) -> Vec<f32> {
    let full = pic.w as usize;
    let at = |share: f64, len: u32| ((share * f64::from(len)).round() as usize).min(len as usize);
    let (left, top) = (at(area.l, pic.w).min(full.saturating_sub(1)), at(area.t, pic.h).min((pic.h as usize).saturating_sub(1)));
    let (sw, sh) = (at(area.r, pic.w).max(left + 1) - left, at(area.b, pic.h).max(top + 1) - top);
    let mut out = Vec::with_capacity(tw * th);
    for ty in 0..th {
        let y0 = ty * sh / th;
        let y1 = ((ty + 1) * sh / th).clamp(y0 + 1, sh);
        for tx in 0..tw {
            let x0 = tx * sw / tw;
            let x1 = ((tx + 1) * sw / tw).clamp(x0 + 1, sw);
            let mut sum = 0u64;
            for y in y0..y1 {
                for p in pic.rgba[((top + y) * full + left + x0) * 4..((top + y) * full + left + x1) * 4].chunks_exact(4) {
                    sum += u64::from((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8);
                }
            }
            out.push((sum / ((y1 - y0) * (x1 - x0)) as u64) as f32);
        }
    }
    out
}

/// Grey copy of a preview at `w` x `h`, one byte per pixel.
pub fn grey(pic: &Thumb, w: usize, h: usize) -> Vec<u8> {
    luma(pic, &PageBox::WHOLE, w, h).into_iter().map(|v| v as u8).collect()
}

/// `w` x `h` is the image size, `page` the part of it that is mapped, `scale` the map pixels per
/// image pixel, `turn` 0, 90, 180 or 270 degrees clockwise. `pic` is the preview of the image, not empty.
pub fn edge_map(pic: &Thumb, w: u32, h: u32, page: &PageBox, turn: u32, scale: f64) -> Mask {
    let side = |share: f64, v: u32| ((share * f64::from(v) * scale).round() as usize).max(8);
    let (tw, th) = (side(page.r - page.l, w), side(page.b - page.t, h));
    let flat = luma(pic, page, tw, th);
    let (mw, mh) = if turn % 180 == 90 { (th, tw) } else { (tw, th) };
    let mut grey = Vec::with_capacity(mw * mh);
    for y in 0..mh {
        for x in 0..mw {
            let (sx, sy) = match turn {
                90 => (y, th - 1 - x),
                180 => (tw - 1 - x, th - 1 - y),
                270 => (tw - 1 - y, x),
                _ => (x, y),
            };
            grey.push(flat[sy * tw + sx]);
        }
    }
    let mut edges = vec![0.0f32; mw * mh];
    for y in 1..mh - 1 {
        for x in 1..mw - 1 {
            let i = y * mw + x;
            edges[i] = (grey[i + 1] - grey[i - 1]).abs() + (grey[i + mw] - grey[i - mw]).abs();
        }
    }
    let mut sorted = edges.clone();
    sorted.sort_by(f32::total_cmp);
    let contrast = sorted[sorted.len() * 99 / 100].max(FLOOR);
    edges.iter_mut().for_each(|e| *e = (*e / contrast - 0.1).clamp(0.0, 1.0));
    // light blur: tolerates a small tilt
    let mut soft = vec![0.0f32; mw * mh];
    for y in 2..mh - 2 {
        for x in 2..mw - 2 {
            let sum: f32 = (y - 1..=y + 1).map(|r| edges[r * mw + x - 1..=r * mw + x + 1].iter().sum::<f32>()).sum();
            soft[y * mw + x] = sum / 9.0;
        }
    }
    Mask::new(soft, mw, mh)
}
