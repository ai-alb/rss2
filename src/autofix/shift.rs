//! Best shift between two match maps (html `afRaw`, `afBestShift`, 3021-3068).

use std::sync::{Arc, Mutex, OnceLock};

use super::fft::Fft;

pub const MAX_STRIP: f64 = 0.5;
pub const BIG_STRIP: f64 = 0.92;
const MIN_FRAC: f64 = 0.015;
const MIN_PIX: isize = 4;
const MIN_E: f64 = 0.2;

/// A match map with its sums, ready for any overlap rectangle.
pub struct Mask {
    pub w: usize,
    pub h: usize,
    values: Vec<f32>,
    sum: Vec<f64>,
    squares: Vec<f64>,
    variance: f64,
    /// Spectra made so far, one per transform side: the same map is matched against several others.
    spectra: Mutex<Vec<(usize, Arc<OnceLock<Spectrum>>)>>,
}

/// Real and imaginary parts of a map's transform.
type Spectrum = Arc<(Vec<f64>, Vec<f64>)>;

/// Score (0..1) and where B's top-left lies in A's map.
#[derive(Clone, Copy, Default)]
pub struct Shift {
    pub v: f64,
    pub x: isize,
    pub y: isize,
}

fn integral(values: &[f32], w: usize, h: usize, square: bool) -> Vec<f64> {
    let mut out = vec![0.0; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0.0;
        for x in 0..w {
            let v = f64::from(values[y * w + x]);
            row += if square { v * v } else { v };
            out[(y + 1) * (w + 1) + x + 1] = out[y * (w + 1) + x + 1] + row;
        }
    }
    out
}

fn area(table: &[f64], w: usize, x: usize, y: usize, cw: usize, ch: usize) -> f64 {
    let at = |x: usize, y: usize| table[y * (w + 1) + x];
    at(x + cw, y + ch) - at(x + cw, y) - at(x, y + ch) + at(x, y)
}

impl Mask {
    /// `values` holds `w` x `h` entries, both at least 1.
    pub fn new(values: Vec<f32>, w: usize, h: usize) -> Self {
        let sum = integral(&values, w, h, false);
        let squares = integral(&values, w, h, true);
        let n = (w * h) as f64;
        let (t1, t2) = (area(&sum, w, 0, 0, w, h), area(&squares, w, 0, 0, w, h));
        let variance = ((t2 - t1 * t1 / n) / n).max(1e-9);
        Self { w, h, values, sum, squares, variance, spectra: Mutex::new(Vec::new()) }
    }

    /// The transform of the map on an `n` x `n` square, made once per `n` (the same numbers as making it
    /// each time). Threads that ask for the same one wait for the first.
    fn spectrum(&self, fft: &Fft, n: usize) -> Spectrum {
        let slot = match self.spectra.lock() {
            Ok(mut kept) => match kept.iter().find(|(side, _)| *side == n) {
                Some((_, slot)) => Arc::clone(slot),
                None => {
                    let slot = Arc::new(OnceLock::new());
                    kept.push((n, Arc::clone(&slot)));
                    slot
                }
            },
            Err(_) => Arc::new(OnceLock::new()),
        };
        Arc::clone(slot.get_or_init(|| {
            let (mut re, mut im) = (vec![0.0; n * n], vec![0.0; n * n]);
            for (y, row) in self.values.chunks(self.w).enumerate() {
                for (x, &v) in row.iter().enumerate() {
                    re[y * n + x] = f64::from(v);
                }
            }
            fft.square(&mut re, &mut im, false, self.h);
            Arc::new((re, im))
        }))
    }
}

/// Raw correlations of `a` with each of `bs`, and their side length. The results are real, so
/// two share one inverse transform.
pub fn raw(a: &Mask, bs: &[&Mask]) -> (usize, Vec<Vec<f64>>) {
    let bw = bs.iter().map(|b| b.w).max().unwrap_or(0);
    let bh = bs.iter().map(|b| b.h).max().unwrap_or(0);
    let n = (a.w + bw).max(a.h + bh).next_power_of_two();
    let fft = Fft::new(n);
    let spectrum_a = a.spectrum(&fft, n);
    let (ar, ai) = (&spectrum_a.0, &spectrum_a.1);
    let mut out = Vec::with_capacity(bs.len());
    for pair in bs.chunks(2) {
        let (mut re, mut im) = (vec![0.0; n * n], vec![0.0; n * n]);
        for (k, b) in pair.iter().enumerate() {
            let spectrum_b = b.spectrum(&fft, n);
            let (br, bi) = (&spectrum_b.0, &spectrum_b.1);
            for i in 0..n * n {
                let (pr, pi) = (ar[i] * br[i] + ai[i] * bi[i], ai[i] * br[i] - ar[i] * bi[i]);
                if k == 0 {
                    (re[i], im[i]) = (pr, pi);
                } else {
                    re[i] -= pi;
                    im[i] += pr;
                }
            }
        }
        fft.square(&mut re, &mut im, true, n);
        out.push(re);
        if pair.len() == 2 {
            out.push(im);
        }
    }
    (n, out)
}

/// Best shift of `b` on `a` whose overlap is an edge strip, by normalised cross-correlation
/// over the overlap only. `corr` and `n` come from `raw`.
pub fn best(a: &Mask, b: &Mask, n: usize, corr: &[f64], max_strip: f64) -> Shift {
    let (aw, ah, bw, bh) = (a.w as isize, a.h as isize, b.w as isize, b.h as isize);
    let smaller = (aw * ah).min(bw * bh) as f64;
    let mut best = Shift::default();
    for sy in 1 - bh..ah {
        let (y0, y1) = (sy.max(0), ah.min(sy + bh));
        let oh = y1 - y0;
        if oh < MIN_PIX {
            continue;
        }
        let fh = oh as f64 / ah.min(bh) as f64;
        for sx in 1 - bw..aw {
            let (x0, x1) = (sx.max(0), aw.min(sx + bw));
            let ow = x1 - x0;
            if ow < MIN_PIX || (ow as f64 / aw.min(bw) as f64).min(fh) > max_strip {
                continue;
            }
            let count = (ow * oh) as f64;
            let frac = count / smaller;
            if frac < MIN_FRAC {
                continue;
            }
            let (cw, ch) = (ow as usize, oh as usize);
            let (ax, ay) = (x0 as usize, y0 as usize);
            let (bx, by) = ((x0 - sx) as usize, (y0 - sy) as usize);
            let sa = area(&a.sum, a.w, ax, ay, cw, ch);
            let sb = area(&b.sum, b.w, bx, by, cw, ch);
            let va = area(&a.squares, a.w, ax, ay, cw, ch) - sa * sa / count;
            let vb = area(&b.squares, b.w, bx, by, cw, ch) - sb * sb / count;
            if va < MIN_E * count * a.variance || vb < MIN_E * count * b.variance {
                continue;
            }
            let at = sy.rem_euclid(n as isize) as usize * n + sx.rem_euclid(n as isize) as usize;
            let v = (corr[at] - sa * sb / count) / (va * vb).sqrt() * (0.5 + 0.5 * (frac / 0.06).min(1.0));
            if v > best.v {
                best = Shift { v, x: sx, y: sy };
            }
        }
    }
    best
}
