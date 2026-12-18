//! Blur-aware seam (design D52). Where two pieces overlap, the sharper one is measured per tile and the
//! seam of the blend moves toward it, so a soft part of one scan is replaced by the sharp copy in the other.
//! Equal sharpness changes nothing: the picture is the same as without this step.
//!
//! Sharpness = squared neighbour differences (Brenner) of the piece's own pixels, noise cut off, summed per
//! output tile over the pixels that another piece covers too. Only the ratio of two pieces on the same
//! tile counts, so the page content cancels.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use super::compose::Layer;
use super::plan::{Seam, Settings};

/// Tile side in output pixels.
const TILE: i64 = 64;
/// Every second data pixel in both directions is measured.
const STEP: usize = 2;
/// Differences of up to this many grey levels count as noise.
const CORE: i32 = 4;
/// A tile needs at least this many measured pixels per piece.
const MIN_POINTS: u32 = 64;
/// A tile needs at least this much energy in its sharper piece (blank paper decides nothing).
const MIN_TOTAL: f64 = 20_000.0;
/// Ratio of the two pieces from which the seam starts to move, and at which it moves fully.
const R0: f64 = 1.4;
const R1: f64 = 2.5;
/// How far the seam may move, in output pixels at 100 %.
const REACH: f64 = 400.0;
/// Margin at a piece edge where no measure is taken, output pixels.
const EDGE: f64 = 4.0;

/// Squared difference of two neighbours, noise cut off (grey = sum of R, G, B divided by 3).
pub fn grad(a: i32, b: i32) -> f64 {
    let d = ((a - b).abs() - 3 * CORE).max(0) as f64 / 3.0;
    d * d
}

/// From the ratio of the sharper tile to the other: 0 below `R0`, 1 from `R1`.
pub fn strength(ratio: f64) -> f32 {
    ((ratio - R0) / (R1 - R0)).clamp(0.0, 1.0) as f32
}

/// The verdict for one tile. `tiles`: (energy sum, points) per piece. Returns the index of the sharper
/// piece and how clearly (0 to 1), or `None` where nothing can be said.
pub fn decide(tiles: &[(f64, u32)]) -> Option<(usize, f32)> {
    let ok: Vec<(usize, f64, f64)> =
        tiles.iter().enumerate().filter(|(_, t)| t.1 >= MIN_POINTS).map(|(i, t)| (i, t.0, t.0 / f64::from(t.1))).collect();
    if ok.len() < 2 {
        return None;
    }
    let best = ok.iter().max_by(|a, b| a.2.total_cmp(&b.2))?;
    if best.1 < MIN_TOTAL {
        return None;
    }
    let other = ok.iter().filter(|o| o.0 != best.0).map(|o| o.2).fold(0.0, f64::max);
    Some((best.0, strength(best.2 / other.max(1.0))))
}

/// How much each piece is favoured across the output: 0 = not at all, 1 = the seam moves its whole reach
/// toward this piece. Values sit at tile centres and are read bilinearly, so the seam bends smoothly.
pub struct Field {
    tx: usize,
    ty: usize,
    v: Vec<f32>,
    /// Distance the seam may move, output pixels.
    pub reach: f64,
    /// The favour grows over this distance from the piece edge, output pixels.
    pub fade: f64,
}

impl Field {
    /// The favour at output pixel (x, y).
    pub fn at(&self, x: i64, y: i64) -> f32 {
        let fx = ((x as f64 + 0.5) / TILE as f64 - 0.5).clamp(0.0, (self.tx - 1) as f64);
        let fy = ((y as f64 + 0.5) / TILE as f64 - 0.5).clamp(0.0, (self.ty - 1) as f64);
        let (i, j) = (fx.floor() as usize, fy.floor() as usize);
        let (i2, j2) = ((i + 1).min(self.tx - 1), (j + 1).min(self.ty - 1));
        let (u, w) = ((fx - i as f64) as f32, (fy - j as f64) as f32);
        let g = |a: usize, b: usize| self.v[b * self.tx + a];
        let top = g(i, j) + (g(i2, j) - g(i, j)) * u;
        let bottom = g(i, j2) + (g(i2, j2) - g(i, j2)) * u;
        top + (bottom - top) * w
    }
}

/// What the check found, for the status line.
pub struct Report {
    /// Per piece (drawing order): tiles where it is the softer one, tiles measured against another piece.
    pub count: Vec<(u32, u32)>,
    /// Tiles per row of `flagged`.
    tx: usize,
    /// Per tile: one piece is clearly softer than another there.
    flagged: Vec<bool>,
}

impl Report {
    /// Tiles where a soft part was found.
    pub fn soft_tiles(&self) -> u32 {
        self.flagged.iter().filter(|f| **f).count() as u32
    }
}

/// Energy and point count per tile of one piece, over its own pixels that another piece covers.
fn measure(q: &Layer, others: &[&Layer], w: usize, h: usize, tx: usize, cancel: &AtomicBool) -> Vec<(f64, u32)> {
    let ty = h.div_ceil(TILE as usize);
    let mut out = vec![(0.0f64, 0u32); tx * ty];
    let d = q.data_px();
    if d.w < 2 || d.h < 2 {
        return out;
    }
    let grey = |u: usize, v: usize| {
        let o = (v * d.w + u) * 3;
        i32::from(d.d[o]) + i32::from(d.d[o + 1]) + i32::from(d.d[o + 2])
    };
    for v in (0..d.h - 1).step_by(STEP) {
        if v % 256 == 0 && cancel.load(Ordering::Relaxed) {
            break;
        }
        for u in (0..d.w - 1).step_by(STEP) {
            let (x, y) = q.to_output(u as f64 + 0.5, v as f64 + 0.5);
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                continue;
            }
            let (xi, yi) = (x as i64, y as i64);
            if !others.iter().any(|o| o.covers(xi, yi, EDGE)) {
                continue;
            }
            if !q.covers(xi, yi, EDGE) {
                continue;
            }
            let g = grey(u, v);
            let e = grad(g, grey(u + 1, v)) + grad(g, grey(u, v + 1));
            let t = &mut out[(yi / TILE) as usize * tx + (xi / TILE) as usize];
            t.0 += e;
            t.1 += 1;
        }
    }
    out
}

