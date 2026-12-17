//! Trimming the blurry edge of a scan where another scan holds the same ground sharper (design D31).
//! It looks at small grey pictures of the pieces as they lie, never at a scan's own pixels. It cuts only
//! where a neighbour covers the strip, so no ink is lost, and it leaves the overlap wide enough for the
//! seam. No html twin.

use std::collections::HashMap;
use std::sync::Arc;

use super::bounds;
use crate::io::decode::Scan;
use crate::model::crop::Side;
use crate::model::piece::{Bounds, Crop, Piece};

/// Long side of the grey grid in pixels, at most; the preview's own scale caps it too.
const GRID_LONG: f64 = 2600.0;
/// Most pixels of the grey grid.
const GRID_PIXELS: f64 = 8.0e6;
/// Width of one step from the edge inwards, in grid pixels.
const BIN: f64 = 4.0;
/// Overlap that stays after the trims, in sheet pixels (the seam blend is 40).
const KEEP: f64 = 160.0;
/// A step is blurry when the scan holds less than this share of its neighbour's detail ...
const RATIO: f64 = 0.5;
/// ... and the neighbour has at least this much more detail per pixel (grey levels).
const GAP: f64 = 1.0;
/// Pixels with detail in both scans that a step needs before it counts.
const NEED: u32 = 24;
/// Ink pixels without a neighbour that a step may hold and still be cut. More: it is left.
const BARE: u32 = 2;
/// Dark pixels this close (grid pixels) to ground a neighbour covers are blur smeared over from there, not ink.
const SMEAR: i64 = 3;
/// Darker than the paper by this much is ink.
const INK: f32 = 35.0;
/// Cuts under this many sheet pixels are not made.
const LEAST: f64 = 30.0;
/// More pieces than this are not looked at.
const MAX_PIECES: usize = 12;
/// No scan here.
const NONE: u8 = 255;
/// Index 0 to 3 in `Raster::side`.
const SIDES: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

/// One piece drawn on the grid of the whole layout.
struct Raster {
    luma: Vec<f32>,
    /// Modified Laplacian (detail); negative where a neighbour pixel lies outside the piece.
    lap: Vec<f32>,
    /// Nearest edge of the cropped scan (index in `SIDES`), `NONE` where the scan is not.
    side: Vec<u8>,
    /// Sheet pixels to that edge.
    depth: Vec<f32>,
    /// Grey of the paper (80th percentile).
    paper: f32,
}

fn raster(p: &Piece, scan: &Scan, b: &Bounds, k: f64, (w, h): (usize, usize)) -> Raster {
    let pic = &scan.preview;
    let (pw, ph) = (pic.w as usize, pic.h as usize);
    let mut out = Raster { luma: vec![0.0; w * h], lap: vec![-1.0; w * h], side: vec![NONE; w * h], depth: vec![0.0; w * h], paper: 255.0 };
    if pw == 0 || ph == 0 || pic.rgba.len() < pw * ph * 4 {
        return out;
    }
    let grey: Vec<f32> = pic
        .rgba
        .chunks_exact(4)
        .take(pw * ph)
        .map(|px| ((u32::from(px[0]) * 77 + u32::from(px[1]) * 150 + u32::from(px[2]) * 29) >> 8) as f32)
        .collect();
    let (s, c) = p.rot.to_radians().sin_cos();
    let (cw, ch) = p.cropped();
    let (cw, ch) = (f64::from(cw), f64::from(ch));
    let (kx, ky) = (pw as f64 / f64::from(p.w.max(1)), ph as f64 / f64::from(p.h.max(1)));
    let (cl, ct) = (f64::from(p.crop.l), f64::from(p.crop.t));
    let rows = crate::par::map(h, |row| {
        let mut luma = vec![0f32; w];
        let mut side = vec![NONE; w];
        let mut depth = vec![0f32; w];
        let sy = b.min_y + (row as f64 + 0.5) / k;
        for x in 0..w {
            let (dx, dy) = (b.min_x + (x as f64 + 0.5) / k - p.x, sy - p.y);
            let (u, v) = (c * dx + s * dy + cw / 2.0, -s * dx + c * dy + ch / 2.0);
            if !(u >= 0.0 && v >= 0.0 && u < cw && v < ch) {
                continue;
            }
            let gaps = [u, cw - u, v, ch - v];
            let mut at = 0;
            for i in 1..4 {
                if gaps[i] < gaps[at] {
                    at = i;
                }
            }
            side[x] = at as u8;
            depth[x] = gaps[at] as f32;
            let fx = ((u + cl) * kx - 0.5).clamp(0.0, (pw - 1) as f64);
            let fy = ((v + ct) * ky - 0.5).clamp(0.0, (ph - 1) as f64);
            let (x0, y0) = (fx as usize, fy as usize);
            let (x1, y1) = ((x0 + 1).min(pw - 1), (y0 + 1).min(ph - 1));
            let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
            let top = grey[y0 * pw + x0] + (grey[y0 * pw + x1] - grey[y0 * pw + x0]) * tx;
            let bottom = grey[y1 * pw + x0] + (grey[y1 * pw + x1] - grey[y1 * pw + x0]) * tx;
            luma[x] = top + (bottom - top) * ty;
        }
        (luma, side, depth)
    });
    for (row, (luma, side, depth)) in rows.into_iter().enumerate() {
        out.luma[row * w..(row + 1) * w].copy_from_slice(&luma);
        out.side[row * w..(row + 1) * w].copy_from_slice(&side);
        out.depth[row * w..(row + 1) * w].copy_from_slice(&depth);
    }
    let mut hist = [0usize; 256];
    let mut n = 0usize;
    for (&v, &s) in out.luma.iter().zip(&out.side) {
        if s != NONE {
            hist[(v + 0.5).clamp(0.0, 255.0) as usize] += 1;
            n += 1;
        }
    }
    let mut seen = 0usize;
    for (v, &count) in hist.iter().enumerate() {
        seen += count;
        if n > 0 && seen * 100 >= n * 80 {
            out.paper = v as f32;
            break;
        }
    }
    // detail: the modified Laplacian (Nayar and Nakagawa), where all four neighbours are inside the piece
    let lap = crate::par::map(h, |y| {
        let mut line = vec![-1f32; w];
        if y == 0 || y + 1 >= h {
            return line;
        }
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if [i, i - 1, i + 1, i - w, i + w].iter().any(|&j| out.side[j] == NONE) {
                continue;
            }
            let twice = out.luma[i] * 2.0;
            line[x] = (twice - out.luma[i - 1] - out.luma[i + 1]).abs() + (twice - out.luma[i - w] - out.luma[i + w]).abs();
        }
        line
    });
    out.lap = lap.concat();
    out
}

