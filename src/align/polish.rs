//! Sub-pixel polish (html `sbBox` 1435, `subPixelPolish` 1449): Gauss-Newton on x, y and tilt over
//! the edge pixels, with robust weights so creases and shadows do not drag the fit.

use super::gray::{Cache, Gray};
use super::search::Anchor;
use super::Pose;
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// Two box passes per axis (about a Gaussian), edges clamped.
pub fn box_blur(gray: &Gray, r: usize) -> Vec<f32> {
    let (w, h) = (gray.w, gray.h);
    let mut src: Vec<f32> = gray.a.iter().map(|&v| f32::from(v)).collect();
    let mut tmp = vec![0f32; w * h];
    let n = (2 * r + 1) as f64;
    let reach = r as i64;
    for _ in 0..2 {
        for (row, out) in src.chunks_exact(w).zip(tmp.chunks_exact_mut(w)) {
            let mut sum = 0.0_f64;
            for x in -reach..=reach {
                sum += f64::from(row[(x.max(0) as usize).min(w - 1)]);
            }
            for x in 0..w {
                out[x] = (sum / n) as f32;
                sum += f64::from(row[(x + r + 1).min(w - 1)]) - f64::from(row[x.saturating_sub(r)]);
            }
        }
        // the columns, one running sum each, walked row by row
        let mut sums = vec![0f64; w];
        for y in -reach..=reach {
            let at = (y.max(0) as usize).min(h - 1) * w;
            for (sum, &v) in sums.iter_mut().zip(&tmp[at..at + w]) {
                *sum += f64::from(v);
            }
        }
        for y in 0..h {
            for (out, &sum) in src[y * w..(y + 1) * w].iter_mut().zip(&sums) {
                *out = (sum / n) as f32;
            }
            let add = (y + r + 1).min(h - 1) * w;
            let drop = y.saturating_sub(r) * w;
            // zipped, not indexed: no bounds test per value, so the loop uses the vector unit
            for ((sum, &new), &old) in sums.iter_mut().zip(&tmp[add..add + w]).zip(&tmp[drop..drop + w]) {
                *sum += f64::from(new) - f64::from(old);
            }
        }
    }
    src
}

fn bilinear(a: &[f32], w: usize, px: f64, py: f64) -> f64 {
    let (x0, y0) = (px.floor(), py.floor());
    let (tx, ty) = (px - x0, py - y0);
    let o = y0 as usize * w + x0 as usize;
    let top = f64::from(a[o]) * (1.0 - tx) + f64::from(a[o + 1]) * tx;
    let bottom = f64::from(a[o + w]) * (1.0 - tx) + f64::from(a[o + w + 1]) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// An edge pixel of the moving piece.
struct Point {
    u: f64,
    v: f64,
    value: f64,
}

/// What an anchor shows under a point: its value and its gradient in sheet directions.
#[derive(Clone, Copy)]
struct Under {
    value: f32,
    gx: f32,
    gy: f32,
}

struct Level<'a> {
    points: Vec<Point>,
    anchors: &'a [Anchor],
    blurred: Vec<std::sync::Arc<Vec<f32>>>,
    under: Vec<Option<Under>>,
    inset: f64,
    /// Half the longer side: turns the tilt step into pixels.
    lever: f64,
}

/// Robust weight scale in grey levels.
const SIG: f64 = 12.0;

