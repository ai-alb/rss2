//! Do the ink lines run across or down, and which half is inkier (html `afOrient`, 2874-2898).

pub struct Orient {
    pub vertical: bool,
    pub ambiguous: bool,
    /// Ink balance top against bottom, for 0 degrees. Positive: keep, negative: turn 180.
    pub eh: f64,
    /// The same left against right, for 90 degrees.
    pub ev: f64,
    /// Vote from the letter shapes (`lines.rs`) for the same turn as `eh` / `ev`. 0.0: no clear signal.
    pub text: f64,
}

/// Energy of a profile after removing its 9-sample local average, relative to its mean.
fn high_pass(p: &[f64]) -> f64 {
    let n = p.len();
    let mean = p.iter().sum::<f64>() / n.max(1) as f64;
    if mean <= 0.0 {
        return 0.0;
    }
    let energy: f64 = (0..n)
        .map(|i| {
            let near = &p[i.saturating_sub(4)..n.min(i + 5)];
            let local = near.iter().sum::<f64>() / near.len() as f64;
            ((p[i] - local) / mean).powi(2)
        })
        .sum();
    energy / n as f64
}

/// Long rules (frames, table lines) would swamp the variance: replaces them by the median,
/// then clamps spikes at the 95th percentile.
fn without_rules(p: &[f64], counts: &[usize], across: usize) -> Vec<f64> {
    if p.is_empty() {
        return Vec::new();
    }
    let mut sorted = p.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[p.len() / 2];
    let mut out: Vec<f64> = p.iter().zip(counts).map(|(&v, &c)| if c * 2 > across { median } else { v }).collect();
    sorted.clone_from(&out);
    sorted.sort_by(f64::total_cmp);
    let cap = sorted[sorted.len() * 95 / 100];
    out.iter_mut().for_each(|v| *v = v.min(cap));
    out
}

/// `luma` holds `w` x `h` grey values.
pub fn orient(luma: &[u8], w: usize, h: usize) -> Orient {
    let (mut rows, mut cols) = (vec![0.0; h], vec![0.0; w]);
    let (mut row_ink, mut col_ink) = (vec![0; h], vec![0; w]);
    let (mut total, mut top, mut left) = (0.0, 0.0, 0.0);
    for (y, line) in luma.chunks(w.max(1)).take(h).enumerate() {
        for (x, &l) in line.iter().enumerate() {
            // darkness above a small noise floor
            let dark = 230 - i32::from(l);
            if dark <= 0 {
                continue;
            }
            let dark = f64::from(dark);
            rows[y] += dark;
            cols[x] += dark;
            row_ink[y] += 1;
            col_ink[x] += 1;
            total += dark;
            if y * 2 < h {
                top += dark;
            }
            if x * 2 < w {
                left += dark;
            }
        }
    }
    let er = high_pass(&without_rules(&rows, &row_ink, w));
    let ec = high_pass(&without_rules(&cols, &col_ink, h));
    let ratio = ec / er.max(1e-9);
    let balance = |half: f64| if total > 0.0 { (total - 2.0 * half) / total } else { 0.0 };
    Orient { vertical: ratio > 1.25, ambiguous: (0.8..=1.25).contains(&ratio), eh: balance(top), ev: balance(left), text: 0.0 }
}
