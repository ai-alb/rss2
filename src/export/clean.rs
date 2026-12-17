//! Clean scan noise (html `cleanScan` 2262-2324): paper becomes pure white, greys stay a grey ramp,
//! colours are kept by an adaptive palette. The result is a palette PNG, much smaller than RGB.
//!
//! 1. 15-bit histogram of the whole picture. 2. Paper colour = the lightest well-populated near-neutral
//! colour; each channel is scaled so the paper becomes 255. 3. Palette = white + a grey ramp (thin dark
//! lines stay dark, also over fills) + median cut colours for the rest. 4. Every histogram bin is mapped
//! once to its nearest palette entry.

use std::sync::atomic::{AtomicBool, Ordering};

use super::compose::Stop;

const BINS: usize = 32768;
/// Weights of R, G, B in the median cut and in the nearest colour search.
const CUT_WEIGHT: [f64; 3] = [3.0, 4.0, 2.0];
const NEAR_WEIGHT: [f64; 3] = [3.0, 4.0, 2.0];

pub struct Palette {
    /// PLTE bytes, 3 per entry.
    pub plte: Vec<u8>,
    lut: Vec<u8>,
}

impl Palette {
    /// The entry for the colour (r, g, b).
    pub fn index(&self, r: u8, g: u8, b: u8) -> u8 {
        self.lut[(usize::from(r >> 3) << 10) | (usize::from(g >> 3) << 5) | usize::from(b >> 3)]
    }

    /// One palette index per pixel of an RGB picture.
    pub fn map(&self, rgb: &[u8]) -> Result<Vec<u8>, String> {
        let mut out: Vec<u8> = Vec::new();
        if out.try_reserve_exact(rgb.len() / 3).is_err() {
            return Err("Not enough memory for this output size. Pick a smaller size.".to_string());
        }
        out.extend(rgb.chunks_exact(3).map(|p| self.index(p[0], p[1], p[2])));
        Ok(out)
    }
}

fn lum(r: f64, g: f64, b: f64) -> f64 {
    (r * 77.0 + g * 150.0 + b * 29.0) / 256.0
}

fn chroma(r: f64, g: f64, b: f64) -> f64 {
    r.max(g).max(b) - r.min(g).min(b)
}

/// One box of the median cut.
struct Cut {
    bins: Vec<usize>,
    axis: usize,
    score: f64,
    range: f64,
}

