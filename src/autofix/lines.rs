//! Which way up from the letters (design D38): lowercase text has more ink above the x-height band
//! (ascenders b d f h k l t) than below the baseline (descenders g j p q y). Read from the row
//! profile of each text line in the 2048 px preview. Only a vote beside the old cues.

/// Darkness above this paper level counts as ink, as in `orient.rs`.
const PAPER: i32 = 230;
/// A row is part of a text line when its ink passes this share of the 90th percentile row.
const ROW_SHARE: f64 = 0.12;
/// Shortest text line in rows.
const MIN_RUN: usize = 4;
/// Rows of a line at or above this share of its peak form the x-height band.
const CORE_SHARE: f64 = 0.55;
/// Page scores inside this stay silent (capitals, digits, blank pages). Synthetic pages: wrong-sign
/// pages reached 0.0074, right-sign lowercase pages started at 0.021.
const SILENT: f64 = 0.01;
/// A score of 0.03 counts as much as the heading cue (0.35).
const GAIN: f64 = 0.35 / 0.03;
/// Page ink (mean darkness) at which the vote has full weight: a stamp page weighs less.
const FULL_INK: f64 = 0.03;
/// Most one page may add to a turn's score.
const CAP: f64 = 0.4;

pub struct Asym {
    /// (ink above the x-height bands - ink below) / all ink. Positive: upright as given.
    pub score: f64,
    /// Mean darkness of the page, 0 to 1.
    pub ink: f64,
}

/// `luma` holds `w` x `h` grey values, text lines running across.
pub fn asymmetry(luma: &[u8], w: usize, h: usize) -> Asym {
    let mut rows = vec![0.0f64; h];
    let mut all = 0.0;
    for (y, line) in luma.chunks(w.max(1)).take(h).enumerate() {
        let mut count = 0;
        let mut sum = 0.0;
        for &l in line {
            let dark = PAPER - i32::from(l);
            if dark > 0 {
                count += 1;
                sum += f64::from(dark);
            }
        }
        all += sum;
        // a frame or table rule is no text
        if count * 2 <= w {
            rows[y] = sum;
        }
    }
    let area = (w * h).max(1) as f64;
    let ink = all / area / f64::from(PAPER);
    let total: f64 = rows.iter().sum();
    if total <= 0.0 || h < MIN_RUN {
        return Asym { score: 0.0, ink };
    }
    let mut sorted = rows.clone();
    sorted.sort_by(f64::total_cmp);
    let limit = sorted[h * 9 / 10] * ROW_SHARE;
    let (mut above, mut below) = (0.0, 0.0);
    let mut floor = 0; // first row the next line may use
    let mut y = 0;
    while y < h {
        if rows[y] <= limit {
            y += 1;
            continue;
        }
        let start = y;
        while y < h && rows[y] > limit {
            y += 1;
        }
        let run = y - start;
        if run < MIN_RUN {
            continue;
        }
        // widen by half the run each side, never into the line before
        let (from, to) = ((start.saturating_sub(run / 2)).max(floor), (y + run / 2).min(h));
        if from >= to {
            continue;
        }
        floor = to;
        let peak = rows[from..to].iter().copied().fold(0.0, f64::max);
        let band = |r: &&usize| rows[**r] >= peak * CORE_SHARE;
        let inside: Vec<usize> = (from..to).collect();
        let (Some(&c0), Some(&c1)) = (inside.iter().find(band), inside.iter().rev().find(band)) else {
            continue;
        };
        above += rows[from..c0].iter().sum::<f64>();
        below += rows[c1 + 1..to].iter().sum::<f64>();
    }
    Asym { score: (above - below) / total, ink }
}

/// `luma` turned 90 degrees clockwise: columns become rows (for pages whose lines run down).
fn clockwise(luma: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h);
    for y in 0..w {
        for x in 0..h {
            out.push(luma[(h - 1 - x) * w + y]);
        }
    }
    out
}

/// The vote for turn 0 (or 90 when `vertical`), signed: positive keeps, negative turns 180.
/// 0.0 when the page has no clear lowercase signal. `luma` holds `w` x `h` grey values.
pub fn vote(luma: &[u8], w: usize, h: usize, vertical: bool) -> f64 {
    let a = if vertical { asymmetry(&clockwise(luma, w, h), h, w) } else { asymmetry(luma, w, h) };
    if a.score.abs() < SILENT {
        return 0.0;
    }
    (GAIN * a.score * (a.ink / FULL_INK).min(1.0)).clamp(-CAP, CAP)
}
