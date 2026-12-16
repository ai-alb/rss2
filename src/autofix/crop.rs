//! What Auto-Fix cuts from a scan: the page box or the drawing's box, a blurry strip and the sheet's
//! edge (html `afSoft`, `afCropFor`, `afInkCrop`, `afPlanCrop`, 2959-2992 and 3225-3312).

use super::bed::{self, PageBox, Shot};
use super::edge;
use crate::io::thumb::Thumb;
use crate::model::piece::Crop;

/// Width of the copy crops are measured on (html `AF.SW`).
const WIDTH: usize = 1000;
/// Side of a sharpness block in pixels, and blocks per step of the walk inwards.
const BLOCK: usize = 16;
const BAND: isize = 2;

/// Blurry strips inside `frame`, as shares of the image width and height: left, top, right, bottom.
fn soft(luma: &[u8], w: usize, h: usize, frame: &PageBox, cap: f64) -> [f64; 4] {
    let mut out = [0.0; 4];
    if cap <= 0.0 {
        return out;
    }
    let at = |share: f64, len: usize| ((share * len as f64).round() as usize).min(len);
    let (x0, y0, x1, y1) = (at(frame.l, w), at(frame.t, h), at(frame.r, w), at(frame.b, h));
    let (nx, ny) = (x1.saturating_sub(x0) / BLOCK, y1.saturating_sub(y0) / BLOCK);
    if nx < 8 || ny < 8 {
        return out;
    }
    let mut ratio: Vec<Option<f32>> = vec![None; nx * ny];
    let mut all = Vec::new();
    let (mut values, mut steps) = ([0u8; BLOCK * BLOCK], [0u8; BLOCK * BLOCK]);
    for by in 0..ny {
        for bx in 0..nx {
            let mut n = 0;
            for y in 0..BLOCK {
                for x in 0..BLOCK {
                    let (px, py) = (x0 + bx * BLOCK + x, y0 + by * BLOCK + y);
                    let i = py * w + px;
                    let v = luma[i];
                    let gx = if px + 1 < w { luma[i + 1].abs_diff(v) } else { 0 };
                    let gy = if py + 1 < h { luma[i + w].abs_diff(v) } else { 0 };
                    values[n] = v;
                    steps[n] = gx.max(gy);
                    n += 1;
                }
            }
            values.sort_unstable();
            let contrast = values[250] - values[5];
            if contrast < 70 {
                continue;
            }
            steps.sort_unstable();
            let r = f32::from(steps[251]) / f32::from(contrast);
            ratio[by * nx + bx] = Some(r);
            all.push(r);
        }
    }
    if all.len() < 40 {
        return out;
    }
    all.sort_by(f32::total_cmp);
    let limit = 0.6 * f64::from(all[all.len() / 2]);
    // mean sharpness of BAND columns (or rows) of blocks starting at `from`
    let band = |from: isize, columns: bool| {
        let (count, across) = if columns { (nx, ny) } else { (ny, nx) };
        let (mut sum, mut n) = (0.0, 0u32);
        for j in from..from + BAND {
            if j < 0 || j >= count as isize {
                continue;
            }
            for k in 0..across {
                let i = if columns { k * nx + j as usize } else { j as usize * nx + k };
                if let Some(r) = ratio[i] {
                    sum += f64::from(r);
                    n += 1;
                }
            }
        }
        (n >= 3).then(|| sum / f64::from(n))
    };
    let walk = |columns: bool, far: bool, len: usize| {
        let count = (if columns { nx } else { ny }) as isize;
        let (mut width, mut k) = (0isize, 0isize);
        while k * BAND < count {
            let from = if far { count - (k + 1) * BAND } else { k * BAND };
            match band(from, columns) {
                Some(m) if m < limit => width = count.min((k + 1) * BAND) * BLOCK as isize,
                Some(_) => break,
                None => {}
            }
            k += 1;
        }
        (width as f64).min(cap * len as f64)
    };
    let (fw, fh) = (x1 - x0, y1 - y0);
    let px = [walk(true, false, fw), walk(false, false, fh), walk(true, true, fw), walk(false, true, fh)];
    for (k, &strip) in px.iter().enumerate() {
        if strip >= 8.0 {
            out[k] = strip / (if k % 2 == 0 { w } else { h }) as f64;
        }
    }
    out
}

