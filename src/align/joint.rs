//! Joint sub-pixel polish (html `jointPolish` 3667-3778). The pieces were placed one by one, so a
//! seam can end worse than the rest. This moves all pieces at once (the first stays fixed) to
//! minimise the grey difference over every overlapping pair, each pair counting the same, so the
//! worst seam is pulled in instead of sacrificed. Gauss-Newton with robust weights on blurred
//! grey images. CPU only.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use super::gray::Gray;
use super::lin::solve_lin;
use super::one::{Fail, Run};
use super::{long_side, overlap, Pose};
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// Blur radius and most steps of each level (html 3684, default `[[3,5],[1,7]]`).
pub const LEVELS: [(usize, usize); 2] = [(3, 5), (1, 7)];
/// The same for the global solve of Auto-Fix & Align (html 4536, `iters: [[3,7],[1,9]]`).
pub const GLOBAL: [(usize, usize); 2] = [(3, 7), (1, 9)];
/// Robust weight scale in grey levels (html `SIG`).
const SIG: f64 = 12.0;
/// A pair with fewer samples at the start of a level is left out (html 3702).
const MIN_SAMPLES: usize = 800;
/// A pair with fewer samples still on both pieces in a pass is left out of that pass (html 3730).
const MIN_LIVE: usize = 500;
/// Where the sums of one pair go: gradient of B 0-2, of A 3-5; B*B 6-11, B*A 12-20, A*A 21-26.
const BB: [(usize, usize, usize); 6] = [(0, 0, 6), (0, 1, 7), (0, 2, 8), (1, 1, 9), (1, 2, 10), (2, 2, 11)];
const AA: [(usize, usize, usize); 6] = [(0, 0, 21), (0, 1, 22), (0, 2, 23), (1, 1, 24), (1, 2, 25), (2, 2, 26)];

/// A piece's grey image and its size in layout pixels.
struct Geo {
    grey: Arc<Gray>,
    hw: f64,
    hh: f64,
    /// Grey pixels per layout pixel.
    fx: f64,
    fy: f64,
}

/// What the earlier piece of a pair shows under a sample of the later one.
#[derive(Clone, Copy, Default)]
struct Under {
    value: f32,
    gx: f32,
    gy: f32,
    /// The sample's place in the layout.
    wx: f64,
    wy: f64,
    live: bool,
}

/// Two overlapping pieces: `a` is the earlier one, `b` the later one (never the fixed first).
struct Pair {
    a: usize,
    b: usize,
    /// Samples of `b` in its own frame, with the blurred grey of `b` there.
    u: Vec<f64>,
    v: Vec<f64>,
    value: Vec<f32>,
    under: Vec<Under>,
}

/// What one pass reads.
struct Ctx<'a> {
    geo: &'a [Geo],
    poses: &'a [Pose],
    blur: &'a [Arc<Vec<f32>>],
    /// Mean sample count of the pairs: every pair carries this much weight (html `Nmean`).
    nmean: f64,
    inset: f64,
    /// Half the longest side: turns the tilt step into pixels.
    lever: f64,
}

/// Sums of one pair in one pass.
struct Out {
    cost: f64,
    wsum: f64,
    acc: [f64; 27],
}

/// Normal equations of one pass.
struct Step {
    cost: f64,
    h: Vec<f64>,
    g: Vec<f64>,
}

fn check(run: &Run) -> Result<(), Fail> {
    if run.cancel.load(Ordering::Relaxed) {
        return Err(Fail::Cancelled);
    }
    Ok(())
}

/// Strong-gradient cells of the later piece that lie inside both pieces (html 3686-3701). `None`
/// when there are too few.
fn samples(a: usize, b: usize, geo: &[Geo], poses: &[Pose], blur: &[f32], inset: f64) -> Option<Pair> {
    let (ga, gb) = (&geo[a], &geo[b]);
    let (w, h) = (gb.grey.w, gb.grey.h);
    let stride = (((w * h) as f64 / 200_000.0).sqrt().round() as usize).max(1);
    let (pa, pb) = (poses[a], poses[b]);
    let (sn, cb) = pb.th.sin_cos();
    let (sna, ca) = pa.th.sin_cos();
    let mut pair = Pair { a, b, u: Vec::new(), v: Vec::new(), value: Vec::new(), under: Vec::new() };
    for j in (2..h.saturating_sub(2)).step_by(stride) {
        for i in (2..w.saturating_sub(2)).step_by(stride) {
            let k = j * w + i;
            let gx = f64::from(blur[k + 1]) - f64::from(blur[k - 1]);
            let gy = f64::from(blur[k + w]) - f64::from(blur[k - w]);
            if gx * gx + gy * gy < 16.0 {
                continue;
            }
            let u = (i as f64 + 0.5) / gb.fx - gb.hw;
            let v = (j as f64 + 0.5) / gb.fy - gb.hh;
            if u.abs() > gb.hw - inset || v.abs() > gb.hh - inset {
                continue;
            }
            let (wx, wy) = (pb.x + cb * u - sn * v, pb.y + sn * u + cb * v);
            let (dx, dy) = (wx - pa.x, wy - pa.y);
            let (qu, qv) = (ca * dx + sna * dy, -sna * dx + ca * dy);
            if qu.abs() > ga.hw - inset || qv.abs() > ga.hh - inset {
                continue;
            }
            pair.u.push(u);
            pair.v.push(v);
            pair.value.push(blur[k]);
        }
    }
    if pair.u.len() < MIN_SAMPLES {
        return None;
    }
    pair.under = vec![Under::default(); pair.u.len()];
    Some(pair)
}

