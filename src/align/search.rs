//! The scorer and the search over shifts and tilts (html `buildSamples` 1299, `prepAngle` 1322,
//! `scoreFast` 1342, `runSearchSerial` 1375, `topPeaks` 1399, workers 2332-2382).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use super::gpu::{self, Gpu};
use super::gray::Gray;
use super::Pose;
use crate::model::piece::Piece;

/// A fixed piece the moving one is compared with.
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    pub c: f64,
    pub s: f64,
    pub hw: f64,
    pub hh: f64,
    pub cw: f64,
    pub ch: f64,
    /// Grey pixels per layout pixel.
    pub fx: f64,
    pub fy: f64,
    pub gray: Arc<Gray>,
}

impl Anchor {
    pub fn new(p: &Piece, gray: Arc<Gray>) -> Self {
        let (cw, ch) = p.cropped();
        let (cw, ch) = (f64::from(cw), f64::from(ch));
        let (s, c) = p.rot.to_radians().sin_cos();
        let (fx, fy) = (gray.w as f64 / cw, gray.h as f64 / ch);
        Self { x: p.x, y: p.y, c, s, hw: cw / 2.0, hh: ch / 2.0, cw, ch, fx, fy, gray }
    }
}

/// Points of the moving piece, in its own frame, with their grey value.
pub struct Samples {
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    pub g: Vec<u8>,
    /// How many samples the whole piece would give at this stride.
    pub piece_n: f64,
}

/// Samples of piece `b` (standing at `pose`) that lie inside an anchor grown by `margin`, about `cap`
/// of them. `None` when there are none.
pub fn build_samples(b: &Piece, pose: Pose, gray: &Gray, anchors: &[Anchor], margin: f64, cap: usize) -> Option<Samples> {
    let (cw, ch) = b.cropped();
    let (cw, ch) = (f64::from(cw), f64::from(ch));
    let (fx, fy) = (gray.w as f64 / cw, gray.h as f64 / ch);
    let (s, c) = pose.th.sin_cos();
    let at = |i: usize, j: usize| ((i as f64 + 0.5) / fx - cw / 2.0, (j as f64 + 0.5) / fy - ch / 2.0);
    let inside = |u: f64, v: f64| {
        let (px, py) = (pose.x + c * u - s * v, pose.y + s * u + c * v);
        anchors.iter().any(|a| {
            let (dx, dy) = (px - a.x, py - a.y);
            (a.c * dx + a.s * dy).abs() <= a.hw + margin && (-a.s * dx + a.c * dy).abs() <= a.hh + margin
        })
    };
    let s4 = (gray.w.max(gray.h) / 300).max(1);
    let mut count = 0usize;
    for j in (0..gray.h).step_by(s4) {
        for i in (0..gray.w).step_by(s4) {
            let (u, v) = at(i, j);
            if inside(u, v) {
                count += 1;
            }
        }
    }
    if count == 0 {
        return None;
    }
    let st = (((count * s4 * s4) as f64 / cap as f64).sqrt().round() as usize).max(1);
    let mut out = Samples { u: Vec::new(), v: Vec::new(), g: Vec::new(), piece_n: (gray.w as f64 / st as f64) * (gray.h as f64 / st as f64) };
    for j in (0..gray.h).step_by(st) {
        for i in (0..gray.w).step_by(st) {
            let (u, v) = at(i, j);
            if inside(u, v) {
                out.u.push(u as f32);
                out.v.push(v as f32);
                out.g.push(gray.a[j * gray.w + i]);
            }
        }
    }
    Some(out)
}

/// The samples one anchor can see at one tilt, already in its frame.
#[derive(Default)]
struct Seen {
    u: Vec<f64>,
    v: Vec<f64>,
    index: Vec<u32>,
    g: Vec<u8>,
}

/// Scratch space of one search thread.
struct Buffer {
    seen: Vec<Seen>,
    /// Which samples an earlier anchor already took, for the current trial.
    taken: Vec<u32>,
    stamp: u32,
}

impl Buffer {
    fn new(anchors: usize, samples: usize) -> Self {
        Self { seen: (0..anchors).map(|_| Seen::default()).collect(), taken: vec![0; samples], stamp: 0 }
    }

