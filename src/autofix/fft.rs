//! Radix-2 FFT for the match maps (html `afFft`, `afFft2`, 3000-3020).

use std::f64::consts::TAU;

/// Columns copied out together by `square`: eight f64 are one cache line.
const COLUMNS: usize = 8;

/// Twiddle factors for one power-of-two length.
pub struct Fft {
    n: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        let angle = |k: usize| TAU * k as f64 / n as f64;
        Self { n, cos: (0..n / 2).map(|k| angle(k).cos()).collect(), sin: (0..n / 2).map(|k| angle(k).sin()).collect() }
    }

    /// In place; `re` and `im` hold `n` values. The inverse divides by `n`.
    fn line(&self, re: &mut [f64], im: &mut [f64], inverse: bool) {
        let n = self.n;
        let mut j = 0;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { -1.0 } else { 1.0 };
        let mut len = 2;
        while len <= n {
            let (half, step) = (len >> 1, n / len);
            for k in 0..half {
                let (cr, ci) = (self.cos[k * step], sign * self.sin[k * step]);
                for a in (k..n).step_by(len) {
                    let b = a + half;
                    let (xr, xi) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
            }
            len <<= 1;
        }
        if inverse {
            for v in re.iter_mut().chain(im.iter_mut()) {
                *v /= n as f64;
            }
        }
    }

    /// `n` x `n`, row by row. Rows from `rows` on must be all zero and are skipped.
    pub fn square(&self, re: &mut [f64], im: &mut [f64], inverse: bool, rows: usize) {
        let n = self.n;
        for (r, i) in re.chunks_mut(n).zip(im.chunks_mut(n)).take(rows) {
            self.line(r, i, inverse);
        }
        // The columns, several at a time: each is copied into a row of its own, transformed there and
        // copied back. One column alone reads a whole cache line for one value, over and over.
        let wide = COLUMNS.min(n);
        let (mut cr, mut ci) = (vec![0.0; n * wide], vec![0.0; n * wide]);
        for x0 in (0..n).step_by(wide) {
            for y in 0..n {
                let at = y * n + x0;
                for (c, (&r, &i)) in re[at..at + wide].iter().zip(&im[at..at + wide]).enumerate() {
                    (cr[c * n + y], ci[c * n + y]) = (r, i);
                }
            }
            for (r, i) in cr.chunks_mut(n).zip(ci.chunks_mut(n)) {
                self.line(r, i, inverse);
            }
            for y in 0..n {
                let at = y * n + x0;
                for (c, (r, i)) in re[at..at + wide].iter_mut().zip(&mut im[at..at + wide]).enumerate() {
                    (*r, *i) = (cr[c * n + y], ci[c * n + y]);
                }
            }
        }
    }
}