/// Builds the palette of `n_col` entries (16 to 256) for an RGB picture. `boost` strengthens colours
/// around the same brightness (1 = off).
pub fn build(rgb: &[u8], n_col: usize, boost: f64, cancel: &AtomicBool) -> Result<Palette, Stop> {
    let boost = if boost > 0.0 { boost } else { 1.0 };
    let n_col = n_col.clamp(16, 256);
    let mut cnt = vec![0f64; BINS];
    let mut sr = vec![0f64; BINS];
    let mut sg = vec![0f64; BINS];
    let mut sb = vec![0f64; BINS];
    for chunk in rgb.chunks(3 * 1_000_000) {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        for p in chunk.chunks_exact(3) {
            let k = (usize::from(p[0] >> 3) << 10) | (usize::from(p[1] >> 3) << 5) | usize::from(p[2] >> 3);
            cnt[k] += 1.0;
            sr[k] += f64::from(p[0]);
            sg[k] += f64::from(p[1]);
            sb[k] += f64::from(p[2]);
        }
    }
    // paper colour: the lightest of the near-neutral bins that hold at least a quarter of the biggest one
    let mean = |k: usize| (sr[k] / cnt[k], sg[k] / cnt[k], sb[k] / cnt[k]);
    let mut biggest = 0f64;
    for k in 0..BINS {
        if cnt[k] > 0.0 {
            let (r, g, b) = mean(k);
            if lum(r, g, b) >= 150.0 && chroma(r, g, b) <= 30.0 && cnt[k] > biggest {
                biggest = cnt[k];
            }
        }
    }
    let mut paper = [255f64; 3];
    let mut paper_lum = 0f64;
    for k in 0..BINS {
        if cnt[k] > 0.0 && cnt[k] >= 0.25 * biggest {
            let (r, g, b) = mean(k);
            let l = lum(r, g, b);
            if l >= 150.0 && chroma(r, g, b) <= 30.0 && l > paper_lum {
                paper_lum = l;
                paper = [r, g, b];
            }
        }
    }
    let gain = paper.map(|v| 255.0 / v.max(150.0));

    // adjusted colour of every populated bin
    let mut bins: Vec<usize> = Vec::new();
    let mut adj = vec![0f32; BINS * 3];
    let mut is_paper = vec![false; BINS];
    for k in 0..BINS {
        if cnt[k] <= 0.0 {
            continue;
        }
        let n = cnt[k];
        let r = (sr[k] / n * gain[0]).min(255.0);
        let g = (sg[k] / n * gain[1]).min(255.0);
        let b = (sb[k] / n * gain[2]).min(255.0);
        // the paper test uses the colour before boosting
        is_paper[k] = r.min(g).min(b) >= 240.0;
        let l = lum(r, g, b);
        let boosted = |v: f64| (l + (v - l) * boost).clamp(0.0, 255.0) as f32;
        adj[k * 3] = boosted(r);
        adj[k * 3 + 1] = boosted(g);
        adj[k * 3 + 2] = boosted(b);
        bins.push(k);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop::Cancelled);
    }

    // palette: white, grey ramp, then median cut colours
    let mut pal: Vec<[u8; 3]> = vec![[255, 255, 255]];
    let ramp = if n_col >= 96 { 32 } else { 16 };
    for i in 0..ramp {
        let v = (i as f64 * 248.0 / (ramp as f64 - 1.0)).round() as u8;
        pal.push([v, v, v]);
    }
    let a = |k: usize, c: usize| f64::from(adj[k * 3 + c]);
    let entries: Vec<usize> = bins.iter().copied().filter(|&k| !is_paper[k] && chroma(a(k, 0), a(k, 1), a(k, 2)) >= 10.0).collect();
    let want = n_col.saturating_sub(pal.len());
    // square root: rare shades (dark lines on fills) still get entries
    let weight = |k: usize| cnt[k].sqrt();
    if want > 0 && !entries.is_empty() {
        let cut_of = |bins: Vec<usize>| -> Cut {
            let (mut lo, mut hi, mut sw) = ([255f64; 3], [0f64; 3], 0f64);
            for &k in &bins {
                for c in 0..3 {
                    let v = a(k, c);
                    lo[c] = lo[c].min(v);
                    hi[c] = hi[c].max(v);
                }
                sw += weight(k);
            }
            let (mut axis, mut range) = (0usize, -1f64);
            for c in 0..3 {
                let r = (hi[c] - lo[c]) * CUT_WEIGHT[c];
                if r > range {
                    range = r;
                    axis = c;
                }
            }
            Cut { bins, axis, score: sw * range, range }
        };
        let mut boxes = vec![cut_of(entries)];
        while boxes.len() < want {
            let mut pick: Option<usize> = None;
            let mut best = 0f64;
            for (i, b) in boxes.iter().enumerate() {
                if b.bins.len() > 1 && b.range > 0.0 && b.score > best {
                    best = b.score;
                    pick = Some(i);
                }
            }
            let Some(i) = pick else {
                break;
            };
            let axis = boxes[i].axis;
            let mut sorted = boxes[i].bins.clone();
            sorted.sort_by(|&p, &q| a(p, axis).partial_cmp(&a(q, axis)).unwrap_or(std::cmp::Ordering::Equal));
            let total: f64 = sorted.iter().map(|&k| weight(k)).sum();
            let (mut acc, mut at) = (0f64, 1usize);
            for j in 0..sorted.len() - 1 {
                acc += weight(sorted[j]);
                at = j + 1;
                if acc >= total / 2.0 {
                    break;
                }
            }
            let high = sorted.split_off(at);
            let _ = boxes.splice(i..=i, [cut_of(sorted), cut_of(high)]);
        }
        for b in &boxes {
            let (mut n, mut s) = (0f64, [0f64; 3]);
            for &k in &b.bins {
                n += cnt[k];
                for c in 0..3 {
                    s[c] += a(k, c) * cnt[k];
                }
            }
            pal.push([(s[0] / n).round() as u8, (s[1] / n).round() as u8, (s[2] / n).round() as u8]);
        }
    }

    // every populated bin to its nearest palette entry; paper is entry 0 (white)
    let mut lut = vec![0u8; BINS];
    for &k in &bins {
        if is_paper[k] {
            continue;
        }
        let (r, g, b) = (a(k, 0), a(k, 1), a(k, 2));
        let (mut best, mut at) = (f64::MAX, 0usize);
        for (j, p) in pal.iter().enumerate() {
            let e = NEAR_WEIGHT[0] * (f64::from(p[0]) - r).powi(2) + NEAR_WEIGHT[1] * (f64::from(p[1]) - g).powi(2) + NEAR_WEIGHT[2] * (f64::from(p[2]) - b).powi(2);
            if e < best {
                best = e;
                at = j;
            }
        }
        lut[k] = at as u8;
    }
    let plte = pal.iter().flat_map(|p| p.iter().copied()).collect();
    Ok(Palette { plte, lut })
}
