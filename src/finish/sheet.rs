//! The edges of the paper on a bed as white as the paper (design D24): a thin line, faint or a dark
//! shadow, along a side of a scan. What lies on the line or beyond it is not paper, so the borders are
//! measured up to it. Lines may be slightly tilted. Only measures: no scan pixel is changed.

/// Share of the side's depth, from the border inwards, searched for a line.
const BAND: f64 = 0.08;
/// Largest tilt of a line against the side, degrees.
const TILT: f64 = 1.5;
/// Share of the side's length a line must run along.
const COVER: f64 = 0.45;
/// A pixel this much darker than the paper, and than both neighbours 3 away, lies on a line.
const STEP: i32 = 5;
/// Lines darker than this are trusted only very near the border: further in they may be a drawn frame.
const FAINT: f64 = 180.0;
/// That distance, as a share of the side's depth.
const NEAR: f64 = 0.015;
/// A second line this close inside the outermost one belongs to the same edge (share of depth).
const PAIR: f64 = 0.012;
/// Pixels cut inside the line.
const PAD: f64 = 3.0;

#[derive(Clone, Copy)]
struct Line {
    /// Depth from the border at the middle of the side.
    at: f64,
    /// Depth gained per pixel along the side.
    slope: f64,
}

/// The paper edges of one picture, per side: left, top, right, bottom.
pub struct Edges {
    lines: [Option<Line>; 4],
    w: f64,
    h: f64,
}

impl Edges {
    /// True when the picture point lies on an edge line or beyond it.
    pub fn outside(&self, x: f64, y: f64) -> bool {
        let sides = [(x, y, self.h), (y, x, self.w), (self.w - 1.0 - x, y, self.h), (self.h - 1.0 - y, x, self.w)];
        self.lines.iter().zip(sides).any(|(line, (depth, along, length))| line.is_some_and(|l| depth <= l.at + l.slope * (along - length / 2.0) + PAD))
    }
}

/// The best line of one side. `at(d, a)`: grey at depth `d` from the border, `a` along the side.
fn side(at: &dyn Fn(usize, usize) -> u8, dim: usize, length: usize) -> Option<Line> {
    let band = ((dim as f64 * BAND) as usize).min(dim / 2);
    if band < 8 || length < 64 {
        return None;
    }
    let mut hist = [0usize; 256];
    for a in 0..length {
        for d in 0..band {
            hist[usize::from(at(d, a))] += 1;
        }
    }
    let (mut paper, mut seen) = (255usize, 0);
    for (v, &count) in hist.iter().enumerate() {
        seen += count;
        if seen * 2 >= length * band {
            paper = v;
            break;
        }
    }
    let paper = paper as i32;
    // the dots that may lie on a line, row by row along the side
    let mut dots = Vec::new();
    for a in 0..length {
        for d in 0..band {
            let v = i32::from(at(d, a));
            if v > paper - STEP {
                continue;
            }
            // outside the picture counts as paper, so a line on the very border is found too
            let before = if d >= 3 { i32::from(at(d - 3, a)) } else { paper };
            let after = if d + 3 < dim { i32::from(at(d + 3, a)) } else { paper };
            if before.min(paper) - v >= 3 && after.min(paper) - v >= 3 {
                dots.push((a, d, v));
            }
        }
    }
    let need = (length as f64 * COVER) as usize;
    if dots.len() < need {
        return None;
    }
    let half = length as f64 / 2.0;
    let step = 1.5 / length as f64;
    let most = TILT.to_radians().tan();
    let steps = (most / step).ceil() as i32;
    let spread = (most * half).ceil() as usize + 2;
    let bins = band + spread * 2;
    // per depth at the middle of the side: rows covered, grey sum, slope
    let mut best = vec![(0usize, 0.0f64, 0.0f64); bins];
    let mut count = vec![0usize; bins];
    let mut grey = vec![0u64; bins];
    let mut last = vec![usize::MAX; bins];
    for i in -steps..=steps {
        let slope = f64::from(i) * step;
        count.fill(0);
        grey.fill(0);
        last.fill(usize::MAX);
        for &(a, d, v) in &dots {
            let c = (d as f64 - slope * (a as f64 - half) + spread as f64).round() as usize;
            // two pixels either way, for lines that are a little wavy
            for b in c.saturating_sub(1)..(c + 2).min(bins) {
                if last[b] != a {
                    last[b] = a;
                    count[b] += 1;
                    grey[b] += v as u64;
                }
            }
        }
        for b in 0..bins {
            if count[b] > best[b].0 {
                best[b] = (count[b], grey[b] as f64 / count[b] as f64, slope);
            }
        }
    }
    let near = dim as f64 * NEAR;
    let found: Vec<(f64, f64, usize)> = (0..bins)
        .filter_map(|b| {
            let (n, mean, slope) = best[b];
            let depth = b as f64 - spread as f64;
            (n >= need && depth > -2.0 && (mean >= FAINT || depth <= near)).then_some((depth, slope, n))
        })
        .collect();
    let outer = found.first()?.0;
    // the strongest line of the innermost group that belongs to the outermost one
    let reach = outer + (dim as f64 * PAIR).max(8.0);
    let inner = found.iter().filter(|f| f.0 <= reach).map(|f| f.0).fold(outer, f64::max);
    let pick = found.iter().filter(|f| f.0 <= inner && f.0 >= inner - 3.0).max_by_key(|f| f.2)?;
    Some(Line { at: pick.0.max(inner - 1.0), slope: pick.1 })
}

/// The paper edges of a `w` x `h` grey picture.
pub fn find(luma: &[u8], w: usize, h: usize) -> Edges {
    let mut lines = [None; 4];
    if w > 0 && h > 0 && luma.len() >= w * h {
        lines = [
            side(&|d, a| luma[a * w + d], w, h),
            side(&|d, a| luma[d * w + a], h, w),
            side(&|d, a| luma[a * w + w - 1 - d], w, h),
            side(&|d, a| luma[(h - 1 - d) * w + a], h, w),
        ];
    }
    Edges { lines, w: w as f64, h: h as f64 }
}