/// What the pixels of one piece, one step from one edge, say.
#[derive(Clone, Copy, Default)]
struct Bin {
    /// Detail of this piece and of the sharpest other piece, summed over `pairs` pixels.
    mine: f64,
    other: f64,
    pairs: u32,
    /// Pixels another piece covers, ink pixels nobody else covers, all pixels.
    covered: u32,
    bare: u32,
    total: u32,
}

/// The steps from each edge of piece `i` inwards, up to `reach` sheet pixels. `w`: width of the grid.
fn gather(i: usize, all: &[Raster], reach: [f64; 4], k: f64, w: usize) -> [Vec<Bin>; 4] {
    let me = &all[i];
    let covers: Vec<bool> = (0..me.side.len()).map(|idx| all.iter().enumerate().any(|(j, o)| j != i && o.side[idx] != NONE)).collect();
    let near = |idx: usize| {
        let (x, y) = ((idx % w) as i64, (idx / w) as i64);
        (-SMEAR..=SMEAR).any(|dy| {
            (-SMEAR..=SMEAR).any(|dx| {
                let (nx, ny) = (x + dx, y + dy);
                nx >= 0 && ny >= 0 && (nx as usize) < w && covers.get(ny as usize * w + nx as usize).copied().unwrap_or(false)
            })
        })
    };
    let mut bins = reach.map(|r| vec![Bin::default(); (r * k / BIN).ceil() as usize + 1]);
    for idx in 0..me.side.len() {
        if me.side[idx] == NONE {
            continue;
        }
        let g = (f64::from(me.depth[idx]) * k / BIN) as usize;
        let Some(bin) = bins[usize::from(me.side[idx])].get_mut(g) else {
            continue;
        };
        bin.total += 1;
        if covers[idx] {
            // the sharpest of the other scans here
            let best = all.iter().enumerate().filter(|&(j, o)| j != i && o.side[idx] != NONE).fold(-1f32, |most, (_, o)| most.max(o.lap[idx]));
            bin.covered += 1;
            if me.lap[idx] >= 0.0 && best >= 0.0 {
                bin.mine += f64::from(me.lap[idx]);
                bin.other += f64::from(best);
                bin.pairs += 1;
            }
        } else if me.luma[idx] < me.paper - INK && !near(idx) {
            bin.bare += 1;
        }
    }
    bins
}