    /// Turns every sample once for tilt `th` and keeps those that can land on an anchor when the
    /// shift is at most `reach`.
    fn prepare(&mut self, samples: &Samples, anchors: &[Anchor], x: f64, y: f64, th: f64, reach: f64) {
        let (s, c) = th.sin_cos();
        for (a, seen) in anchors.iter().zip(&mut self.seen) {
            seen.u.clear();
            seen.v.clear();
            seen.index.clear();
            seen.g.clear();
            let (bx, by) = (x - a.x, y - a.y);
            let (m00, m01) = (a.c * c + a.s * s, -a.c * s + a.s * c);
            let (m10, m11) = (-a.s * c + a.c * s, a.s * s + a.c * c);
            let (bu, bv) = (a.c * bx + a.s * by + a.hw, -a.s * bx + a.c * by + a.hh);
            let (low, high_u, high_v) = (-reach, a.cw + reach, a.ch + reach);
            for (k, ((&u, &v), &g)) in samples.u.iter().zip(&samples.v).zip(&samples.g).enumerate() {
                let (u, v) = (f64::from(u), f64::from(v));
                let (qu, qv) = (m00 * u + m01 * v + bu, m10 * u + m11 * v + bv);
                if qu >= low && qu < high_u && qv >= low && qv < high_v {
                    seen.u.push(qu);
                    seen.v.push(qv);
                    seen.index.push(k as u32);
                    seen.g.push(g);
                }
            }
        }
    }

    /// Correlation of the overlap at the shift (dx, dy) from the prepared position. -2 when the
    /// overlap is too small or blank. A sample counts for the first anchor that covers it.
    fn score(&mut self, anchors: &[Anchor], dx: f64, dy: f64, min_n: f64, ref_n: f64) -> f64 {
        let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        let several = anchors.len() > 1;
        if several {
            self.stamp += 1;
        }
        for (a, seen) in anchors.iter().zip(&self.seen) {
            let (ou, ov) = (a.c * dx + a.s * dy, -a.s * dx + a.c * dy);
            let gray = &a.gray;
            let (right, bottom) = (gray.w - 1, gray.h - 1);
            for (((&u, &v), &index), &g) in seen.u.iter().zip(&seen.v).zip(&seen.index).zip(&seen.g) {
                let u = u + ou;
                if u < 0.0 || u >= a.cw {
                    continue;
                }
                let v = v + ov;
                if v < 0.0 || v >= a.ch {
                    continue;
                }
                if several {
                    let mark = &mut self.taken[index as usize];
                    if *mark == self.stamp {
                        continue;
                    }
                    *mark = self.stamp;
                }
                let i = ((u * a.fx) as usize).min(right);
                let j = ((v * a.fy) as usize).min(bottom);
                let va = f64::from(gray.a[j * gray.w + i]);
                let vb = f64::from(g);
                n += 1.0;
                sa += va;
                sb += vb;
                saa += va * va;
                sbb += vb * vb;
                sab += va * vb;
            }
        }
        if n < min_n {
            return -2.0;
        }
        let (var_a, var_b) = (saa - sa * sa / n, sbb - sb * sb / n);
        if var_a < 4.0 * n || var_b < 4.0 * n {
            return -2.0;
        }
        let ncc = (sab - sa * sb / n) / (var_a * var_b).sqrt();
        ncc * (0.5 + 0.5 * (n / ref_n).min(1.0))
    }
}

/// What to search: every shift of up to `window` in steps of `step`, at each of `angles`.
pub struct Window<'a> {
    pub samples: &'a Samples,
    pub anchors: &'a [Anchor],
    pub centre: Pose,
    pub window: f64,
    pub step: f64,
    /// Tilts relative to the centre's, radians.
    pub angles: &'a [f64],
    pub min_n: f64,
    pub ref_n: f64,
}

#[derive(Clone, Copy)]
pub struct Candidate {
    pub pose: Pose,
    pub score: f64,
}

/// Best score of every shift over all tilts, and the tilt that gave it.
pub struct Grid {
    score: Vec<f32>,
    th: Vec<f64>,
    m: i64,
}