/// `None` when the crop would take more than 80 % of a side.
fn plausible(sides: [f64; 4], w: u32, h: u32) -> Option<Crop> {
    let [l, t, r, b] = sides.map(|v| v.round().max(0.0) as u32);
    if f64::from(l) + f64::from(r) > f64::from(w) * 0.8 || f64::from(t) + f64::from(b) > f64::from(h) * 0.8 {
        return None;
    }
    Some(Crop { l, t, r, b })
}

/// Crop to the page box, `inset` percent further in.
fn to_page(page: &PageBox, blur: [f64; 4], w: u32, h: u32, inset: f64) -> Option<Crop> {
    let (fw, fh) = (f64::from(w), f64::from(h));
    let ins = ((page.r - page.l) * fw).min((page.b - page.t) * fh) * inset / 100.0;
    plausible(
        [(page.l + blur[0]) * fw + ins, (page.t + blur[1]) * fh + ins, (1.0 - page.r + blur[2]) * fw + ins, (1.0 - page.b + blur[3]) * fh + ins],
        w,
        h,
    )
}

/// Crop to where the ink is, `pad` percent further out. For a bed that can't be told from the paper.
fn to_ink(s: &Shot, luma: &[u8], w: u32, h: u32, pad: f64, cap: f64) -> Option<Crop> {
    let (columns, rows) = bed::marks(s, bed::paper(s), 1600.0);
    let need = |len: usize| ((0.003 * len as f64).round() as usize).max(3);
    let (x0, x1, y0, y1) = bed::extent(&columns, &rows, need(s.h), need(s.w));
    let (sw, sh) = (s.w as f64, s.h as f64);
    if ((x1 - x0) as f64) < sw * 0.2 || ((y1 - y0) as f64) < sh * 0.2 {
        return None;
    }
    let (x0, x1, y0, y1) = (x0 as f64, (x1 + 1) as f64, y0 as f64, (y1 + 1) as f64);
    let ink = PageBox { l: x0 / sw, t: y0 / sh, r: x1 / sw, b: y1 / sh, found: true };
    let blur = soft(luma, s.w, s.h, &ink, cap);
    let pad = (sw.min(sh) * pad / 100.0).round();
    // a blurry strip is cut a little past its end, any other side gets the padding
    let extra = (sw * 0.01).round();
    let l = if blur[0] > 0.0 { x0 + blur[0] * sw + extra } else { (x0 - pad).max(0.0) };
    let t = if blur[1] > 0.0 { y0 + blur[1] * sh + extra } else { (y0 - pad).max(0.0) };
    let r = if blur[2] > 0.0 { x1 - blur[2] * sw - extra } else { (x1 + pad).min(sw) };
    let b = if blur[3] > 0.0 { y1 - blur[3] * sh - extra } else { (y1 + pad).min(sh) };
    let (kx, ky) = (f64::from(w) / sw, f64::from(h) / sh);
    plausible([l * kx, t * ky, f64::from(w) - r * kx, f64::from(h) - b * ky], w, h)
}

/// The crop for a scan of `w` x `h` pixels with preview `pic`, or `None` to leave it alone.
/// `inset` is in percent, `soft_max` a share of the side.
pub fn plan(pic: &Thumb, w: u32, h: u32, page: &PageBox, inset: f64, soft_max: f64) -> Option<Crop> {
    let s = Shot::new(pic, WIDTH);
    let luma = s.luma();
    let base = if page.found { to_page(page, soft(&luma, s.w, s.h, page, soft_max), w, h, inset) } else { to_ink(&s, &luma, w, h, inset, soft_max) };
    let edge = edge::cuts(&luma, s.w, s.h);
    if edge == [0; 4] {
        return base;
    }
    let (kx, ky) = (f64::from(w) / s.w as f64, f64::from(h) / s.h as f64);
    let px = |cut: usize, k: f64| (cut as f64 * k).round() as u32;
    let c = base.unwrap_or_default();
    let merged = [c.l.max(px(edge[0], kx)), c.t.max(px(edge[1], ky)), c.r.max(px(edge[2], kx)), c.b.max(px(edge[3], ky))];
    plausible(merged.map(f64::from), w, h).or(base)
}