impl Level<'_> {
    /// One pass at `pose`. With `update` it also steps the pose. Returns (cost, done), `None` when
    /// too few points still lie on an anchor.
    fn pass(&mut self, pose: &mut Pose, update: bool) -> Option<(f64, bool)> {
        let (s, c) = pose.th.sin_cos();
        let (mut sum_diff, mut n) = (0.0_f64, 0usize);
        for (point, under) in self.points.iter().zip(&mut self.under) {
            *under = None;
            let wx = pose.x + c * point.u - s * point.v;
            let wy = pose.y + s * point.u + c * point.v;
            for (a, blurred) in self.anchors.iter().zip(&self.blurred) {
                let (dx, dy) = (wx - a.x, wy - a.y);
                let (qu, qv) = (a.c * dx + a.s * dy, -a.s * dx + a.c * dy);
                if qu.abs() > a.hw - self.inset || qv.abs() > a.hh - self.inset {
                    continue;
                }
                let (px, py) = ((qu + a.hw) * a.fx - 0.5, (qv + a.hh) * a.fy - 0.5);
                if px < 2.0 || py < 2.0 || px > a.gray.w as f64 - 3.0 || py > a.gray.h as f64 - 3.0 {
                    continue;
                }
                let w = a.gray.w;
                let gu = (bilinear(blurred, w, px + 1.0, py) - bilinear(blurred, w, px - 1.0, py)) / 2.0 * a.fx;
                let gv = (bilinear(blurred, w, px, py + 1.0) - bilinear(blurred, w, px, py - 1.0)) / 2.0 * a.fy;
                let value = bilinear(blurred, w, px, py) as f32;
                *under = Some(Under { value, gx: (a.c * gu - a.s * gv) as f32, gy: (a.s * gu + a.c * gv) as f32 });
                sum_diff += point.value - f64::from(value);
                n += 1;
                break;
            }
        }
        if n < 500 {
            return None;
        }
        let mean = sum_diff / n as f64;
        let mut cost = 0.0;
        let mut h = [0.0_f64; 9];
        let mut g = [0.0_f64; 3];
        for (point, under) in self.points.iter().zip(&self.under) {
            let Some(under) = under else {
                continue;
            };
            let rest = point.value - f64::from(under.value) - mean;
            let q = rest / SIG;
            let weight = 1.0 / (1.0 + q * q);
            cost += SIG * SIG * (q * q).ln_1p();
            if !update {
                continue;
            }
            let (rx, ry) = (c * point.u - s * point.v, s * point.u + c * point.v);
            let (gx, gy) = (f64::from(under.gx), f64::from(under.gy));
            let j = [-gx, -gy, -(gx * (-ry) + gy * rx) / self.lever];
            h[0] += weight * j[0] * j[0];
            h[1] += weight * j[0] * j[1];
            h[2] += weight * j[0] * j[2];
            h[4] += weight * j[1] * j[1];
            h[5] += weight * j[1] * j[2];
            h[8] += weight * j[2] * j[2];
            for k in 0..3 {
                g[k] += weight * j[k] * rest;
            }
        }
        cost /= n as f64;
        if !update {
            return Some((cost, false));
        }
        h[3] = h[1];
        h[6] = h[2];
        h[7] = h[5];
        let damping = 1e-6 * (h[0] + h[4] + h[8]) + 1e-9;
        h[0] += damping;
        h[4] += damping;
        h[8] += damping;
        let det = h[0] * (h[4] * h[8] - h[5] * h[7]) - h[1] * (h[3] * h[8] - h[5] * h[6]) + h[2] * (h[3] * h[7] - h[4] * h[6]);
        if det.abs() < 1e-12 {
            return Some((cost, true));
        }
        let (b0, b1, b2) = (-g[0], -g[1], -g[2]);
        let d0 = (b0 * (h[4] * h[8] - h[5] * h[7]) - h[1] * (b1 * h[8] - h[5] * b2) + h[2] * (b1 * h[7] - h[4] * b2)) / det;
        let d1 = (h[0] * (b1 * h[8] - h[5] * b2) - b0 * (h[3] * h[8] - h[5] * h[6]) + h[2] * (h[3] * b2 - b1 * h[6])) / det;
        let d2 = (h[0] * (h[4] * b2 - b1 * h[7]) - h[1] * (h[3] * b2 - b1 * h[6]) + b0 * (h[3] * h[7] - h[4] * h[6])) / det;
        pose.x += d0;
        pose.y += d1;
        pose.th += d2 / self.lever;
        Some((cost, d0.abs() < 0.004 && d1.abs() < 0.004 && d2.abs() < 0.004))
    }
}

/// Refines `start` of piece `b` against the anchors at grey scale `f`. `None` when the result is not
/// clearly usable: too few edges, moved too far, or a worse fit.
pub fn run(cache: &mut Cache, b: (&Piece, &Scan), pieces: &[(&Piece, &Scan)], anchors: &[Anchor], start: Pose, f: f64) -> Option<Pose> {
    let gray = cache.gray(b.0, b.1, f);
    let (cw, ch) = b.0.cropped();
    let (cw, ch) = (f64::from(cw), f64::from(ch));
    let (fx, fy) = (gray.w as f64 / cw, gray.h as f64 / ch);
    let lever = cw.max(ch) / 2.0;
    let stride = (((gray.w * gray.h) as f64 / 300_000.0).sqrt().round() as usize).max(1);
    let mut pose = start;
    let (mut first, mut last) = (None, 0.0);
    for (r, iterations) in [(3, 6), (1, 8)] {
        let all: Vec<(&Piece, &Scan)> = std::iter::once(b).chain(pieces.iter().copied()).collect();
        let mut blurred = cache.blurred_each(&all, f, r);
        let own = blurred.remove(0);
        let mut points = Vec::new();
        for j in (2..gray.h.saturating_sub(2)).step_by(stride) {
            for i in (2..gray.w.saturating_sub(2)).step_by(stride) {
                let k = j * gray.w + i;
                let gx = f64::from(own[k + 1]) - f64::from(own[k - 1]);
                let gy = f64::from(own[k + gray.w]) - f64::from(own[k - gray.w]);
                if gx * gx + gy * gy < 16.0 {
                    continue;
                }
                let u = (i as f64 + 0.5) / fx - cw / 2.0;
                let v = (j as f64 + 0.5) / fy - ch / 2.0;
                points.push(Point { u, v, value: f64::from(own[k]) });
            }
        }
        if points.len() < 500 {
            return None;
        }
        let under = vec![None; points.len()];
        let mut level = Level { points, anchors, blurred, under, inset: 3.0 / f, lever };
        for it in 0..iterations {
            let (cost, done) = level.pass(&mut pose, true)?;
            // the cost at the start of the fine level, to compare with its end
            if r == 1 && it == 0 {
                first = Some(cost);
            }
            if done {
                break;
            }
        }
        last = level.pass(&mut pose, false)?.0;
    }
    let moved = (pose.x - start.x).hypot(pose.y - start.y);
    let turned = (pose.th - start.th).abs() * lever;
    let better = first.is_some_and(|first| last <= first * 1.02 + 1e-9);
    (moved <= 6.0 / f && turned <= 6.0 / f && better).then_some(pose)
}