/// One tilt and a band of rows.
struct Task {
    th: f64,
    y0: i64,
    y1: i64,
}

struct Done {
    best: Candidate,
    /// Scores of the band, row by row; only filled when a grid is wanted.
    rows: Vec<f64>,
}

/// Returns the best candidate and, when `grid` is set, the whole score map. `None` when cancelled.
/// The result does not depend on the number of threads.
pub fn run(w: &Window, grid: bool, cancel: &AtomicBool) -> Option<(Candidate, Option<Grid>)> {
    let m = (w.window / w.step + 1e-9).floor() as i64;
    let side = 2 * m + 1;
    let threads = thread::available_parallelism().map_or(4, usize::from);
    let band = ((side as usize * w.angles.len()).div_ceil(threads * 8)).max(1) as i64;
    let mut tasks = Vec::new();
    for &da in w.angles {
        let mut y0 = -m;
        while y0 <= m {
            tasks.push(Task { th: w.centre.th + da, y0, y1: (y0 + band - 1).min(m) });
            y0 += band;
        }
    }
    let nothing = Candidate { pose: w.centre, score: -9.0 };
    let next = AtomicUsize::new(0);
    let reach = 2.0 * m as f64 * w.step + 2.0;
    let work = || {
        let mut buffer = Buffer::new(w.anchors.len(), w.samples.u.len());
        let mut prepared: Option<f64> = None;
        let mut out = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(task) = tasks.get(at) else {
                break;
            };
            if prepared != Some(task.th) {
                buffer.prepare(w.samples, w.anchors, w.centre.x, w.centre.y, task.th, reach);
                prepared = Some(task.th);
            }
            let mut done = Done { best: nothing, rows: Vec::new() };
            for iy in task.y0..=task.y1 {
                if cancel.load(Ordering::Relaxed) {
                    return out;
                }
                for ix in -m..=m {
                    let (dx, dy) = (ix as f64 * w.step, iy as f64 * w.step);
                    let score = buffer.score(w.anchors, dx, dy, w.min_n, w.ref_n);
                    if grid {
                        done.rows.push(score);
                    }
                    if score > done.best.score {
                        done.best = Candidate { pose: Pose { x: w.centre.x + dx, y: w.centre.y + dy, th: task.th }, score };
                    }
                }
            }
            out.push((at, done));
        }
        out
    };
    let mut results: Vec<(usize, Done)> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    results.sort_by_key(|&(at, _)| at);
    Some(merge(w, grid, m, &tasks, results))
}

/// Puts the bands together, in task order.
fn merge(w: &Window, grid: bool, m: i64, tasks: &[Task], results: Vec<(usize, Done)>) -> (Candidate, Option<Grid>) {
    let side = 2 * m + 1;
    let nothing = Candidate { pose: w.centre, score: -9.0 };
    let cells = (side * side) as usize;
    let mut map = grid.then(|| Grid { score: vec![-9.0; cells], th: vec![0.0; cells], m });
    let mut best = nothing;
    for (at, done) in results {
        if done.best.score > best.score {
            best = done.best;
        }
        if let (Some(map), Some(task)) = (map.as_mut(), tasks.get(at)) {
            let from = ((task.y0 + m) * side) as usize;
            for (j, &score) in done.rows.iter().enumerate() {
                if score > f64::from(map.score[from + j]) {
                    map.score[from + j] = score as f32;
                    map.th[from + j] = task.th;
                }
            }
        }
    }
    (best, map)
}

/// The score from the sums of one candidate: the same rules as the end of `Buffer::score`.
fn from_sums(sums: &[f32], min_n: f64, ref_n: f64) -> f64 {
    let n = f64::from(sums[0]);
    if n < min_n || n <= 0.0 {
        return -2.0;
    }
    let (sa, sb) = (f64::from(sums[1]), f64::from(sums[2]));
    let (var_a, var_b) = (f64::from(sums[3]) - sa * sa / n, f64::from(sums[4]) - sb * sb / n);
    if var_a < 4.0 * n || var_b < 4.0 * n {
        return -2.0;
    }
    let ncc = (f64::from(sums[5]) - sa * sb / n) / (var_a * var_b).sqrt();
    ncc * (0.5 + 0.5 * (n / ref_n).min(1.0))
}

