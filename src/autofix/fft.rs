//! Radix-2 FFT for the match maps (html `afFft`, `afFft2`, 3000-3020).

use std::f64::consts::TAU;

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
        let (mut cr, mut ci) = (vec![0.0; n], vec![0.0; n]);
        for x in 0..n {
            for y in 0..n {
                (cr[y], ci[y]) = (re[y * n + x], im[y * n + x]);
            }
            self.line(&mut cr, &mut ci, inverse);
            for y in 0..n {
                (re[y * n + x], im[y * n + x]) = (cr[y], ci[y]);
            }
        }
    }
}
