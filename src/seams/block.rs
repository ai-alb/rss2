//! Check points of a seam: blocks of the later scan matched against the earlier one (html `pxBlocks`
//! 3973, `pxMatch` 3993, GPU kernel 3786-3870 for the sampling).

use std::thread;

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

/// Per image row, the `x0..x1` that any of the `t` wide blocks reads; (0, 0) for none.
pub fn spans(blocks: &[Block], t: i64, h: u32) -> Vec<(usize, usize)> {
    let mut rows = vec![(0usize, 0usize); h as usize];
    for b in blocks {
        let (x0, x1) = (b.x.max(0) as usize, (b.x + t).max(0) as usize);
        let top = (b.y.max(0) as usize).min(rows.len());
        let bottom = ((b.y + t).max(0) as usize).min(rows.len());
        for r in &mut rows[top..bottom] {
            *r = if r.0 >= r.1 { (x0, x1) } else { (r.0.min(x0), r.1.max(x1)) };
        }
    }
    rows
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
        // one band per core: a full scan is tens of megapixels and a reshaped one is made again each round
        let ch = if channels == 1 { 1 } else { 3 };
        let mut d = vec![0.0f32; (data.len() / ch).min(w * h)];
        let part = d.len().div_ceil(thread::available_parallelism().map_or(2, |n| n.get())).max(1);
        thread::scope(|sc| {
            for (out, src) in d.chunks_mut(part).zip(data.chunks(part * ch)) {
                sc.spawn(move || {
                    if ch == 1 {
                        out.iter_mut().zip(src).for_each(|(o, &v)| *o = f32::from(v));
                    } else {
                        for (o, p) in out.iter_mut().zip(src.chunks_exact(3)) {
                            *o = f32::from(p[0]) * 0.299 + f32::from(p[1]) * 0.587 + f32::from(p[2]) * 0.114;
                        }
                    }
                });
            }
        });
        Grey { w, h, d }
    }

    /// A plane made elsewhere: `w` x `h` values, row by row.
    pub fn plane(w: usize, h: usize, d: Vec<f32>) -> Grey {
        Grey { w, h, d }
    }

    /// Whether the `tw` x `th` block at (x, y) lies inside the plane, so that its rows can be read as
    /// they are (no edge clamping).
    fn holds(&self, x: i64, y: i64, tw: i64, th: i64) -> bool {
        x >= 0 && y >= 0 && x + tw <= self.w as i64 && y + th <= self.h as i64 && self.d.len() >= self.w * self.h
    }

    /// Grey of one pixel of 1 or 3 bytes, as `raw` makes it.
    pub fn of(p: &[u8]) -> f32 {
        if p.len() == 1 {
            f32::from(p[0])
        } else {
            f32::from(p[0]) * 0.299 + f32::from(p[1]) * 0.587 + f32::from(p[2]) * 0.114
        }
    }

    /// The 4 x 4 taps from (x, y) weighted by `wx` and `wy`. Inside the plane the rows are read directly;
    /// at an edge each tap is clamped. Same sums in the same order either way.
    fn taps(&self, x: i64, y: i64, wx: &[f64; 4], wy: &[f64; 4]) -> f64 {
        let inside = x >= 0 && y >= 0 && x + 3 < self.w as i64 && y + 3 < self.h as i64 && self.d.len() >= self.w * self.h;
        let mut sum = 0.0;
        for (j, wyj) in wy.iter().enumerate() {
            let mut row = 0.0;
            if inside {
                let at = (y as usize + j) * self.w + x as usize;
                for (wxk, &v) in wx.iter().zip(&self.d[at..at + 4]) {
                    row += wxk * f64::from(v);
                }
            } else {
                for (k, wxk) in wx.iter().enumerate() {
                    row += wxk * f64::from(self.at(x + k as i64, y + j as i64));
                }
            }
            sum += row * wyj;
        }
        sum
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
    if s.holds(x, y, t as i64, t as i64) {
        for j in 0..t {
            let at = (y as usize + j) * s.w + x as usize;
            v.extend(s.d[at..at + t].iter().map(|&p| f64::from(p)));
        }
        return v;
    }
    for j in 0..t as i64 {
        for i in 0..t as i64 {
            v.push(f64::from(s.at(x + i, y + j)));
        }
    }
    v
}