/// One pair in one pass (html 3713-3748). With `update` it also adds up the normal equations; the
/// robust cost (a logarithm per sample) only when `need_cost`. `None` when too few samples are
/// left on both pieces.
fn pair_pass(pr: &mut Pair, ctx: &Ctx, update: bool, need_cost: bool) -> Option<Out> {
    let ga = &ctx.geo[pr.a];
    let (pa, pb) = (ctx.poses[pr.a], ctx.poses[pr.b]);
    let arr: &[f32] = &ctx.blur[pr.a];
    let (gw, gh) = (ga.grey.w, ga.grey.h);
    let (sn, cb) = pb.th.sin_cos();
    let (sna, ca) = pa.th.sin_cos();
    let (lim_u, lim_v) = (ga.hw - ctx.inset, ga.hh - ctx.inset);
    let at = |k: usize| f64::from(arr[k]);
    let (mut sum, mut n) = (0.0_f64, 0usize);
    for m in 0..pr.u.len() {
        pr.under[m].live = false;
        let (u, v) = (pr.u[m], pr.v[m]);
        let (wx, wy) = (pb.x + cb * u - sn * v, pb.y + sn * u + cb * v);
        let (dx, dy) = (wx - pa.x, wy - pa.y);
        let (qu, qv) = (ca * dx + sna * dy, -sna * dx + ca * dy);
        if qu.abs() > lim_u || qv.abs() > lim_v {
            continue;
        }
        let (px, py) = ((qu + ga.hw) * ga.fx - 0.5, (qv + ga.hh) * ga.fy - 0.5);
        // written so that NaN fails the test and skips the sample
        if !(px >= 2.0 && py >= 2.0 && px <= gw as f64 - 3.0 && py <= gh as f64 - 3.0) {
            continue;
        }
        // value and central-difference gradient (+-1 px) from one shared 4 x 4 neighbourhood
        let (x0, y0) = (px.floor(), py.floor());
        let (tx, ty) = (px - x0, py - y0);
        let (ux, uy) = (1.0 - tx, 1.0 - ty);
        let o = y0 as usize * gw + x0 as usize;
        let hm = at(o - gw) * ux + at(o - gw + 1) * tx;
        let h0 = at(o) * ux + at(o + 1) * tx;
        let h1 = at(o + gw) * ux + at(o + gw + 1) * tx;
        let h2 = at(o + 2 * gw) * ux + at(o + 2 * gw + 1) * tx;
        let xp = (at(o + 1) * ux + at(o + 2) * tx) * uy + (at(o + gw + 1) * ux + at(o + gw + 2) * tx) * ty;
        let xm = (at(o - 1) * ux + at(o) * tx) * uy + (at(o + gw - 1) * ux + at(o + gw) * tx) * ty;
        let gu = (xp - xm) / 2.0 * ga.fx;
        let gv = ((h1 * uy + h2 * ty) - (hm * uy + h0 * ty)) / 2.0 * ga.fy;
        let value = h0 * uy + h1 * ty;
        pr.under[m] = Under { value: value as f32, gx: (ca * gu - sna * gv) as f32, gy: (sna * gu + ca * gv) as f32, wx, wy, live: true };
        sum += f64::from(pr.value[m]) - value;
        n += 1;
    }
    if n < MIN_LIVE {
        return None;
    }
    // the mean brightness difference of the pair is taken out
    let mean = sum / n as f64;
    let weight = ctx.nmean / n as f64;
    let mut out = Out { cost: 0.0, wsum: 0.0, acc: [0.0; 27] };
    for m in 0..pr.u.len() {
        let under = pr.under[m];
        if !under.live {
            continue;
        }
        let rest = f64::from(pr.value[m]) - f64::from(under.value) - mean;
        let q = rest / SIG;
        let q2 = q * q;
        out.wsum += weight;
        if need_cost {
            out.cost += weight * SIG * SIG * (1.0 + q2).ln();
        }
        if !update {
            continue;
        }
        let robust = weight / (1.0 + q2);
        let (gx, gy) = (f64::from(under.gx), f64::from(under.gy));
        let (rx, ry) = (under.wx - pb.x, under.wy - pb.y);
        let (v0, v1, v2) = (-gx, -gy, (gx * ry - gy * rx) / ctx.lever);
        let (w0, w1, w2) = (robust * v0, robust * v1, robust * v2);
        let acc = &mut out.acc;
        acc[0] += w0 * rest;
        acc[1] += w1 * rest;
        acc[2] += w2 * rest;
        acc[6] += w0 * v0;
        acc[7] += w0 * v1;
        acc[8] += w0 * v2;
        acc[9] += w1 * v1;
        acc[10] += w1 * v2;
        acc[11] += w2 * v2;
        // the earlier piece moves too, unless it is the fixed first one
        if pr.a > 0 {
            let (sx, sy) = (under.wx - pa.x, under.wy - pa.y);
            let (v3, v4, v5) = (gx, gy, (gy * sx - gx * sy) / ctx.lever);
            let (w3, w4, w5) = (robust * v3, robust * v4, robust * v5);
            acc[3] += w3 * rest;
            acc[4] += w4 * rest;
            acc[5] += w5 * rest;
            acc[12] += w0 * v3;
            acc[13] += w0 * v4;
            acc[14] += w0 * v5;
            acc[15] += w1 * v3;
            acc[16] += w1 * v4;
            acc[17] += w1 * v5;
            acc[18] += w2 * v3;
            acc[19] += w2 * v4;
            acc[20] += w2 * v5;
            acc[21] += w3 * v3;
            acc[22] += w3 * v4;
            acc[23] += w3 * v5;
            acc[24] += w4 * v4;
            acc[25] += w4 * v5;
            acc[26] += w5 * v5;
        }
    }
    Some(out)
}

