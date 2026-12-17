//! What Auto-Fix cuts from a scan: the page box or the drawing's box and the sheet's edge (html
//! `afCropFor`, `afInkCrop`, `afPlanCrop`, 3225-3312). The html's blurry-strip cut `afSoft` is left out
//! on purpose (user 2026-12-17: it did more harm than good).

use super::bed::{self, PageBox, Shot};
use super::edge;
use crate::io::thumb::Thumb;
use crate::model::piece::Crop;

/// Width of the copy crops are measured on (html `AF.SW`).
const WIDTH: usize = 1000;
/// `None` when the crop would take more than 80 % of a side.
fn plausible(sides: [f64; 4], w: u32, h: u32) -> Option<Crop> {
    let [l, t, r, b] = sides.map(|v| v.round().max(0.0) as u32);
    if f64::from(l) + f64::from(r) > f64::from(w) * 0.8 || f64::from(t) + f64::from(b) > f64::from(h) * 0.8 {
        return None;
    }
    Some(Crop { l, t, r, b })
}

/// Crop to the page box, `inset` percent further in.
fn to_page(page: &PageBox, w: u32, h: u32, inset: f64) -> Option<Crop> {
    let (fw, fh) = (f64::from(w), f64::from(h));
    let ins = ((page.r - page.l) * fw).min((page.b - page.t) * fh) * inset / 100.0;
    plausible(
        [page.l * fw + ins, page.t * fh + ins, (1.0 - page.r) * fw + ins, (1.0 - page.b) * fh + ins],
        w,
        h,
    )
}

/// Crop to where the ink is, `pad` percent further out. For a bed that can't be told from the paper.
fn to_ink(s: &Shot, w: u32, h: u32, pad: f64) -> Option<Crop> {
    let (columns, rows) = bed::marks(s, bed::paper(s), 1600.0);
    let need = |len: usize| ((0.003 * len as f64).round() as usize).max(3);
    let (x0, x1, y0, y1) = bed::extent(&columns, &rows, need(s.h), need(s.w));
    let (sw, sh) = (s.w as f64, s.h as f64);
    if ((x1 - x0) as f64) < sw * 0.2 || ((y1 - y0) as f64) < sh * 0.2 {
        return None;
    }
    let (x0, x1, y0, y1) = (x0 as f64, (x1 + 1) as f64, y0 as f64, (y1 + 1) as f64);
    let pad = (sw.min(sh) * pad / 100.0).round();
    let (l, t, r, b) = ((x0 - pad).max(0.0), (y0 - pad).max(0.0), (x1 + pad).min(sw), (y1 + pad).min(sh));
    let (kx, ky) = (f64::from(w) / sw, f64::from(h) / sh);
    plausible([l * kx, t * ky, f64::from(w) - r * kx, f64::from(h) - b * ky], w, h)
}

/// The crop for a scan of `w` x `h` pixels with preview `pic`, or `None` to leave it alone.
/// `inset` is in percent.
pub fn plan(pic: &Thumb, w: u32, h: u32, page: &PageBox, inset: f64) -> Option<Crop> {
    let s = Shot::new(pic, WIDTH);
    let luma = s.luma();
    let base = if page.found { to_page(page, w, h, inset) } else { to_ink(&s, w, h, inset) };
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
