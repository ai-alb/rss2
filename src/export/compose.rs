//! Puts the pieces together (html 1832-1950): seam blend (`sbCompose`) and top piece wins (`composeTop`).
//! The picture is cut into bands of rows that worker threads fill.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::blur::Field;
use super::level;
use super::pixels::{self, byte, PieceData};
use super::plan::{Plan, Seam};
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// Where two pieces disagree by more than this (mean of R, G, B) the winner's pixel is used as it is,
/// so a misregistered line is not doubled (html `SEAMDIS`).
const SEAMDIS: f32 = 70.0;
/// Pixels per band at most (html strip 1.5e6).
const BAND_PIXELS: usize = 1_500_000;
/// Pixels per band of the blend: its work buffers take 44 bytes per pixel in every worker.
const BLEND_BAND_PIXELS: usize = 250_000;

/// The buffers of one blend band, kept by a worker from band to band.
#[derive(Default)]
struct Work {
    dmax: Vec<f64>,
    acc: Vec<f32>,
    sum: Vec<f32>,
    lo: Vec<f32>,
    hi: Vec<f32>,
    win: Vec<f32>,
}

fn refill<T: Copy>(v: &mut Vec<T>, len: usize, value: T) {
    v.clear();
    v.resize(len, value);
}

impl Work {
    /// The state of a fresh band of `n` pixels.
    fn reset(&mut self, n: usize) {
        refill(&mut self.dmax, n, -1.0);
        refill(&mut self.acc, n * 3, 0.0);
        refill(&mut self.sum, n, 0.0);
        refill(&mut self.lo, n, 1e9);
        refill(&mut self.hi, n, -1.0);
        refill(&mut self.win, n * 3, 0.0);
    }
}

/// Why a render stopped early.
pub enum Stop {
    Cancelled,
    Failed(String),
}

/// One piece ready to be drawn: its pixels and where they sit in the output.
pub struct Layer {
    data: Arc<PieceData>,
    /// Centre in output pixels.
    cx: f64,
    cy: f64,
    /// Cosine and sine of the turn.
    c: f64,
    s: f64,
    /// Half size in output pixels.
    hw: f64,
    hh: f64,
    /// Box round the piece, in output pixels.
    x0: i64,
    x1: i64,
    y0: i64,
    y1: i64,
    /// Data pixels per output pixel.
    fx: f64,
    fy: f64,
    /// Lossless copy: right angle at whole pixels (html `nearest`).
    nearest: bool,
    /// Favour from the blur check (`blur.rs`); none = the plain depth decides.
    bias: Option<Arc<Field>>,
}

impl Layer {
    /// `turn` is (sine, cosine) of the piece's turn, `half` its half size in output pixels.
    pub(super) fn new(data: Arc<PieceData>, centre: (f64, f64), turn: (f64, f64), half: (f64, f64), nearest: bool) -> Self {
        let ((cx, cy), (s, c), (hw, hh)) = (centre, turn, half);
        let ex = c.abs() * hw + s.abs() * hh;
        let ey = s.abs() * hw + c.abs() * hh;
        Self {
            fx: data.w as f64 / (2.0 * hw),
            fy: data.h as f64 / (2.0 * hh),
            data,
            cx,
            cy,
            c,
            s,
            hw,
            hh,
            x0: (cx - ex).floor() as i64 - 1,
            x1: (cx + ex).ceil() as i64 + 1,
            y0: (cy - ey).floor() as i64 - 1,
            y1: (cy + ey).ceil() as i64 + 1,
            nearest,
            bias: None,
        }
    }

    /// Lets the seam move toward this piece where the blur check found it sharper.
    pub(super) fn set_bias(&mut self, field: Arc<Field>) {
        self.bias = Some(field);
    }

    /// The piece's own pixels.
    pub(super) fn data_px(&self) -> &PieceData {
        &self.data
    }

    /// Output position of the data point (u, v), in data pixels from the top left.
    pub(super) fn to_output(&self, u: f64, v: f64) -> (f64, f64) {
        let (a, b) = (u / self.fx - self.hw, v / self.fy - self.hh);
        (self.cx + self.c * a - self.s * b, self.cy + self.s * a + self.c * b)
    }

