//! The finishing steps on the stitched picture as a whole (design D22): straighten it by its own lines,
//! and give it borders of one width. Both look at a small grey picture of the pieces as they lie; neither
//! touches a scan's pixels or crop. No html twin.

mod content;
mod sheet;
mod tilt;

use std::collections::HashMap;
use std::sync::Arc;

use crate::io::decode::Scan;
use crate::model::frame::Frame;
use crate::model::piece::{Bounds, Piece};

/// Long side of the grey picture, in pixels.
const LONG: f64 = 1600.0;
/// A tilt below this stays: turning would resample every scan for nothing visible.
const STRAIGHT: f64 = 0.08;
/// Border that "Even borders" aims for at least, as a share of the long side of the writing, where the
/// paper reaches that far.
const LEAST_BORDER: f64 = 0.025;

/// The visible pieces as one small grey picture.
struct Picture {
    w: usize,
    h: usize,
    luma: Vec<u8>,
    /// True where a scan lies.
    cover: Vec<bool>,
    /// True where only the part of a scan beyond its paper edge lies (empty unless asked for).
    cut: Vec<bool>,
    /// Picture pixels per sheet pixel.
    k: f64,
    bounds: Bounds,
}

fn bounds(pieces: &[Piece]) -> Option<Bounds> {
    let mut found: Option<Bounds> = None;
    for p in pieces.iter().filter(|p| p.visible) {
        for (x, y) in p.corners() {
            let b = found.get_or_insert(Bounds { min_x: x, min_y: y, max_x: x, max_y: y });
            (b.min_x, b.min_y) = (b.min_x.min(x), b.min_y.min(y));
            (b.max_x, b.max_y) = (b.max_x.max(x), b.max_y.max(y));
        }
    }
    found
}

/// Draws the pieces from their previews. Where they overlap, the piece whose pixel lies deepest inside
/// its own edges wins, as in the export's blend.
/// With `trim`, what lies beyond a scan's paper edge (`sheet`) does not count as scan.
fn picture(pieces: &[Piece], images: &HashMap<u32, Arc<Scan>>, trim: bool) -> Option<Picture> {
    let b = bounds(pieces)?;
    let long = b.w().max(b.h());
    if !(long.is_finite() && long >= 1.0) {
        return None;
    }
    let k = (LONG / long).min(1.0);
    let (w, h) = ((b.w() * k).ceil() as usize, (b.h() * k).ceil() as usize);
    let shown: Vec<(&Piece, &Arc<Scan>, (f64, f64))> =
        pieces.iter().filter(|p| p.visible).filter_map(|p| Some((p, images.get(&p.id)?, p.rot.to_radians().sin_cos()))).collect();
    let edges: Vec<Option<sheet::Edges>> = crate::par::map(shown.len(), |i| {
        let pic = &shown[i].1.preview;
        let (pw, ph) = (pic.w as usize, pic.h as usize);
        (trim && pic.rgba.len() >= pw * ph * 4).then(|| {
            let grey: Vec<u8> = pic.rgba.chunks_exact(4).map(|p| ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8) as u8).collect();
            sheet::find(&grey, pw, ph)
        })
    });
    let rows = crate::par::map(h, |row| {
        let mut luma = vec![255u8; w];
        let mut cover = vec![false; w];
        let mut cut = vec![false; w];
        let mut depth = vec![-1.0f64; w];
        let sy = b.min_y + (row as f64 + 0.5) / k;
        for (&(p, scan, (s, c)), edge) in shown.iter().zip(&edges) {
            let pic = &scan.preview;
            let (pw, ph) = (pic.w as usize, pic.h as usize);
            if pw == 0 || ph == 0 || pic.rgba.len() < pw * ph * 4 {
                continue;
            }
            let (cw, ch) = p.cropped();
            let (cw, ch) = (f64::from(cw), f64::from(ch));
            let (kx, ky) = (pw as f64 / f64::from(p.w.max(1)), ph as f64 / f64::from(p.h.max(1)));
            for x in 0..w {
                let (dx, dy) = (b.min_x + (x as f64 + 0.5) / k - p.x, sy - p.y);
                let (u, v) = (c * dx + s * dy + cw / 2.0, -s * dx + c * dy + ch / 2.0);
                if !(u >= 0.0 && v >= 0.0 && u < cw && v < ch) {
                    continue;
                }
                let d = u.min(cw - u).min(v).min(ch - v);
                if d <= depth[x] {
                    continue;
                }
                let fx = ((u + f64::from(p.crop.l)) * kx - 0.5).clamp(0.0, (pw - 1) as f64);
                let fy = ((v + f64::from(p.crop.t)) * ky - 0.5).clamp(0.0, (ph - 1) as f64);
                if edge.as_ref().is_some_and(|e| e.outside(fx, fy)) {
                    cut[x] = true;
                    continue;
                }
                depth[x] = d;
                cover[x] = true;
                let (x0, y0) = (fx as usize, fy as usize);
                let (x1, y1) = ((x0 + 1).min(pw - 1), (y0 + 1).min(ph - 1));
                let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
                let at = |x: usize, y: usize| {
                    let o = (y * pw + x) * 4;
                    let px = &pic.rgba[o..o + 3];
                    f64::from((u32::from(px[0]) * 77 + u32::from(px[1]) * 150 + u32::from(px[2]) * 29) >> 8)
                };
                let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
                let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
                luma[x] = (top + (bottom - top) * ty + 0.5) as u8;
            }
        }
        for (out, &covered) in cut.iter_mut().zip(&cover) {
            *out &= !covered;
        }
        (luma, cover, cut)
    });
    let mut luma = Vec::with_capacity(w * h);
    let mut cover = Vec::with_capacity(w * h);
    let mut cut = Vec::with_capacity(w * h);
    for (l, c, x) in rows {
        luma.extend(l);
        cover.extend(c);
        cut.extend(x);
    }
    Some(Picture { w, h, luma, cover, cut, k, bounds: b })
}