/// `run` on the graphics card. The winner is scored again on the processor; a card that disagrees
/// is not used (html 2495).
pub fn run_gpu(w: &Window, grid: bool, card: &Gpu, cancel: &AtomicBool) -> Result<(Candidate, Option<Grid>), gpu::Stop> {
    let m = (w.window / w.step + 1e-9).floor() as i64;
    let side = 2 * m + 1;
    let sums = card.sums(w, m, cancel)?;
    let tasks: Vec<Task> = w.angles.iter().map(|&da| Task { th: w.centre.th + da, y0: -m, y1: m }).collect();
    let cells = (side * side) as usize;
    let mut results = Vec::with_capacity(tasks.len());
    for (at, (task, part)) in tasks.iter().zip(sums.chunks_exact(cells * 6)).enumerate() {
        let mut done = Done { best: Candidate { pose: w.centre, score: -9.0 }, rows: Vec::new() };
        for (cell, sums) in part.chunks_exact(6).enumerate() {
            let (ix, iy) = (cell as i64 % side - m, cell as i64 / side - m);
            let score = from_sums(sums, w.min_n, w.ref_n);
            if grid {
                done.rows.push(score);
            }
            if score > done.best.score {
                let pose = Pose { x: w.centre.x + ix as f64 * w.step, y: w.centre.y + iy as f64 * w.step, th: task.th };
                done.best = Candidate { pose, score };
            }
        }
        results.push((at, done));
    }
    let (best, map) = merge(w, grid, m, &tasks, results);
    if best.score > -2.0 {
        let (dx, dy) = (best.pose.x - w.centre.x, best.pose.y - w.centre.y);
        let mut buffer = Buffer::new(w.anchors.len(), w.samples.u.len());
        buffer.prepare(w.samples, w.anchors, w.centre.x, w.centre.y, best.pose.th, 2.0 * m as f64 * w.step + 2.0);
        let own = buffer.score(w.anchors, dx, dy, w.min_n, w.ref_n);
        if !((own - best.score).abs() < 0.02) {
            return Err(gpu::Stop::Failed(format!("its score {:.3} differs from the processor's {own:.3}", best.score)));
        }
    }
    Ok((best, map))
}

/// The tilts to try: 0 first, then +step, -step, +2 step ... up to `range` (degrees in, radians out).
pub fn angle_list(range: f64, step: f64) -> Vec<f64> {
    let mut list = vec![0.0];
    if range > 0.0 && step > 0.0 {
        let mut d = step;
        while d <= range + 1e-9 {
            list.push(d.to_radians());
            list.push(-d.to_radians());
            d += step;
        }
    }
    list
}

/// Up to `most` clearly separate peaks of the score map. Repeating content gives several near equal
/// ones; refining them all lets the right one win.
pub fn top_peaks(grid: &Grid, most: usize, step: f64, centre: Pose) -> Vec<Candidate> {
    let m = grid.m;
    let side = 2 * m + 1;
    let mut order: Vec<usize> = (0..grid.score.len()).filter(|&i| grid.score[i] > -1.0).collect();
    order.sort_by(|&a, &b| grid.score[b].total_cmp(&grid.score[a]));
    let mut found: Vec<(i64, i64, Candidate)> = Vec::new();
    for i in order {
        if found.len() >= most {
            break;
        }
        let score = f64::from(grid.score[i]);
        let (px, py) = (i as i64 % side - m, i as i64 / side - m);
        if let Some(first) = found.first() {
            if score < 0.2 || score < 0.4 * first.2.score {
                break;
            }
        }
        if found.iter().any(|&(ox, oy, _)| (ox - px).pow(2) + (oy - py).pow(2) < 9) {
            continue;
        }
        let pose = Pose { x: centre.x + px as f64 * step, y: centre.y + py as f64 * step, th: grid.th[i] };
        found.push((px, py, Candidate { pose, score }));
    }
    found.into_iter().map(|(_, _, c)| c).collect()
}