    /// The output pixel (x, y) lies in this piece, more than `margin` from its edge.
    pub(super) fn covers(&self, x: i64, y: i64, margin: f64) -> bool {
        self.at(x, y).is_some_and(|(a, b)| self.depth(a, b) > margin)
    }

    /// What decides which piece is on top at (x, y): the depth, plus the blur check's favour, which
    /// grows over `fade` pixels from the edge so a piece never ends in a hard cut.
    fn score(&self, x: i64, y: i64, depth: f64) -> f64 {
        match &self.bias {
            None => depth,
            Some(f) => {
                let s = f64::from(f.at(x, y));
                if s <= 0.0 {
                    depth
                } else {
                    depth + s * f.reach * (depth / f.fade).min(1.0)
                }
            }
        }
    }

    /// Position (a, b) in the piece frame, from its top left, of the output pixel (x, y); None outside.
    fn at(&self, x: i64, y: i64) -> Option<(f64, f64)> {
        let (dx, dy) = (x as f64 + 0.5 - self.cx, y as f64 + 0.5 - self.cy);
        let a = self.hw + self.c * dx + self.s * dy;
        let b = self.hh - self.s * dx + self.c * dy;
        (a >= 0.0 && a < 2.0 * self.hw && b >= 0.0 && b < 2.0 * self.hh).then_some((a, b))
    }

    /// Distance of (a, b) to the nearest edge of the piece.
    fn depth(&self, a: f64, b: f64) -> f64 {
        a.min(2.0 * self.hw - a).min(b).min(2.0 * self.hh - b)
    }

    /// The colour at (a, b): nearest for a lossless copy, else bicubic or bilinear as asked.
    fn colour(&self, a: f64, b: f64, bicubic: bool) -> [f32; 3] {
        let (u, v) = (a * self.fx, b * self.fy);
        if self.nearest {
            self.data.nearest(u, v)
        } else if bicubic {
            self.data.bicubic(u, v)
        } else {
            self.data.bilinear(u, v)
        }
    }

    /// Columns and rows of this piece that fall inside the band `y0..y1` of an output `w` wide.
    fn window(&self, w: usize, y0: usize, y1: usize) -> (i64, i64, i64, i64) {
        let ya = self.y0.max(y0 as i64);
        let yb = self.y1.min(y1 as i64 - 1);
        (self.x0.max(0), self.x1.min(w as i64 - 1), ya, yb)
    }
}

fn is_right(rot: f64) -> bool {
    let m = rot.rem_euclid(90.0);
    !(0.001..=90.0 - 0.001).contains(&m)
}

/// JavaScript `Math.round`: halves go up.
fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// Reads the pixels of every visible piece and places them (html `composeBlend` 1907-1920).
/// `say` gets what is being done.
pub fn layers(
    pieces: &[(Piece, Arc<Scan>)],
    plan: &Plan,
    level_pct: Option<f64>,
    cancel: &AtomicBool,
    say: &dyn Fn(String),
) -> Result<Vec<Layer>, Stop> {
    let sc = plan.sc;
    let mut out = Vec::with_capacity(pieces.len());
    for (p, scan) in pieces {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        say(format!("Preparing R{}C{}\u{2026}", p.row + 1, p.col + 1));
        let mut data = pixels::piece_data(p, scan, if sc < 1.0 { sc } else { 1.0 });
        if let Some(pct) = level_pct {
            say(format!("Levelling paper tone of R{}C{}\u{2026}", p.row + 1, p.col + 1));
            level::level(&mut data, pct);
        }
        let (cw, ch) = p.cropped();
        let (cw, ch) = (f64::from(cw), f64::from(ch));
        let half = (cw * sc / 2.0, ch * sc / 2.0);
        if sc >= 1.0 && is_right(p.rot) {
            // lossless copy: nearest right angle, top left corner on a whole pixel (html 1914)
            let k = (p.rot / 90.0).round() as i64;
            let (w, h) = if k.rem_euclid(2) == 1 { (ch, cw) } else { (cw, ch) };
            let cx = js_round(p.x - w / 2.0 - plan.min_x) + w / 2.0;
            let cy = js_round(p.y - h / 2.0 - plan.min_y) + h / 2.0;
            let turn = match k.rem_euclid(4) {
                0 => (0.0, 1.0),
                1 => (1.0, 0.0),
                2 => (0.0, -1.0),
                _ => (-1.0, 0.0),
            };
            out.push(Layer::new(Arc::new(data), (cx, cy), turn, half, true));
        } else {
            let (s, c) = p.rot.to_radians().sin_cos();
            let centre = ((p.x - plan.min_x) * sc, (p.y - plan.min_y) * sc);
            out.push(Layer::new(Arc::new(data), centre, (s, c), half, false));
        }
    }
    Ok(out)
}

