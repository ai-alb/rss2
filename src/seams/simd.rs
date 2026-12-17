//! The hot loops of the block match, written for the vector unit (AVX, always there on the Zen target).
//! Each gives the same bits as the plain loop it replaces: every lane does the same operations in the
//! same order.

use std::arch::x86_64::*;

use super::block::{LANES, WIDE};

/// Sum of block times image in `f32`, for `N` image starting places at once (the block is loaded once
/// for all of them). `half` (a multiple of `WIDE`) is the row length, `across` the image's row step.
pub fn dots<const N: usize>(block: &[f32], half: usize, across: usize, images: [&[f32]; N]) -> [f32; N] {
    let (rows, steps) = (block.len() / half, half / WIDE);
    let need = rows.saturating_sub(1) * across + steps * WIDE;
    assert!(images.iter().all(|i| i.len() >= need));
    // SAFETY: a load starts at most at `rows * half - 8` in the block and at `need - 8` in an image.
    unsafe {
        let mut acc = [_mm256_setzero_ps(); N];
        for j in 0..rows {
            for c in 0..steps {
                let t = _mm256_loadu_ps(block.as_ptr().add(j * half + c * WIDE));
                for (a, image) in acc.iter_mut().zip(&images) {
                    let v = _mm256_loadu_ps(image.as_ptr().add(j * across + c * WIDE));
                    *a = _mm256_add_ps(*a, _mm256_mul_ps(t, v));
                }
            }
        }
        acc.map(|a| {
            let mut lane = [0.0f32; WIDE];
            _mm256_storeu_ps(lane.as_mut_ptr(), a);
            lane.iter().sum()
        })
    }
}

/// The sums (b, b b, a b) of two runs of equal length, added to `out`. Lane i takes every `LANES`th
/// value from i on; the values past the last whole group go to lane 0, first.
pub fn add_cross(a: &[f64], b: &[f64], out: &mut [[f64; LANES]; 3]) {
    let n = a.len().min(b.len());
    let whole = n - n % LANES;
    for (&u, &v) in a[whole..n].iter().zip(&b[whole..n]) {
        out[0][0] += v;
        out[1][0] += v * v;
        out[2][0] += u * v;
    }
    // SAFETY: loads stay below `whole`, stores inside the 8 lanes of each sum.
    unsafe {
        let load = |p: &[f64; LANES]| [_mm256_loadu_pd(p.as_ptr()), _mm256_loadu_pd(p.as_ptr().add(4))];
        let (mut s, mut q, mut x) = (load(&out[0]), load(&out[1]), load(&out[2]));
        for at in (0..whole).step_by(LANES) {
            for h in 0..2 {
                let u = _mm256_loadu_pd(a.as_ptr().add(at + 4 * h));
                let v = _mm256_loadu_pd(b.as_ptr().add(at + 4 * h));
                s[h] = _mm256_add_pd(s[h], v);
                q[h] = _mm256_add_pd(q[h], _mm256_mul_pd(v, v));
                x[h] = _mm256_add_pd(x[h], _mm256_mul_pd(u, v));
            }
        }
        for (lanes, sum) in out.iter_mut().zip([s, q, x]) {
            _mm256_storeu_pd(lanes.as_mut_ptr(), sum[0]);
            _mm256_storeu_pd(lanes.as_mut_ptr().add(4), sum[1]);
        }
    }
}

/// `cubic` for four fractions, one per lane: the same operations in the same order.
#[inline]
unsafe fn cubic4(t: __m256d) -> [__m256d; 4] {
    let t2 = _mm256_mul_pd(t, t);
    let t3 = _mm256_mul_pd(t2, t);
    let m = |c: f64, v: __m256d| _mm256_mul_pd(_mm256_set1_pd(c), v);
    [
        _mm256_sub_pd(_mm256_add_pd(m(-0.5, t3), t2), m(0.5, t)),
        _mm256_add_pd(_mm256_sub_pd(m(1.5, t3), m(2.5, t2)), _mm256_set1_pd(1.0)),
        _mm256_add_pd(_mm256_add_pd(m(-1.5, t3), m(2.0, t2)), m(0.5, t)),
        _mm256_sub_pd(m(0.5, t3), m(0.5, t2)),
    ]
}