/// The turn (degrees, clockwise) that puts the stitched picture upright. `Ok(None)`: it is straight
/// already. `Err`: it has no lines to go by.
pub fn upright(pieces: &[Piece], images: &HashMap<u32, Arc<Scan>>) -> Result<Option<f64>, &'static str> {
    let p = picture(pieces, images, false).ok_or("there is nothing to straighten")?;
    let tilt = tilt::find(&p.luma, &p.cover, p.w, p.h).ok_or("no clear lines to straighten by")?;
    Ok((tilt.abs() >= STRAIGHT).then_some(-tilt))
}

/// Turns the visible pieces together by `degrees` (clockwise) about the middle of the box round them.
pub fn turn(pieces: &mut [Piece], degrees: f64) {
    let Some(b) = bounds(pieces) else {
        return;
    };
    let (cx, cy) = ((b.min_x + b.max_x) / 2.0, (b.min_y + b.max_y) / 2.0);
    let (s, c) = degrees.to_radians().sin_cos();
    for p in pieces.iter_mut().filter(|p| p.visible) {
        let (dx, dy) = (p.x - cx, p.y - cy);
        p.x = cx + c * dx - s * dy;
        p.y = cy + s * dx + c * dy;
        p.rot += degrees;
    }
}

/// The writing and the paper round it, in sheet pixels.
struct Margins {
    /// Box round the writing: left, top, right, bottom.
    area: [f64; 4],
    /// Paper from that box to the scan edge line, or to the end of the scans where none is found.
    paper: [f64; 4],
    bounds: Bounds,
}

fn margins(pieces: &[Piece], images: &HashMap<u32, Arc<Scan>>) -> Result<Margins, &'static str> {
    let p = picture(pieces, images, true).ok_or("there is nothing to measure")?;
    let found = content::find(&p.luma, &p.cover, &p.cut, p.w, p.h).ok_or("no writing found to measure the borders from")?;
    Ok(Margins { area: found.area.map(|v| v as f64 / p.k), paper: found.paper.map(|v| v as f64 / p.k), bounds: p.bounds })
}

