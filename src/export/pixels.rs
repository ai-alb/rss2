//! Upright, cropped pixels of one piece (html `sbPieceData` 1887) and the ways to read them.

use std::thread;

use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// RGB, three bytes per pixel, rows top to bottom.
pub struct PieceData {
    pub d: Vec<u8>,
    pub w: usize,
    pub h: usize,
}

/// The cropped part of the piece's scan. At `ds` below 1 it is scaled down by area averaging, so thin
/// lines do not alias away (html `scaleDown` 448-475, intent kept).
pub fn piece_data(p: &Piece, scan: &Scan, ds: f64) -> PieceData {
    let (cw, ch) = p.cropped();
    let (cw, ch) = (cw as usize, ch as usize);
    let (dw, dh) = if ds < 1.0 {
        (((cw as f64 * ds).round() as usize).max(1), ((ch as f64 * ds).round() as usize).max(1))
    } else {
        (cw, ch)
    };
    let (l, t) = (p.crop.l as usize, p.crop.t as usize);
    let d = if (dw, dh) == (cw, ch) { copy_crop(scan, l, t, cw, ch) } else { area_scale(scan, l, t, (cw, ch), (dw, dh)) };
    PieceData { d, w: dw, h: dh }
}

/// Source row `y`, from column `l`, `n` pixels.
fn row<'a>(scan: &'a Scan, l: usize, y: usize, n: usize) -> &'a [u8] {
    let c = usize::from(scan.channels);
    let start = (y * scan.w as usize + l) * c;
    &scan.data[start..start + n * c]
}

fn copy_crop(scan: &Scan, l: usize, t: usize, cw: usize, ch: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(cw * ch * 3);
    for y in 0..ch {
        let src = row(scan, l, t + y, cw);
        if scan.channels == 3 {
            out.extend_from_slice(src);
        } else {
            for &v in src {
                out.extend_from_slice(&[v, v, v]);
            }
        }
    }
    out
}

/// For each of `dst` output cells the source cells it covers and their weights (sum 1): box filter
/// with fractional edges.
pub(super) fn spans(src: usize, dst: usize) -> Vec<(usize, Vec<f32>)> {
    let k = src as f64 / dst as f64;
    (0..dst)
        .map(|i| {
            let (a, b) = (i as f64 * k, (i + 1) as f64 * k);
            let first = a.floor() as usize;
            let last = (b.ceil() as usize).min(src).max(first + 1);
            let weights = (first..last)
                .map(|j| {
                    let over = b.min((j + 1) as f64) - a.max(j as f64);
                    (over.max(0.0) / (b - a)) as f32
                })
                .collect();
            (first, weights)
        })
        .collect()
}

fn area_scale(scan: &Scan, l: usize, t: usize, (cw, ch): (usize, usize), (dw, dh): (usize, usize)) -> Vec<u8> {
    let cols = spans(cw, dw);
    let rows = spans(ch, dh);
    let mut out = vec![0u8; dw * dh * 3];
    // no output row depends on another: one band of rows per core
    let band = dh.div_ceil(thread::available_parallelism().map_or(2, usize::from)).max(1);
    thread::scope(|scope| {
        for (part, rows) in out.chunks_mut(band * dw * 3).zip(rows.chunks(band)) {
            let cols = &cols;
            scope.spawn(move || {
                let mut line = vec![0f32; cw * 3];
                for (out, (first, weights)) in part.chunks_exact_mut(dw * 3).zip(rows) {
                    line.fill(0.0);
                    for (j, &wj) in weights.iter().enumerate() {
                        let src = row(scan, l, t + first + j, cw);
                        if scan.channels == 3 {
                            for (acc, &v) in line.iter_mut().zip(src) {
                                *acc += wj * f32::from(v);
                            }
                        } else {
                            for (i, &v) in src.iter().enumerate() {
                                let v = wj * f32::from(v);
                                line[i * 3] += v;
                                line[i * 3 + 1] += v;
                                line[i * 3 + 2] += v;
                            }
                        }
                    }
                    for (o, (start, ws)) in out.chunks_exact_mut(3).zip(cols) {
                        let mut sum = [0f32; 3];
                        for (i, &wi) in ws.iter().enumerate() {
                            let at = (start + i) * 3;
                            sum[0] += wi * line[at];
                            sum[1] += wi * line[at + 1];
                            sum[2] += wi * line[at + 2];
                        }
                        o[0] = byte(sum[0]);
                        o[1] = byte(sum[1]);
                        o[2] = byte(sum[2]);
                    }
                }
            });
        }
    });
    out
}

/// A float in 0..255 as a byte, rounded.
pub fn byte(v: f32) -> u8 {
    (v + 0.5).clamp(0.0, 255.0) as u8
}

impl PieceData {
    fn at(&self, x: i64, y: i64) -> [f32; 3] {
        let x = x.clamp(0, self.w as i64 - 1) as usize;
        let y = y.clamp(0, self.h as i64 - 1) as usize;
        let o = (y * self.w + x) * 3;
        [f32::from(self.d[o]), f32::from(self.d[o + 1]), f32::from(self.d[o + 2])]
    }

    /// The pixel that holds the point (u, v), in pixels from the top left (html 1869).
    pub fn nearest(&self, u: f64, v: f64) -> [f32; 3] {
        self.at(u as i64, v as i64)
    }

    /// Bilinear at the point (u, v); pixel centres are at .5 (html 1871-1873).
    pub fn bilinear(&self, u: f64, v: f64) -> [f32; 3] {
        let (x, y) = (u - 0.5, v - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = ((x - fx) as f32, (y - fy) as f32);
        let (i, j) = (fx as i64, fy as i64);
        let (p00, p10, p01, p11) = (self.at(i, j), self.at(i + 1, j), self.at(i, j + 1), self.at(i + 1, j + 1));
        let mut out = [0f32; 3];
        for k in 0..3 {
            let top = p00[k] + (p10[k] - p00[k]) * tx;
            let bottom = p01[k] + (p11[k] - p01[k]) * tx;
            out[k] = top + (bottom - top) * ty;
        }
        out
    }

    /// Bicubic (Catmull-Rom) at the point (u, v), edges clamped.
    pub fn bicubic(&self, u: f64, v: f64) -> [f32; 3] {
        let (x, y) = (u - 0.5, v - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let (wx, wy) = (catmull((x - fx) as f32), catmull((y - fy) as f32));
        let (i, j) = (fx as i64, fy as i64);
        let mut out = [0f32; 3];
        for (m, wm) in wy.iter().enumerate() {
            for (n, wn) in wx.iter().enumerate() {
                let p = self.at(i - 1 + n as i64, j - 1 + m as i64);
                for k in 0..3 {
                    out[k] += wm * wn * p[k];
                }
            }
        }
        out.map(|v| v.clamp(0.0, 255.0))
    }
}

/// Catmull-Rom weights of the four pixels round a point `t` (0 to 1) past the second one.
fn catmull(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        -0.5 * t3 + t2 - 0.5 * t,
        1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
        0.5 * t3 - 0.5 * t2,
    ]
}