/// What to draw and how.
pub struct Scene<'a> {
    pub w: usize,
    pub h: usize,
    pub layers: &'a [Layer],
    pub seam: Seam,
    /// Blend width in output pixels.
    pub blend: f64,
}

impl Scene<'_> {
    /// Fills the rows `y0..y1` of the output (RGB) into `out`.
    fn band(&self, y0: usize, y1: usize, out: &mut [u8], work: &mut Work) {
        match self.seam {
            Seam::Blend => self.blend_band(y0, y1, out, work),
            Seam::Top => self.top_band(y0, y1, out),
        }
    }

    /// Every output pixel takes colour from the pieces that cover it. The piece whose pixel lies deepest
    /// inside its own edges wins; within `blend` pixels of that the neighbours fade in (html `sbCompose`).
    fn blend_band(&self, y0: usize, y1: usize, out: &mut [u8], work: &mut Work) {
        let w = self.w;
        let n = w * (y1 - y0);
        let f = self.blend;
        work.reset(n);
        let Work { dmax, acc, sum, lo, hi, win } = work;
        for q in self.layers {
            let (xa, xb, ya, yb) = q.window(w, y0, y1);
            for y in ya..=yb {
                for x in xa..=xb {
                    if let Some((a, b)) = q.at(x, y) {
                        let k = (y as usize - y0) * w + x as usize;
                        let d = q.score(x, y, q.depth(a, b));
                        if d > dmax[k] {
                            dmax[k] = d;
                        }
                    }
                }
            }
        }
        for q in self.layers {
            let (xa, xb, ya, yb) = q.window(w, y0, y1);
            for y in ya..=yb {
                for x in xa..=xb {
                    let Some((a, b)) = q.at(x, y) else {
                        continue;
                    };
                    let k = (y as usize - y0) * w + x as usize;
                    let d = q.score(x, y, q.depth(a, b));
                    let mut weight = if f > 0.0 {
                        ((d - dmax[k] + f) / f).clamp(0.0, 1.0)
                    } else if d >= dmax[k] - 1e-6 {
                        1.0
                    } else {
                        0.0
                    };
                    if weight <= 0.0 {
                        continue;
                    }
                    weight = weight * weight * (3.0 - 2.0 * weight);
                    let c = q.colour(a, b, false);
                    let wt = weight as f32;
                    for (i, v) in c.iter().enumerate() {
                        acc[k * 3 + i] += wt * v;
                    }
                    sum[k] += wt;
                    let lu = (c[0] + c[1] + c[2]) / 3.0;
                    lo[k] = lo[k].min(lu);
                    hi[k] = hi[k].max(lu);
                    if d >= dmax[k] - 1e-6 {
                        win[k * 3..k * 3 + 3].copy_from_slice(&c);
                    }
                }
            }
        }
        for k in 0..n {
            let s = sum[k];
            for i in 0..3 {
                let v = if s > 0.0 && f > 0.0 && hi[k] - lo[k] > SEAMDIS {
                    win[k * 3 + i]
                } else if s > 0.0 {
                    acc[k * 3 + i] / s
                } else {
                    255.0
                };
                out[k * 3 + i] = byte(v);
            }
        }
    }

    /// White, then the pieces in drawing order, the last on top (html `composeTop`).
    fn top_band(&self, y0: usize, y1: usize, out: &mut [u8]) {
        let w = self.w;
        out.fill(255);
        for q in self.layers {
            let (xa, xb, ya, yb) = q.window(w, y0, y1);
            for y in ya..=yb {
                for x in xa..=xb {
                    if let Some((a, b)) = q.at(x, y) {
                        let c = q.colour(a, b, true);
                        let o = ((y as usize - y0) * w + x as usize) * 3;
                        out[o] = byte(c[0]);
                        out[o + 1] = byte(c[1]);
                        out[o + 2] = byte(c[2]);
                    }
                }
            }
        }
    }

    /// The whole picture, RGB. `progress` gets rows done and rows in all, about ten times a second.
    pub fn render(&self, cancel: &AtomicBool, progress: &dyn Fn(usize, usize)) -> Result<Vec<u8>, Stop> {
        let (w, h) = (self.w, self.h);
        let bytes = w.checked_mul(h).and_then(|n| n.checked_mul(3)).ok_or_else(|| Stop::Failed("The output is too large.".to_string()))?;
        let mut out: Vec<u8> = Vec::new();
        if out.try_reserve_exact(bytes).is_err() {
            return Err(Stop::Failed("Not enough memory for this output size. Pick a smaller size.".to_string()));
        }
        out.resize(bytes, 0);
        let band_pixels = if self.seam == Seam::Blend { BLEND_BAND_PIXELS } else { BAND_PIXELS };
        let rows = (band_pixels / w).max(1);
        let workers = thread::available_parallelism().map_or(2, usize::from).clamp(1, 32);
        {
            let bands: Vec<(usize, &mut [u8])> = out.chunks_mut(w * 3 * rows).enumerate().map(|(i, c)| (i * rows, c)).collect();
            let queue = Mutex::new(bands.into_iter());
            let done = AtomicUsize::new(0);
            // no message is ever sent: the channel closes when the last worker drops its end
            let (alive, finished) = mpsc::channel::<()>();
            thread::scope(|scope| {
                let (queue, done) = (&queue, &done);
                for _ in 0..workers {
                    let alive = alive.clone();
                    scope.spawn(move || {
                        // held until the thread ends
                        let _alive = alive;
                        let mut work = Work::default();
                        loop {
                            if cancel.load(Ordering::Relaxed) {
                                break;
                            }
                            let next = match queue.lock() {
                                Ok(mut q) => q.next(),
                                Err(_) => None,
                            };
                            let Some((y0, band)) = next else {
                                break;
                            };
                            let y1 = y0 + band.len() / (w * 3);
                            self.band(y0, y1, band, &mut work);
                            done.fetch_add(y1 - y0, Ordering::Relaxed);
                        }
                    });
                }
                drop(alive);
                loop {
                    progress(done.load(Ordering::Relaxed), h);
                    if let Err(RecvTimeoutError::Disconnected) = finished.recv_timeout(Duration::from_millis(100)) {
                        break;
                    }
                }
            });
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        Ok(out)
    }
}

