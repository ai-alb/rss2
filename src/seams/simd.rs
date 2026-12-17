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

/// `cubic` and `Grey::taps` for four pixels, one per lane: the same operations in the same order.
/// `at` = the first tap of each pixel, `frac` = its x and y fractions.
///
/// SAFETY: `d[at[n] + j * w + k]` must exist for all n, and j, k below 4; `out` holds 4 values.
#[inline]
pub unsafe fn four(d: &[f32], w: usize, at: [usize; 4], frac: &[[f64; 4]; 2], out: &mut [f64]) {
    let k = |v: f64| _mm256_set1_pd(v);
    let cubic4 = |t: __m256d| {
        let t2 = _mm256_mul_pd(t, t);
        let t3 = _mm256_mul_pd(t2, t);
        let m = |c: f64, v: __m256d| _mm256_mul_pd(k(c), v);
        [
            _mm256_sub_pd(_mm256_add_pd(m(-0.5, t3), t2), m(0.5, t)),
            _mm256_add_pd(_mm256_sub_pd(m(1.5, t3), m(2.5, t2)), k(1.0)),
            _mm256_add_pd(_mm256_add_pd(m(-1.5, t3), m(2.0, t2)), m(0.5, t)),
            _mm256_sub_pd(m(0.5, t3), m(0.5, t2)),
        ]
    };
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