/// Sheet pixels to cut from one edge. Steps are walked from the edge inwards: blurry ones extend the
/// cut, steps with ink nobody else holds stop it, two sharp ones in a row stop it, steps without detail
/// to compare are passed.
fn cut(bins: &[Bin], limit: f64, k: f64) -> f64 {
    let step = BIN / k;
    // overlap depth: steps from the edge that another piece covers by half or more
    let depth = bins.iter().take_while(|b| b.total > 0 && b.covered * 2 >= b.total).count() as f64 * step;
    // two pieces may trim the same overlap from both ends
    let room = ((depth - KEEP) / 2.0).max(0.0).min(limit);
    let (mut last, mut sharp) = (0usize, 0);
    for (n, b) in bins.iter().enumerate() {
        if n as f64 * step >= room || b.bare > BARE {
            break;
        }
        if b.pairs < NEED {
            continue;
        }
        let pairs = f64::from(b.pairs);
        if b.mine < RATIO * b.other && (b.other - b.mine) / pairs >= GAP {
            last = n + 1;
            sharp = 0;
        } else if b.other / pairs >= GAP {
            sharp += 1;
            if sharp >= 2 {
                break;
            }
        }
    }
    if last == 0 {
        return 0.0;
    }
    // one step more, for the soft end of the blur
    ((last + 1) as f64 * step).min(room)
}

/// The cuts to make: piece id, side of its scan, sheet pixels. `limit`: most to cut from one edge, as a
/// share of the piece's length across it. `Err`: why nothing was looked at.
pub fn plan(pieces: &[Piece], images: &HashMap<u32, Arc<Scan>>, limit: f64) -> Result<Vec<(u32, Side, u32)>, &'static str> {
    let shown: Vec<(&Piece, &Arc<Scan>)> = pieces.iter().filter(|p| p.visible).filter_map(|p| Some((p, images.get(&p.id)?))).collect();
    if shown.len() < 2 {
        return Err("it needs two or more pieces");
    }
    if shown.len() > MAX_PIECES {
        return Err("there are too many pieces");
    }
    let list: Vec<Piece> = shown.iter().map(|&(p, _)| p.clone()).collect();
    let b = bounds(&list).ok_or("there is nothing to look at")?;
    let long = b.w().max(b.h());
    if !(long.is_finite() && long >= 1.0) {
        return Err("there is nothing to look at");
    }
    // the grid is never finer than the previews it is drawn from
    let mut k = (GRID_LONG / long).min(1.0);
    for &(p, scan) in &shown {
        if scan.preview.w > 0 {
            k = k.min(f64::from(scan.preview.w) / f64::from(p.w.max(1)));
        }
    }
    k = k.min((GRID_PIXELS / (b.w() * b.h()).max(1.0)).sqrt());
    let (w, h) = ((b.w() * k).ceil() as usize, (b.h() * k).ceil() as usize);
    if w < 8 || h < 8 || !(k > 0.0) {
        return Err("there is nothing to look at");
    }
    let rasters: Vec<Raster> = shown.iter().map(|&(p, scan)| raster(p, scan, &b, k, (w, h))).collect();
    let limit = limit.clamp(0.0, 0.5);
    let limits: Vec<[f64; 4]> = list
        .iter()
        .map(|p| {
            let (cw, ch) = p.cropped();
            let (across_x, across_y) = (f64::from(cw) * limit, f64::from(ch) * limit);
            [across_x, across_x, across_y, across_y]
        })
        .collect();
    let gathered = crate::par::map(list.len(), |i| gather(i, &rasters, limits[i].map(|v| v + KEEP), k, w));
    let mut cuts = Vec::new();
    for (i, bins) in gathered.iter().enumerate() {
        for (s, side) in SIDES.into_iter().enumerate() {
            let sheet_px = cut(&bins[s], limits[i][s], k);
            if sheet_px >= LEAST {
                cuts.push((list[i].id, side, sheet_px.ceil() as u32));
            }
        }
    }
    Ok(cuts)
}

fn value(c: Crop, side: Side) -> u32 {
    match side {
        Side::Left => c.l,
        Side::Top => c.t,
        Side::Right => c.r,
        Side::Bottom => c.b,
    }
}

/// Makes the cuts (the picture stays where it is on the sheet) and tells what was done.
pub fn apply(pieces: &mut [Piece], cuts: &[(u32, Side, u32)]) -> String {
    let mut parts = Vec::new();
    for &(id, side, px) in cuts {
        let Some(p) = pieces.iter_mut().find(|p| p.id == id) else {
            continue;
        };
        let before = value(p.crop, side);
        p.set_crop_side(side, f64::from(before) + f64::from(px));
        let moved = value(p.crop, side).saturating_sub(before);
        if moved > 0 {
            parts.push(format!("R{}C{} {moved} px", p.row + 1, p.col + 1));
        }
    }
    if parts.is_empty() {
        "No blurry overlap edges found.".to_string()
    } else {
        format!("Trimmed blurry edges: {}.", parts.join(", "))
    }
}
