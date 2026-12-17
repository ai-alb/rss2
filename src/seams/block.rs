//! Check points of a seam: blocks of the later scan matched against the earlier one (html `pxBlocks`
//! 3973, `pxMatch` 3993, GPU kernel 3786-3870 for the sampling).

use super::affine::{matrix, Affine};
use super::PX;
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// A block of the later scan: top left corner in its image pixels, and the map from its pixels to the
/// pixels of the earlier scan that covers it.
#[derive(Clone, Copy)]
pub struct Block {
    pub x: i64,
    pub y: i64,
    pub anchor: usize,
    pub inv: Affine,
}

/// Block positions on `b` that an earlier scan covers completely, search margin `PX.R` included.
pub fn blocks(b: &Piece, anchors: &[Piece], t: i64) -> Vec<Block> {
    let r = PX.r;
    let mb = matrix(b);
    let invs: Vec<Option<Affine>> = anchors.iter().map(|a| matrix(a).inverse().map(|m| m.after(mb))).collect();
    let lim: Vec<[f64; 4]> = anchors
        .iter()
        .map(|a| [f64::from(a.crop.l), f64::from(a.crop.t), f64::from(a.w.saturating_sub(a.crop.r)), f64::from(a.h.saturating_sub(a.crop.b))])
        .collect();
    let (x1, y1) = (i64::from(b.w) - i64::from(b.crop.r), i64::from(b.h) - i64::from(b.crop.b));
    let step = (t / 2).max(1);
    let mut found = Vec::new();
    let mut y = i64::from(b.crop.t);
    while y + t <= y1 {
        let mut x = i64::from(b.crop.l);
        while x + t <= x1 {
            for (k, inv) in invs.iter().enumerate() {
                let Some(inv) = inv else { continue };
                let [l, tp, rt, bt] = lim[k];
                let inside = (0..4).all(|q| {
                    let u = if q & 1 != 0 { x + t + r } else { x - r };
                    let v = if q & 2 != 0 { y + t + r } else { y - r };
                    let (qx, qy) = inv.apply(u as f64, v as f64);
                    qx >= l && qy >= tp && qx <= rt && qy <= bt
                });
                if inside {
                    found.push(Block { x, y, anchor: k, inv: *inv });
                    break;
                }
            }
            x += step;
        }
        y += step;
    }
    found
}

/// Grey plane of a scan, made once per run: html formula `0.299 R + 0.587 G + 0.114 B` (not the integer
/// one). Reads are edge clamped.
pub struct Grey {
    w: usize,
    h: usize,
    d: Vec<f32>,
}

impl Grey {
    pub fn new(s: &Scan) -> Grey {
        Grey::raw(s.w, s.h, s.channels, &s.data)
    }

    /// The grey plane of loose pixels (1 or 3 bytes per pixel).
    pub fn raw(w: u32, h: u32, channels: u8, data: &[u8]) -> Grey {
        let (w, h) = (w as usize, h as usize);
        let d: Vec<f32> = if channels == 1 {
            data.iter().take(w * h).map(|&v| f32::from(v)).collect()
        } else {
            data.chunks_exact(3).take(w * h).map(|p| f32::from(p[0]) * 0.299 + f32::from(p[1]) * 0.587 + f32::from(p[2]) * 0.114).collect()
        };
        Grey { w, h, d }
    }

    /// Grey of one pixel, edge clamped. 0 for a plane with no pixels.
    pub fn at(&self, x: i64, y: i64) -> f32 {
        if self.w == 0 || self.h == 0 || self.d.len() < self.w * self.h {
            return 0.0;
        }
        let xi = x.clamp(0, self.w as i64 - 1) as usize;
        let yi = y.clamp(0, self.h as i64 - 1) as usize;
        self.d[yi * self.w + xi]
    }
}

/// The T x T grey block of the later scan, row by row.
pub fn template(s: &Grey, x: i64, y: i64, t: usize) -> Vec<f64> {
    let mut v = Vec::with_capacity(t * t);
    for j in 0..t as i64 {
        for i in 0..t as i64 {
            v.push(f64::from(s.at(x + i, y + j)));
        }
    }
    v
}

/// Grey variance of the T x T block (same sums as `template`, nothing kept).
pub fn variance(s: &Grey, x: i64, y: i64, t: usize) -> f64 {
    let (mut sum, mut sq) = (0.0, 0.0);
    for j in 0..t as i64 {
        for i in 0..t as i64 {
            let v = f64::from(s.at(x + i, y + j));
            sum += v;
            sq += v * v;
        }
    }
    let n = (t * t) as f64;
    sq / n - (sum / n) * (sum / n)
}

/// Catmull-Rom weights (a = -0.5) of the four taps round fraction `t`.
pub fn cubic(t: f64) -> [f64; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2]
}

