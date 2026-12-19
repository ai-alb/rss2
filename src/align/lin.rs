//! A small dense solver (html `solveLin` 3480).

/// Solves `h x = b` in place by Gauss elimination with partial pivoting. `h` is `n` x `n`, row by
/// row. The answer is left in `b`. `false` when a pivot is below 1e-12 (no answer).
pub fn solve_lin(h: &mut [f64], b: &mut [f64], n: usize) -> bool {
    for c in 0..n {
        let (mut pivot, mut best) = (c, h[c * n + c].abs());
        for r in c + 1..n {
            let v = h[r * n + c].abs();
            if v > best {
                best = v;
                pivot = r;
            }
        }
        if !(best >= 1e-12) {
            return false;
        }
        if pivot != c {
            for k in 0..n {
                h.swap(c * n + k, pivot * n + k);
            }
            b.swap(c, pivot);
        }
        for r in c + 1..n {
            let factor = h[r * n + c] / h[c * n + c];
            if factor == 0.0 {
                continue;
            }
            for k in c..n {
                let t = h[c * n + k];
                h[r * n + k] -= factor * t;
            }
            let t = b[c];
            b[r] -= factor * t;
        }
    }
    for r in (0..n).rev() {
        let mut t = b[r];
        for k in r + 1..n {
            t -= h[r * n + k] * b[k];
        }
        b[r] = t / h[r * n + r];
    }
    true
}