/// The canvas that leaves `border` (left, top, right, bottom) round the writing.
fn framed(m: &Margins, border: [f64; 4]) -> Frame {
    let [l, t, r, b] = m.area;
    let px = |v: f64| v.round() as i32;
    Frame { l: px(border[0] - l), t: px(border[1] - t), r: px(r + border[2] - m.bounds.w()), b: px(b + border[3] - m.bounds.h()) }
}

/// Canvas margins that cut every side at its own scan edge and keep all the paper inside (design D26).
pub fn edge_crop(pieces: &[Piece], images: &HashMap<u32, Arc<Scan>>) -> Result<Frame, &'static str> {
    let m = margins(pieces, images)?;
    Ok(framed(&m, m.paper.map(f64::floor)))
}

/// Canvas margins round the writing, and the border made on each side (left, top, right, bottom) in
/// sheet pixels. All sides aim for one width: the narrowest paper margin there is now, at least
/// `LEAST_BORDER`. No side goes past its paper, so no edge line, bed or added white gets in; a side with
/// less paper gets the narrower border.
pub fn even_borders(pieces: &[Piece], images: &HashMap<u32, Arc<Scan>>) -> Result<(Frame, [i32; 4]), &'static str> {
    let m = margins(pieces, images)?;
    let [l, t, r, b] = m.area;
    let narrowest = m.paper.iter().copied().fold(f64::INFINITY, f64::min);
    let aim = narrowest.max((r - l).max(b - t) * LEAST_BORDER);
    let border = m.paper.map(|v| v.min(aim).floor());
    Ok((framed(&m, border), border.map(|v| v as i32)))
}

/// How a turn is told to the user.
pub fn turned_text(degrees: f64) -> String {
    let way = if degrees < 0.0 { "anticlockwise" } else { "clockwise" };
    format!("Straightened {:.2}\u{b0} {way}.", degrees.abs())
}

/// `cover` without everything closer than `by` pixels to a place no scan covers.
fn inner(cover: &[bool], w: usize, h: usize, by: usize) -> Vec<bool> {
    // two passes of running counts: along the rows, then along the columns
    let mut rows = vec![false; cover.len()];
    for y in 0..h {
        let line = &cover[y * w..(y + 1) * w];
        let out = &mut rows[y * w..(y + 1) * w];
        let mut run = 0;
        for x in 0..w {
            run = if line[x] { run + 1 } else { 0 };
            out[x] = run > by;
        }
        run = 0;
        for x in (0..w).rev() {
            run = if line[x] { run + 1 } else { 0 };
            out[x] &= run > by;
        }
    }
    let mut both = vec![false; cover.len()];
    for x in 0..w {
        let mut run = 0;
        for y in 0..h {
            run = if rows[y * w + x] { run + 1 } else { 0 };
            both[y * w + x] = run > by;
        }
        run = 0;
        for y in (0..h).rev() {
            run = if rows[y * w + x] { run + 1 } else { 0 };
            both[y * w + x] &= run > by;
        }
    }
    both
}

/// Pixels clearly darker than the paper, inside `within`.
fn ink(luma: &[u8], within: &[bool]) -> Vec<bool> {
    let mut hist = [0usize; 256];
    let mut n = 0;
    for (&v, _) in luma.iter().zip(within).filter(|&(_, &inside)| inside) {
        hist[usize::from(v)] += 1;
        n += 1;
    }
    let (mut paper, mut seen) = (255usize, 0);
    for (v, &count) in hist.iter().enumerate() {
        seen += count;
        if seen * 100 >= n * 80 {
            paper = v;
            break;
        }
    }
    let limit = paper.saturating_sub(55);
    luma.iter().zip(within).map(|(&v, &inside)| inside && usize::from(v) < limit).collect()
}