/// The earlier scan seen in the frame of block `b`: S x S pixels, the block plus `r` on every side.
/// Pixel centres: pixel i of the window is at (b.x - r + i + 0.5) in the later scan.
pub fn window(a: &Grey, b: &Block, r: i64, s: usize) -> Vec<f64> {
    let inv = &b.inv;
    let (qx, qy) = inv.apply((b.x - r) as f64 + 0.5, (b.y - r) as f64 + 0.5);
    let (px, py) = (qx - 0.5, qy - 0.5);
    let (ix, iy) = (px.floor(), py.floor());
    let (fx, fy) = (px - ix, py - iy);
    let mut out = vec![0.0; s * s];
    for j in 0..s {
        for i in 0..s {
            let lx = fx + i as f64 * inv.a + j as f64 * inv.c;
            let ly = fy + i as f64 * inv.b + j as f64 * inv.d;
            let (flx, fly) = (lx.floor(), ly.floor());
            let (wx, wy) = (cubic(lx - flx), cubic(ly - fly));
            let x0 = ix as i64 + flx as i64 - 1;
            let y0 = iy as i64 + fly as i64 - 1;
            let mut sum = 0.0;
            for (jj, wyj) in wy.iter().enumerate() {
                let mut row = 0.0;
                for (k, wxk) in wx.iter().enumerate() {
                    row += wxk * f64::from(a.at(x0 + k as i64, y0 + jj as i64));
                }
                sum += row * wyj;
            }
            out[j * s + i] = sum;
        }
    }
    out
}

/// Normalised correlation; flat patches give -1.
fn corr(n: f64, sa: f64, sb: f64, saa: f64, sbb: f64, sab: f64) -> f64 {
    let va = saa - sa * sa / n;
    let vb = sbb - sb * sb / n;
    if va < 1.0 || vb < n * 25.0 {
        -1.0
    } else {
        (sab - sa * sb / n) / (va * vb).sqrt()
    }
}

/// Parabola top through three scores, at most half a pixel away.
fn vertex(a: f64, b: f64, c: f64) -> f64 {
    let q = a - 2.0 * b + c;
    if q < -1e-9 {
        (0.5 * (a - c) / q).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

pub struct Match {
    pub dx: f64,
    pub dy: f64,
    pub score: f64,
}

/// Finds block `t` (T x T) inside `img` (the block plus `r` px on every side). None if not trustworthy
/// (html `pxMatch`: keep exact).
pub fn match_block(t: &[f64], img: &[f64], tt: usize, r: usize) -> Option<Match> {
    let s = tt + 2 * r;
    let w = 2 * r + 1;
    let (mut i1, mut i2) = (vec![0.0f64; s * s], vec![0.0f64; s * s]);
    // running sums over every second pixel, so the quick pass only has to multiply block by image
    for y in 0..s {
        for x in 0..s {
            let k = y * s + x;
            let v = img[k];
            let (l, u) = (x > 1, y > 1);
            i1[k] = v + if l { i1[k - 2] } else { 0.0 } + if u { i1[k - 2 * s] } else { 0.0 } - if l && u { i1[k - 2 * s - 2] } else { 0.0 };
            i2[k] = v * v + if l { i2[k - 2] } else { 0.0 } + if u { i2[k - 2 * s] } else { 0.0 } - if l && u { i2[k - 2 * s - 2] } else { 0.0 };
        }
    }
    let boxsum = |i: &[f64], x: usize, y: usize| {
        let (x1, y1) = (x + tt - 2, y + tt - 2);
        i[y1 * s + x1] - if y > 1 { i[(y - 2) * s + x1] } else { 0.0 } - if x > 1 { i[y1 * s + x - 2] } else { 0.0 }
            + if x > 1 && y > 1 { i[(y - 2) * s + x - 2] } else { 0.0 }
    };
    let (mut n2, mut ta, mut taa) = (0.0f64, 0.0f64, 0.0f64);
    for j in (0..tt).step_by(2) {
        for x in (0..tt).step_by(2) {
            let v = t[j * tt + x];
            n2 += 1.0;
            ta += v;
            taa += v * v;
        }
    }
    let quick = |ox: usize, oy: usize| {
        let mut sab = 0.0;
        for j in (0..tt).step_by(2) {
            let (i, k) = (j * tt, (j + oy) * s + ox);
            for x in (0..tt).step_by(2) {
                sab += t[i + x] * img[k + x];
            }
        }
        corr(n2, ta, boxsum(&i1[..], ox, oy), taa, boxsum(&i2[..], ox, oy), sab)
    };
    let score = |ox: usize, oy: usize| {
        let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for j in 0..tt {
            let (i, k) = (j * tt, (j + oy) * s + ox);
            for x in 0..tt {
                let (u, v) = (t[i + x], img[k + x]);
                sa += u;
                sb += v;
                saa += u * u;
                sbb += v * v;
                sab += u * v;
            }
        }
        corr((tt * tt) as f64, sa, sb, saa, sbb, sab)
    };
    let (mut bx, mut by, mut best) = (0usize, 0usize, -2.0f64);
    for oy in 0..w {
        for ox in 0..w {
            let v = quick(ox, oy);
            if v > best {
                (best, bx, by) = (v, ox, oy);
            }
        }
    }
    let (cx, cy) = (bx, by);
    best = -2.0;
    for oy in cy.saturating_sub(1)..=(w - 1).min(cy + 1) {
        for ox in cx.saturating_sub(1)..=(w - 1).min(cx + 1) {
            let v = score(ox, oy);
            if v > best {
                (best, bx, by) = (v, ox, oy);
            }
        }
    }
    if !(best >= PX.min_score && bx > 0 && by > 0 && bx < w - 1 && by < w - 1) {
        return None;
    }
    let (l, rt, u, d) = (score(bx - 1, by), score(bx + 1, by), score(bx, by - 1), score(bx, by + 1));
    // a straight line alone only fixes one direction: require a real peak both ways
    if !(2.0 * best - l - rt > 0.02 && 2.0 * best - u - d > 0.02) {
        return None;
    }
    Some(Match { dx: bx as f64 - r as f64 + vertex(l, best, rt), dy: by as f64 - r as f64 + vertex(u, best, d), score: best })
}