impl Scene<'_> {
    /// Only the rows of these strips (`y0..y1` each, inside the picture), RGB, one buffer per strip, in the
    /// order given. The size estimate uses it: the same drawing code as `render`, a few rows only.
    pub fn render_strips(&self, strips: &[(usize, usize)], cancel: &AtomicBool) -> Result<Vec<Vec<u8>>, Stop> {
        let w = self.w;
        let workers = thread::available_parallelism().map_or(2, usize::from).clamp(1, 32).min(strips.len().max(1));
        let next = AtomicUsize::new(0);
        let made: Mutex<Vec<(usize, Vec<u8>)>> = Mutex::new(Vec::new());
        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    let mut work = Work::default();
                    loop {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(y0, y1)) = strips.get(i) else {
                            break;
                        };
                        let mut out = vec![0u8; w * (y1 - y0) * 3];
                        self.band(y0, y1, &mut out, &mut work);
                        if let Ok(mut all) = made.lock() {
                            all.push((i, out));
                        }
                    }
                });
            }
        });
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        let mut parts = made.into_inner().map_err(|_| Stop::Failed("The size estimate failed.".to_string()))?;
        if parts.len() != strips.len() {
            return Err(Stop::Failed("The size estimate failed.".to_string()));
        }
        parts.sort_by_key(|part| part.0);
        Ok(parts.into_iter().map(|part| part.1).collect())
    }
}

/// Grey from colour with the html's integer formula (`(77 R + 150 G + 29 B) >> 8`), one byte per pixel.
pub fn to_gray(rgb: &[u8]) -> Result<Vec<u8>, Stop> {
    let mut out: Vec<u8> = Vec::new();
    if out.try_reserve_exact(rgb.len() / 3).is_err() {
        return Err(Stop::Failed("Not enough memory for this output size. Pick a smaller size.".to_string()));
    }
    out.extend(rgb.chunks_exact(3).map(|p| ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8) as u8));
    Ok(out)
}