/// `cubic` and `Grey::taps` for four pixels, one per lane: the same operations in the same order.
/// `at` = the first tap of each pixel, `frac` = its x and y fractions.
///
/// SAFETY: `d[at[n] + j * w + k]` must exist for all n, and j, k below 4; `out` holds 4 values.
#[inline]
pub unsafe fn four(d: &[f32], w: usize, at: [usize; 4], frac: &[[f64; 4]; 2], out: &mut [f64]) {
    let wx = cubic4(_mm256_loadu_pd(frac[0].as_ptr()));
    let wy = cubic4(_mm256_loadu_pd(frac[1].as_ptr()));
    let mut sum = _mm256_setzero_pd();
    for (j, wyj) in wy.iter().enumerate() {
        // row j of each pixel, turned so that register k holds tap k of the four pixels
        let [a, b, c, e] = at.map(|at| _mm_loadu_ps(d.as_ptr().add(at + j * w)));
        let (lo_ab, hi_ab) = (_mm_unpacklo_ps(a, b), _mm_unpackhi_ps(a, b));
        let (lo_ce, hi_ce) = (_mm_unpacklo_ps(c, e), _mm_unpackhi_ps(c, e));
        let taps = [_mm_movelh_ps(lo_ab, lo_ce), _mm_movehl_ps(lo_ce, lo_ab), _mm_movelh_ps(hi_ab, hi_ce), _mm_movehl_ps(hi_ce, hi_ab)];
        let mut row = _mm256_setzero_pd();
        for (wxk, v) in wx.iter().zip(taps) {
            row = _mm256_add_pd(row, _mm256_mul_pd(*wxk, _mm256_cvtps_pd(v)));
        }
        sum = _mm256_add_pd(sum, _mm256_mul_pd(row, *wyj));
    }
    _mm256_storeu_pd(out.as_mut_ptr(), sum);
}

/// Source places and cubic weights of one output pixel: the 4 x 4 taps (columns and rows already edge clamped).
#[derive(Clone, Copy, Default)]
pub struct Taps {
    pub cols: [usize; 4],
    pub rows: [usize; 4],
    pub wx: [f64; 4],
    pub wy: [f64; 4],
}

/// `N` output pixels of a 3 channel scan from their 4 x 4 taps, at once. Per pixel: one channel per lane (lane 3
/// is a spare), the taps added in the order of the plain loop (rows, then columns), a product and an add each,
/// no fused multiply-add; then rounded as `(v + 0.5).floor().clamp(0, 255) as u8`. Same bits as that loop. The
/// pixels are side by side only so that their add chains (16 long) run in parallel.
#[inline]
pub fn sample3<const N: usize>(data: &[u8], w: usize, t: &[Taps; N]) -> [[u8; 3]; N] {
    // SAFETY: only register operations; every byte is read through a checked slice.
    unsafe {
        let mut acc = [_mm256_setzero_pd(); N];
        for n in 0..4 {
            for m in 0..4 {
                for (a, t) in acc.iter_mut().zip(t) {
                    let q = (t.rows[n] * w + t.cols[m]) * 3;
                    // 4 bytes from the pixel on (the 4th is the next pixel's, ignored); the last pixel of the
                    // plane has none, as the plain loop reads only 3
                    let word = match data.get(q..q + 4) {
                        Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                        None => u32::from_le_bytes([data[q], data[q + 1], data[q + 2], 0]),
                    };
                    let px = _mm256_cvtepi32_pd(_mm_cvtepu8_epi32(_mm_cvtsi32_si128(word as i32)));
                    *a = _mm256_add_pd(*a, _mm256_mul_pd(_mm256_set1_pd(t.wx[m] * t.wy[n]), px));
                }
            }
        }
        acc.map(|a| {
            let r = _mm256_floor_pd(_mm256_add_pd(a, _mm256_set1_pd(0.5)));
            // max first: a NaN gives 0, as `NaN as u8`
            let r = _mm256_min_pd(_mm256_max_pd(r, _mm256_setzero_pd()), _mm256_set1_pd(255.0));
            let mut lanes = [0i32; 4];
            _mm_storeu_si128(lanes.as_mut_ptr().cast(), _mm256_cvttpd_epi32(r));
            [lanes[0] as u8, lanes[1] as u8, lanes[2] as u8]
        })
    }
}

