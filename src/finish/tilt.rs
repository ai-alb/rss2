//! How far the stitched picture is tilted, from its ink: text lines, ruled lines and frames pile up in
//! few rows and columns when the angle is right. Score = squared differences of neighbouring line sums
//! (Postl; Leptonica `pixFindSkew` uses the same).

use super::{ink, inner};

/// Largest tilt looked for, degrees.
const RANGE: f64 = 10.0;
const COARSE: f64 = 0.2;
const FINE: f64 = 0.02;
/// Fewest ink pixels that can give an angle.
const MIN_INK: usize = 400;
/// The best angle must beat the median angle by this factor, else the picture has no clear lines.
const CLEAR: f64 = 1.25;
/// Most ink pixels used; more are thinned evenly.
const MAX_INK: usize = 250_000;

fn score(points: &[(f32, f32)], degrees: f64, bins: &mut [u32], half: f32) -> f64 {
    let (s, c) = degrees.to_radians().sin_cos();
    let (s, c) = (s as f32, c as f32);
    let n = bins.len() / 2;
    bins.fill(0);
    let (rows, cols) = bins.split_at_mut(n);
    let last = n - 2;
    for &(x, y) in points {
        // shared between the two nearest lines, so the score has no steps at whole pixels
        for (v, line) in [(y * c - x * s + half, &mut *rows), (x * c + y * s + half, &mut *cols)] {
            let v = v.max(0.0);
            let i = (v as usize).min(last);
            let t = ((v - i as f32) * 16.0) as u32;
            line[i] += 16 - t.min(16);
            line[i + 1] += t.min(16);
        }
    }
    let diff = |line: &[u32]| {
        line.windows(2)
            .map(|p| {
                let d = f64::from(p[1]) - f64::from(p[0]);
                d * d
            })
            .sum::<f64>()
    };
    diff(rows) + diff(cols)
}

/// Degrees (clockwise) the lines of the picture are tilted, or None when it has no clear lines.
/// `luma` and `cover` are `w` x `h`; `cover` is true where a scan lies.
pub fn find(luma: &[u8], cover: &[bool], w: usize, h: usize) -> Option<f64> {
    if w < 64 || h < 64 {
        return None;
    }
    let margin = (w.max(h) / 100).max(2);
    let safe = inner(cover, w, h, margin);
    let dark = ink(luma, &safe);
    let count = dark.iter().filter(|&&d| d).count();
    if count < MIN_INK {
        return None;
    }
    let every = count.div_ceil(MAX_INK);
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let points: Vec<(f32, f32)> = dark
        .iter()
        .enumerate()
        .filter(|&(_, &d)| d)
        .step_by(every)
        .map(|(k, _)| ((k % w) as f32 - cx, (k / w) as f32 - cy))
        .collect();
    let half = (cx.hypot(cy)).ceil() + 2.0;
    let len = (half as usize * 2 + 3) * 2;
    // Every angle is scored on its own, on all cores. The scores are the same numbers as one after the
    // other, and the picks below go through them in the same order, so the answer does not change.
    let scores = |angles: &[f64]| crate::par::map(angles.len(), |k| score(&points, angles[k], &mut vec![0u32; len], half));
    let steps = (RANGE / COARSE).round() as i32;
    let coarse: Vec<f64> = (-steps..=steps).map(|i| f64::from(i) * COARSE).collect();
    let mut all = scores(coarse.as_slice());
    let mut best = (0.0f64, f64::MIN);
    for (&a, &v) in coarse.iter().zip(&all) {
        if v > best.1 {
            best = (a, v);
        }
    }
    all.sort_by(f64::total_cmp);
    let median = all[all.len() / 2];
    let centre = best.0;
    let steps = (COARSE * 1.5 / FINE).round() as i32;
    let fine: Vec<f64> = (-steps..=steps).map(|i| centre + f64::from(i) * FINE).collect();
    for (&a, &v) in fine.iter().zip(&scores(fine.as_slice())) {
        if v > best.1 {
            best = (a, v);
        }
    }
    // the edge of the range is not a peak
    if best.1 < median * CLEAR || best.0.abs() > RANGE - COARSE / 2.0 {
        return None;
    }
    Some(best.0)
}