/// One pass over all pairs, a thread each group. The sums are added in pair order, so the result
/// does not depend on the thread count. `None` when no pair has enough samples left.
fn pass(pairs: &mut [Pair], ctx: &Ctx, update: bool, need_cost: bool) -> Option<Step> {
    let dim = 3 * (ctx.poses.len() - 1);
    let workers = thread::available_parallelism().map_or(1, |n| n.get()).min(pairs.len()).max(1);
    let size = pairs.len().div_ceil(workers).max(1);
    let outs: Vec<Option<Out>> = thread::scope(|scope| {
        let jobs: Vec<_> = pairs
            .chunks_mut(size)
            .map(|chunk| scope.spawn(move || chunk.iter_mut().map(|pr| pair_pass(pr, ctx, update, need_cost)).collect::<Vec<_>>()))
            .collect();
        jobs.into_iter().flat_map(|job| job.join().unwrap_or_default()).collect()
    });
    let (mut cost, mut wsum) = (0.0, 0.0);
    let mut h = if update { vec![0.0; dim * dim] } else { Vec::new() };
    let mut g = if update { vec![0.0; dim] } else { Vec::new() };
    for (pr, out) in pairs.iter().zip(&outs) {
        let Some(out) = out else {
            continue;
        };
        cost += out.cost;
        wsum += out.wsum;
        if !update {
            continue;
        }
        let acc = &out.acc;
        let kb = 3 * (pr.b - 1);
        for i in 0..3 {
            g[kb + i] += acc[i];
        }
        for (i, j, k) in BB {
            h[(kb + i) * dim + kb + j] += acc[k];
            if i != j {
                h[(kb + j) * dim + kb + i] += acc[k];
            }
        }
        if pr.a > 0 {
            let ka = 3 * (pr.a - 1);
            for i in 0..3 {
                g[ka + i] += acc[3 + i];
            }
            for i in 0..3 {
                for j in 0..3 {
                    let t = acc[12 + 3 * i + j];
                    h[(kb + i) * dim + ka + j] += t;
                    h[(ka + j) * dim + kb + i] += t;
                }
            }
            for (i, j, k) in AA {
                h[(ka + i) * dim + ka + j] += acc[k];
                if i != j {
                    h[(ka + j) * dim + ka + i] += acc[k];
                }
            }
        }
    }
    (wsum > 0.0).then(|| Step { cost: cost / wsum, h, g })
}