/// Where the four pixels `x..x + 4` of row `y` come from, for pixels that lie in one mesh cell (column `gi`,
/// first node `k`; `ty` = the row's fraction in the cell): the same numbers as the plain per-pixel code
/// (`warp::pixels`), four lanes at once. Written to `out`; the result has bit i set where pixel i is the
/// scan's own (shift under 0.02 px: its `out[i]` is left as it was, not to be used). `None` altogether when a
/// source place is not a plain number below 10^9 (NaN, huge): the caller then takes the plain code.
pub fn plan4(fx: &[f32], fy: &[f32], nx: usize, k: usize, gi: usize, g: f64, ty: f64, x: usize, y: usize, size: (usize, usize), out: &mut [Taps; 4]) -> Option<u8> {
    let (w, h) = size;
    // SAFETY: only register operations and checked slice reads.
    unsafe {
        let xs = _mm256_set_pd((x + 3) as f64, (x + 2) as f64, (x + 1) as f64, x as f64);
        let tx = _mm256_sub_pd(_mm256_div_pd(xs, _mm256_set1_pd(g)), _mm256_set1_pd(gi as f64));
        let (omtx, omty, tyv) = (_mm256_sub_pd(_mm256_set1_pd(1.0), tx), _mm256_set1_pd(1.0 - ty), _mm256_set1_pd(ty));
        let at = |p: &[f32]| {
            let c = |i: usize| _mm256_set1_pd(f64::from(p[i]));
            let top = _mm256_add_pd(_mm256_mul_pd(c(k), omtx), _mm256_mul_pd(c(k + 1), tx));
            let bottom = _mm256_add_pd(_mm256_mul_pd(c(k + nx), omtx), _mm256_mul_pd(c(k + nx + 1), tx));
            _mm256_add_pd(_mm256_mul_pd(top, omty), _mm256_mul_pd(bottom, tyv))
        };
        let (dx, dy) = (at(fx), at(fy));
        let small = |d: __m256d| _mm256_cmp_pd::<_CMP_LT_OQ>(_mm256_andnot_pd(_mm256_set1_pd(-0.0), d), _mm256_set1_pd(0.02));
        let own = _mm256_movemask_pd(_mm256_and_pd(small(dx), small(dy))) as u8;
        let px = _mm256_sub_pd(xs, dx);
        let py = _mm256_sub_pd(_mm256_set1_pd(y as f64), dy);
        let (fx0, fy0) = (_mm256_floor_pd(px), _mm256_floor_pd(py));
        let (wx, wy) = (cubic4(_mm256_sub_pd(px, fx0)), cubic4(_mm256_sub_pd(py, fy0)));
        let (mut ix, mut iy) = ([0.0f64; 4], [0.0f64; 4]);
        _mm256_storeu_pd(ix.as_mut_ptr(), fx0);
        _mm256_storeu_pd(iy.as_mut_ptr(), fy0);
        for (m, (a, b)) in wx.iter().zip(&wy).enumerate() {
            let (mut lx, mut ly) = ([0.0f64; 4], [0.0f64; 4]);
            _mm256_storeu_pd(lx.as_mut_ptr(), *a);
            _mm256_storeu_pd(ly.as_mut_ptr(), *b);
            for i in 0..4 {
                out[i].wx[m] = lx[i];
                out[i].wy[m] = ly[i];
            }
        }
        for i in 0..4 {
            if own >> i & 1 == 1 {
                continue;
            }
            // a plain number, not NaN, and inside what an i32 holds: the plain code's `as i64` agrees
            if !(ix[i].abs() < 1e9 && iy[i].abs() < 1e9) {
                return None;
            }
            let (cx, cy) = (ix[i] as i64, iy[i] as i64);
            out[i].cols = std::array::from_fn(|m| (cx + m as i64 - 1).clamp(0, w as i64 - 1) as usize);
            out[i].rows = std::array::from_fn(|n| (cy + n as i64 - 1).clamp(0, h as i64 - 1) as usize);
        }
        Some(own)
    }
}