/// Grey variance of the T x T block (same sums in the same order as `template` gives, nothing kept).
pub fn variance(s: &Grey, x: i64, y: i64, t: usize) -> f64 {
    let (mut sum, mut sq) = (0.0, 0.0);
    if s.holds(x, y, t as i64, t as i64) {
        for j in 0..t {
            let at = (y as usize + j) * s.w + x as usize;
            for &p in &s.d[at..at + t] {
                let v = f64::from(p);
                sum += v;
                sq += v * v;
            }
        }
    } else {
        for j in 0..t as i64 {
            for i in 0..t as i64 {
                let v = f64::from(s.at(x + i, y + j));
                sum += v;
                sq += v * v;
            }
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
            out[j * s + i] = a.taps(x0, y0, &wx, &wy);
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

/// Lanes of the running sums below. The compiler only uses the vector unit on a float sum when the sum
/// is already split like this (it may not reorder the additions itself).
const LANES: usize = 8;

/// Sum of a[i] * b[i].
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let (ac, bc) = (a.chunks_exact(LANES), b.chunks_exact(LANES));
    let rest: f64 = ac.remainder().iter().zip(bc.remainder()).map(|(x, y)| x * y).sum();
    let mut lane = [0.0f64; LANES];
    for (x, y) in ac.zip(bc) {
        for i in 0..LANES {
            lane[i] += x[i] * y[i];
        }
    }
    lane.iter().sum::<f64>() + rest
}

/// The sums (a, a a) of a run, added to `out`. Lane by lane the same additions, in the same order, as
/// `add_cross` makes for its own two sums.
fn add_own(a: &[f64], out: &mut [[f64; LANES]; 2]) {
    let ac = a.chunks_exact(LANES);
    for &u in ac.remainder() {
        out[0][0] += u;
        out[1][0] += u * u;
    }
    for x in ac {
        for i in 0..LANES {
            let u = x[i];
            out[0][i] += u;
            out[1][i] += u * u;
        }
    }
}

/// The sums (b, b b, a b) of two runs of equal length, added to `out`.
fn add_cross(a: &[f64], b: &[f64], out: &mut [[f64; LANES]; 3]) {
    let (ac, bc) = (a.chunks_exact(LANES), b.chunks_exact(LANES));
    for (&u, &v) in ac.remainder().iter().zip(bc.remainder()) {
        out[0][0] += v;
        out[1][0] += v * v;
        out[2][0] += u * v;
    }
    for (x, y) in ac.zip(bc) {
        for i in 0..LANES {
            let (u, v) = (x[i], y[i]);
            out[0][i] += v;
            out[1][i] += v * v;
            out[2][i] += u * v;
        }
    }
}

/// Every second pixel of a `side` wide square, starting at (x, y), packed row by row.
fn every_second(d: &[f64], side: usize, x: usize, y: usize) -> Vec<f64> {
    (y..side).step_by(2).flat_map(|j| d[j * side + x..(j + 1) * side].iter().step_by(2).copied()).collect()
}

/// Lanes of one `f32` running sum in the quick pass: one vector register.
const WIDE: usize = 8;

/// Sum of block times image in `f32`, for `N` image starting places at once (the block is loaded once
/// for all of them). `half` (a multiple of `WIDE`) is the row length, `across` the image's row step.
fn dots<const N: usize>(block: &[f32], half: usize, across: usize, images: [&[f32]; N]) -> [f32; N] {
    let mut acc = [[0.0f32; WIDE]; N];
    for (j, row) in block.chunks_exact(half).enumerate() {
        let at = j * across;
        let rows: [&[f32]; N] = std::array::from_fn(|n| &images[n][at..at + half]);
        for (c, t) in row.chunks_exact(WIDE).enumerate() {
            let Ok(t) = <&[f32; WIDE]>::try_from(t) else { continue };
            for (lane, image) in acc.iter_mut().zip(&rows) {
                let Ok(v) = <&[f32; WIDE]>::try_from(&image[c * WIDE..(c + 1) * WIDE]) else { continue };
                for i in 0..WIDE {
                    lane[i] += t[i] * v[i];
                }
            }
        }
    }
    acc.map(|lane| lane.iter().sum())
}

pub struct Match {
    pub dx: f64,
    pub dy: f64,
    pub score: f64,
}

/// Tables of `match_block`, kept for the next call on the same thread: a run matches hundreds of blocks
/// in a row, and these tables are tens of kilobytes each.
#[derive(Default)]
struct Scratch {
    i1: Vec<f64>,
    i2: Vec<f64>,
    low: [Vec<f32>; 4],
    rough: Vec<(f64, f64)>,
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
}

/// Finds block `t` (T x T) inside `img` (the block plus `r` px on every side). None if not trustworthy
/// (html `pxMatch`: keep exact).
pub fn match_block(t: &[f64], img: &[f64], tt: usize, r: usize) -> Option<Match> {
    SCRATCH.with(|cell| match cell.try_borrow_mut() {
        Ok(mut scratch) => match_in(t, img, tt, r, &mut scratch),
        Err(_) => match_in(t, img, tt, r, &mut Scratch::default()),
    })
}

fn match_in(t: &[f64], img: &[f64], tt: usize, r: usize, scratch: &mut Scratch) -> Option<Match> {
    let s = tt + 2 * r;
    let w = 2 * r + 1;
    let Scratch { i1, i2, low, rough } = scratch;
    // Running sums over every second pixel, so the quick pass only has to multiply block by image. The
    // tables have two extra zero rows and columns in front: a sum that reaches over the edge reads a
    // zero there (the same `+ 0.0` the edge tests used to leave out), so no test is needed.
    let sp = s + 2;
    i1.clear();
    i1.resize(sp * sp, 0.0);
    i2.clear();
    i2.resize(sp * sp, 0.0);
    for y in 0..s {
        for x in 0..s {
            let k = (y + 2) * sp + x + 2;
            let v = img[y * s + x];
            i1[k] = v + i1[k - 2] + i1[k - 2 * sp] - i1[k - 2 * sp - 2];
            i2[k] = v * v + i2[k - 2] + i2[k - 2 * sp] - i2[k - 2 * sp - 2];
        }
    }
    let (i1, i2) = (&i1[..], &i2[..]);
    // sum over the (tt - 2) wide square of the every-second lattice that starts at (x, y)
    let boxsum = |i: &[f64], x: usize, y: usize| {
        let (x1, y1) = (x + tt, y + tt);
        i[y1 * sp + x1] - i[y * sp + x1] - i[y1 * sp + x] + i[y * sp + x]
    };
    // the quick pass reads every second pixel: the block packed, the image once for each of the four
    // (odd / even) starting places
    let half = tt / 2;
    let small = every_second(t, tt, 0, 0);
    let across = s / 2;
    for (p, plane) in low.iter_mut().enumerate() {
        // minus 128 keeps the numbers, and so the rounding errors, small
        let (px, py) = (p & 1, p >> 1);
        plane.clear();
        for jy in 0..across {
            let row = (py + 2 * jy) * s + px;
            for jx in 0..across {
                plane.push((img[row + 2 * jx] - 128.0) as f32);
            }
        }
    }
    let low = &low[..];
    let n2 = small.len() as f64;
    let ta: f64 = small.iter().sum();
    let taa = dot(&small, &small);
    let quick = |ox: usize, oy: usize| {
        let mut line = vec![0.0f64; half];
        let mut sab = 0.0;
        for (j, row) in small.chunks_exact(half).enumerate() {
            let at = (oy + 2 * j) * s + ox;
            for (c, v) in line.iter_mut().enumerate() {
                *v = img[at + 2 * c];
            }
            sab += dot(row, &line);
        }
        corr(n2, ta, boxsum(i1, ox, oy), taa, boxsum(i2, ox, oy), sab)
    };
    // the sums of the block itself do not depend on the offset: once, in the lane order `add_cross` uses
    let mut own = [[0.0f64; LANES]; 2];
    for row in t.chunks_exact(tt) {
        add_own(row, &mut own);
    }
    let [fa, faa] = own.map(|lanes| lanes.iter().sum::<f64>());
    let score = |ox: usize, oy: usize| {
        let mut sums = [[0.0f64; LANES]; 3];
        for (j, row) in t.chunks_exact(tt).enumerate() {
            let k = (j + oy) * s + ox;
            add_cross(row, &img[k..k + tt], &mut sums);
        }
        let [sb, sbb, sab] = sums.map(|lanes| lanes.iter().sum::<f64>());
        corr((tt * tt) as f64, fa, sb, faa, sbb, sab)
    };
    // The quick pass only has to say WHICH offset `quick` scores highest. All offsets are first scored in
    // f32 (twice as many numbers per instruction), each with a bound on how far off that can be; only the
    // ones that could still be the highest are then scored by `quick` itself. Same winner, ties included.
    // Block minus its mean and image minus 128 keep the numbers, and so the rounding errors, small.
    let mean = ta / n2;
    let centred: Vec<f32> = small.iter().map(|&v| (v - mean) as f32).collect();
    let spread: f64 = small.iter().map(|&v| (v - mean) * (v - mean)).sum();
    // relative error of the f32 sum: at most (additions on one path + conversions) x 2^-24, here doubled
    let slack = (small.len() / WIDE + 3 * WIDE) as f64 * f64::from(f32::EPSILON);
    let va = taa - ta * ta / n2;
    // (score, bound on its error) from the f32 sum at one offset; the flat test is the one of `corr`
    let estimate = |ox: usize, oy: usize, sum: f32| -> (f64, f64) {
        let (sb, sbb) = (boxsum(i1, ox, oy), boxsum(i2, ox, oy));
        let vb = sbb - sb * sb / n2;
        if va < 1.0 || vb < n2 * 25.0 {
            return (-1.0, 0.0);
        }
        let den = (va * vb).sqrt();
        let squares = (sbb - 256.0 * sb + 16384.0 * n2).max(0.0);
        (f64::from(sum) / den, slack * (spread * squares).sqrt() / den + 1e-9)
    };
    rough.clear();
    rough.resize(w * w, (-1.0, 0.0));
    for (oy, line) in rough.chunks_exact_mut(w).enumerate() {
        let (row, odd_row) = (oy / 2 * across, (oy & 1) * 2);
        let mut ox = 0;
        // four neighbouring offsets at a time; `ox` stays even here
        while ox + 4 <= w {
            let at = row + ox / 2;
            let (even, odd) = (&low[odd_row], &low[odd_row + 1]);
            let sums = dots(&centred, half, across, [&even[at..], &odd[at..], &even[at + 1..], &odd[at + 1..]]);
            for (n, &sum) in sums.iter().enumerate() {
                line[ox + n] = estimate(ox + n, oy, sum);
            }
            ox += 4;
        }
        for ox in ox..w {
            let [sum] = dots(&centred, half, across, [&low[odd_row + (ox & 1)][row + ox / 2..]]);
            line[ox] = estimate(ox, oy, sum);
        }
    }
    let floor = rough.iter().fold(-2.0f64, |m, &(v, e)| m.max(v - e));
    let (mut bx, mut by, mut best) = (0usize, 0usize, -2.0f64);
    for (k, &(v, e)) in rough.iter().enumerate() {
        if v + e < floor {
            continue;
        }
        let (ox, oy) = (k % w, k / w);
        let v = quick(ox, oy);
        if v > best {
            (best, bx, by) = (v, ox, oy);
        }
    }
    // full scores, each offset once: the four neighbours of the best one are usually among the nine
    let mut seen: Vec<((usize, usize), f64)> = Vec::with_capacity(13);
    let mut scored = |ox: usize, oy: usize| -> f64 {
        if let Some(&(_, v)) = seen.iter().find(|(at, _)| *at == (ox, oy)) {
            return v;
        }
        let v = score(ox, oy);
        seen.push(((ox, oy), v));
        v
    };
    let (cx, cy) = (bx, by);
    best = -2.0;
    for oy in cy.saturating_sub(1)..=(w - 1).min(cy + 1) {
        for ox in cx.saturating_sub(1)..=(w - 1).min(cx + 1) {
            let v = scored(ox, oy);
            if v > best {
                (best, bx, by) = (v, ox, oy);
            }
        }
    }
    if !(best >= PX.min_score && bx > 0 && by > 0 && bx < w - 1 && by < w - 1) {
        return None;
    }
    let (l, rt, u, d) = (scored(bx - 1, by), scored(bx + 1, by), scored(bx, by - 1), scored(bx, by + 1));
    // a straight line alone only fixes one direction: require a real peak both ways
    if !(2.0 * best - l - rt > 0.02 && 2.0 * best - u - d > 0.02) {
        return None;
    }
    Some(Match { dx: bx as f64 - r as f64 + vertex(l, best, rt), dy: by as f64 - r as f64 + vertex(u, best, d), score: best })
}