/// Measures every piece against the others and hands each a `Field` that favours it where it is clearly
/// sharper. `blend` is the blend width in output pixels, `sc` the output scale. Returns `None` for fewer than
/// two pieces or when stopped. Equal pieces get no field: their output is unchanged.
pub fn apply(layers: &mut [Layer], w: usize, h: usize, blend: f64, sc: f64, cancel: &AtomicBool) -> Option<Report> {
    let n = layers.len();
    if n < 2 || w == 0 || h == 0 {
        return None;
    }
    let tx = w.div_ceil(TILE as usize);
    let ty = h.div_ceil(TILE as usize);
    let per: Vec<Vec<(f64, u32)>> = {
        let all: &[Layer] = layers;
        thread::scope(|scope| {
            let jobs: Vec<_> = (0..n)
                .map(|i| {
                    let others: Vec<&Layer> = all.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o).collect();
                    let q = &all[i];
                    scope.spawn(move || measure(q, &others, w, h, tx, cancel))
                })
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
        })
    };
    if cancel.load(Ordering::Relaxed) || per.iter().any(Vec::is_empty) {
        return None;
    }
    let mut fields = vec![vec![0.0f32; tx * ty]; n];
    let mut count = vec![(0u32, 0u32); n];
    let mut flagged = vec![false; tx * ty];
    for t in 0..tx * ty {
        let tiles: Vec<(f64, u32)> = per.iter().map(|p| p[t]).collect();
        for (i, tile) in tiles.iter().enumerate() {
            if tile.1 >= MIN_POINTS && tiles.iter().filter(|o| o.1 >= MIN_POINTS).count() >= 2 {
                count[i].1 += 1;
            }
        }
        if let Some((best, s)) = decide(&tiles) {
            fields[best][t] = s;
            if s > 0.0 {
                flagged[t] = true;
                for (i, tile) in tiles.iter().enumerate() {
                    if i != best && tile.1 >= MIN_POINTS {
                        count[i].0 += 1;
                    }
                }
            }
        }
    }
    for (layer, v) in layers.iter_mut().zip(fields) {
        if v.iter().any(|s| *s > 0.0) {
            layer.set_bias(Arc::new(Field { tx, ty, v, reach: REACH * sc, fade: (3.0 * blend).max(24.0 * sc) }));
        }
    }
    Some(Report { count, tx, flagged })
}

/// The settings ask for the check: blend seam and the Export checkbox on, thin overlap mode off (the strips
/// are too narrow to compare).
pub fn enabled(s: &Settings) -> bool {
    s.blur && !s.thin && s.seam == Seam::Blend
}

/// `apply` when the settings ask for it (blend seam, check on); `plan_w` x `plan_h` is the output.
pub fn for_settings(layers: &mut [Layer], plan_w: usize, plan_h: usize, s: &Settings, sc: f64, cancel: &AtomicBool) -> Option<Report> {
    if !enabled(s) {
        return None;
    }
    apply(layers, plan_w, plan_h, s.blend_px.max(0.0) * sc, sc, cancel)
}

/// The status sentence for a report; `names` are the piece names in drawing order. Empty when nothing was
/// soft.
pub fn sentence(report: &Report, names: &[String]) -> String {
    let soft: Vec<String> = report
        .count
        .iter()
        .zip(names)
        .filter(|(c, _)| c.0 > 0)
        .map(|(c, name)| format!("{name} ({} of {} overlap tiles)", c.0, c.1))
        .collect();
    if soft.is_empty() {
        return String::new();
    }
    format!("Blur check: softer than the overlapping scan: {}. The sharper copy was used there.", soft.join(", "))
}

/// Red tint colour and green tint colour of the `Blur check` display, and how strongly they cover.
const RED: [i32; 3] = [255, 70, 70];
const GREEN: [i32; 3] = [60, 210, 120];
const TINT: i32 = 45;
/// Summed channel difference from which a pixel counts as replaced by the sharper copy.
const CHANGED: i32 = 12;

/// Colours the picture for the `Blur check` display (design D52). `out` is RGBA of the picture with the
/// check, `before` is RGB of the same picture without it. In tiles where a soft part was found, pixels two
/// pieces cover are tinted: green where the check changed them (the sharper copy is shown), red where the
/// soft scan is still shown.
pub fn tint(out: &mut [u8], before: &[u8], layers: &[Layer], w: usize, h: usize, report: &Report) {
    for y in 0..h {
        let row = y / TILE as usize * report.tx;
        for x in 0..w {
            if !report.flagged.get(row + x / TILE as usize).copied().unwrap_or(false) {
                continue;
            }
            let (xi, yi) = (x as i64, y as i64);
            if layers.iter().filter(|l| l.covers(xi, yi, EDGE)).count() < 2 {
                continue;
            }
            let i = y * w + x;
            let (Some(px), Some(was)) = (out.get_mut(i * 4..i * 4 + 3), before.get(i * 3..i * 3 + 3)) else {
                continue;
            };
            let diff: i32 = px.iter().zip(was).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).sum();
            let c = if diff > CHANGED { GREEN } else { RED };
            for (v, t) in px.iter_mut().zip(c) {
                *v = ((i32::from(*v) * (100 - TINT) + t * TINT) / 100) as u8;
            }
        }
    }
}
