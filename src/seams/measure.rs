//! Measures the seam: offsets of many blocks, then the outlier filter (html `pxMeasure` 4236,
//! `pxMatchCpu` 4245, `pxSummary` 4280). CPU only: the matcher of `block.rs` on threads.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use super::block::{self, Block};
use super::{Stop, PX};
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// One check point: block centre in the later scan's pixels, offset found, weight.
#[derive(Clone, Copy)]
pub struct Hit {
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    pub w: f64,
}

/// What a seam measures like.
pub struct Seam {
    pub m: Vec<Hit>,
    pub n: usize,
    /// Median and 90th percentile of the offsets, px.
    pub med: f64,
    pub p90: f64,
}

/// Median as the html `pxMed`: the upper middle value.
pub fn median(a: &[f64]) -> f64 {
    let mut s = a.to_vec();
    s.sort_by(f64::total_cmp);
    s.get(s.len() >> 1).copied().unwrap_or(0.0)
}

/// Measures `b` against `anchors`. `t` = block size, `reach` = search radius (0 = the full `PX.r`; else
/// at least 6): which blocks are used is decided with the full radius.
pub fn measure(
    b: &Piece,
    anchors: &[Piece],
    scans: &HashMap<u32, Arc<Scan>>,
    t: i64,
    reach: i64,
    cancel: &AtomicBool,
) -> Result<Seam, Stop> {
    let blocks = block::blocks(b, anchors, t);
        let (Some(sb), Some(sa)) = (scans.get(&b.id), anchors.iter().map(|a| scans.get(&a.id).cloned()).collect::<Option<Vec<_>>>()) else {
        return Ok(summary(Vec::new()));
    };
    let r = if reach > 0 && reach < PX.r { reach.max(6) } else { PX.r };
    let (tt, rr) = (t as usize, r as usize);
    let s = tt + 2 * rr;
    // blocks with something to match: grey variance above 100, then thinned evenly
    let mut textured: Vec<(Block, Vec<f64>)> = Vec::new();
    for blk in blocks {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop);
        }
        let tpl = block::template(sb, blk.x, blk.y, tt);
        let n = tpl.len() as f64;
        let (sum, sq) = tpl.iter().fold((0.0, 0.0), |(a, q), v| (a + v, q + v * v));
        if sq / n - (sum / n) * (sum / n) > 100.0 {
            textured.push((blk, tpl));
        }
    }
    let keep = (textured.len() as f64 / PX.max_blocks as f64).max(1.0);
    let mut picked: Vec<(Block, Vec<f64>)> = Vec::new();
    let mut n = 0.0;
    let mut all = textured.into_iter().map(Some).collect::<Vec<_>>();
    while (n as usize) < all.len() {
        if let Some(item) = all[n as usize].take() {
            picked.push(item);
        }
        n += keep;
    }
    let next = AtomicUsize::new(0);
    let found: Mutex<Vec<(usize, Hit)>> = Mutex::new(Vec::new());
    let threads = thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1)).clamp(1, 12);
    thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| {
                let mut mine = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= picked.len() || cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let (blk, tpl) = &picked[i];
                    let win = block::window(&sa[blk.anchor], blk, r, s);
                    if let Some(m) = block::match_block(tpl, &win, tt, rr) {
                        let half = t as f64 / 2.0;
                        mine.push((i, Hit { x: blk.x as f64 + half, y: blk.y as f64 + half, dx: m.dx, dy: m.dy, w: m.score * m.score }));
                    }
                }
                if let Ok(mut sink) = found.lock() {
                    sink.append(&mut mine);
                }
            });
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop);
    }
    let mut hits = found.into_inner().unwrap_or_default();
    hits.sort_by_key(|&(i, _)| i);
    Ok(summary(hits.into_iter().map(|(_, h)| h).collect()))
}

/// Drops blocks that disagree with their neighbours (repeated letters, creases), then the statistics.
fn summary(out: Vec<Hit>) -> Seam {
    const K: usize = 16;
    let mut good = Vec::new();
    for (i, m) in out.iter().enumerate() {
        // the 16 nearest other blocks, ties to the earlier one
        let mut near: Vec<(f64, usize)> =
            out.iter().enumerate().filter(|&(j, _)| j != i).map(|(j, o)| ((o.x - m.x).hypot(o.y - m.y), j)).collect();
        near.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
        let c = near.len().min(K);
        if c < 3 {
            good.push(*m);
            continue;
        }
        let ox: Vec<f64> = near[..c].iter().map(|&(_, j)| out[j].dx).collect();
        let oy: Vec<f64> = near[..c].iter().map(|&(_, j)| out[j].dy).collect();
        if (m.dx - median(&ox)).hypot(m.dy - median(&oy)) < 2.5 {
            good.push(*m);
        }
    }
    let mut e: Vec<f64> = good.iter().map(|m| m.dx.hypot(m.dy)).collect();
    e.sort_by(f64::total_cmp);
    let (med, p90) = if e.is_empty() { (0.0, 0.0) } else { (e[e.len() >> 1], e[(e.len() as f64 * 0.9) as usize]) };
    Seam { n: good.len(), m: good, med, p90 }
}