/// New poses (the first piece is the same) for `pieces`, or `None` when there is no clear gain.
/// Only for 3 to 12 pieces (html 3668).
pub fn solve(run: &mut Run, pieces: &[Piece], levels: &[(usize, usize)]) -> Result<Option<Vec<Pose>>, Fail> {
    let count = pieces.len();
    if !(3..=12).contains(&count) {
        return Ok(None);
    }
    let longest = pieces.iter().map(long_side).fold(0.0_f64, f64::max);
    if longest <= 0.0 {
        return Ok(None);
    }
    let f = (3600.0 / longest).min(1.0);
    let (inset, lever) = (3.0 / f, longest / 2.0);
    let dim = 3 * (count - 1);
    let mut index = Vec::new();
    for a in 0..count {
        for b in a + 1..count {
            if overlap(&pieces[a], &pieces[b]) > 0.0 {
                index.push((a, b));
            }
        }
    }
    if index.is_empty() {
        return Ok(None);
    }
    let mut scans = Vec::with_capacity(count);
    let mut geo = Vec::with_capacity(count);
    for p in pieces {
        check(run)?;
        let scan = run.images.get(&p.id).map(Arc::clone).ok_or_else(|| Fail::Why("the scan is missing".to_string()))?;
        let grey = run.cache.gray(p, &scan, f);
        let (cw, ch) = p.cropped();
        let (cw, ch) = (f64::from(cw), f64::from(ch));
        geo.push(Geo { hw: cw / 2.0, hh: ch / 2.0, fx: grey.w as f64 / cw, fy: grey.h as f64 / ch, grey });
        scans.push(scan);
    }
    let start: Vec<Pose> = pieces.iter().map(|p| Pose { x: p.x, y: p.y, th: p.rot.to_radians() }).collect();
    let mut poses = start.clone();
    let (mut first, mut last): (Option<f64>, Option<f64>) = (None, None);
    let list: Vec<(&Piece, &Scan)> = pieces.iter().zip(&scans).map(|(p, scan)| (p, &**scan)).collect();
    // the blurred copies of every level at once: each is made from the grey copy alone
    let radii: Vec<usize> = levels.iter().map(|&(radius, _)| radius).collect();
    let began = std::time::Instant::now();
    run.cache.blur_ahead(&list, f, &radii);
    crate::diag::add(crate::diag::Slot::Blur, began.elapsed());
    for &(radius, iterations) in levels {
        check(run)?;
        let blur = run.cache.blurred_each(&list, f, radius);
        // the samples are chosen once per level, at the poses it starts with
        let mut active: Vec<Pair> = crate::par::map(index.len(), |k| {
            let (a, b) = index[k];
            samples(a, b, &geo, &poses, &blur[b], inset)
        })
        .into_iter()
        .flatten()
        .collect();
        if active.is_empty() {
            return Ok(None);
        }
        let nmean = active.iter().map(|pr| pr.u.len() as f64).sum::<f64>() / active.len() as f64;
        for it in 0..iterations {
            check(run)?;
            let ctx = Ctx { geo: &geo, poses: &poses, blur: &blur, nmean, inset, lever };
            // the cost at the start of the fine level, to compare with its end
            let fine_start = radius == 1 && it == 0;
            let Some(mut step) = pass(&mut active, &ctx, true, fine_start) else {
                return Ok(None);
            };
            if fine_start {
                first = Some(step.cost);
            }
            let trace: f64 = (0..dim).map(|k| step.h[k * dim + k]).sum();
            let damping = 1e-6 * trace / dim as f64 + 1e-9;
            for k in 0..dim {
                step.h[k * dim + k] += damping;
                step.g[k] = -step.g[k];
            }
            if !solve_lin(&mut step.h, &mut step.g, dim) {
                return Ok(None);
            }
            let mut largest = 0.0_f64;
            for (i, pose) in poses.iter_mut().skip(1).enumerate() {
                let d = &step.g[3 * i..3 * i + 3];
                pose.x += d[0];
                pose.y += d[1];
                pose.th += d[2] / lever;
                largest = largest.max(d[0].abs()).max(d[1].abs()).max(d[2].abs());
            }
            if largest < 0.004 {
                break;
            }
        }
        let ctx = Ctx { geo: &geo, poses: &poses, blur: &blur, nmean, inset, lever };
        let Some(end) = pass(&mut active, &ctx, false, true) else {
            return Ok(None);
        };
        last = Some(end.cost);
    }
    // kept only when the fine level did not get worse and nothing moved far (html 3763-3777)
    let mut ok = matches!((first, last), (Some(a), Some(b)) if b <= a * 1.02);
    let reach = 6.0 / f;
    for (now, was) in poses.iter().zip(&start).skip(1) {
        if (now.x - was.x).hypot(now.y - was.y) > reach || (now.th - was.th).abs() * lever > reach {
            ok = false;
        }
    }
    Ok(ok.then_some(poses))
}
