//! Measures the seam: offsets of many blocks, then the outlier filter (html `pxMeasure` 4236,
//! `pxMatchCpu` 4245, `pxSummary` 4280). Blocks and windows are made on threads; they are matched on the
//! graphics card (`gpu.rs`) when there is one, else by `block.rs` on the same threads.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use super::block::{self, Block, Grey, Match};
use super::gpu::{Matcher, BATCH};
use super::{Stop, PX};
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

/// Windows kept between the trials of one piece's reshape: they come from the earlier scans and the pose,
/// which the reshape leaves alone. Dropped when the search radius changes. Processor matching only.
#[derive(Default)]
pub struct Windows(Mutex<(i64, HashMap<(i64, i64), Arc<Vec<f64>>>)>);

impl Windows {
    fn get(&self, at: (i64, i64), r: i64, make: impl FnOnce() -> Vec<f64>) -> Arc<Vec<f64>> {
        if let Ok(mut kept) = self.0.lock() {
            if kept.0 != r {
                *kept = (r, HashMap::new());
            }
            if let Some(win) = kept.1.get(&at) {
                return Arc::clone(win);
            }
        }
        // made outside the lock: the other threads go on meanwhile
        let win = Arc::new(make());
        if let Ok(mut kept) = self.0.lock() {
            kept.1.insert(at, Arc::clone(&win));
        }
        win
    }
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
    scans: &HashMap<u32, Arc<Grey>>,
    t: i64,
    reach: i64,
    card: Option<&Matcher>,
    keep_windows: Option<&Windows>,
    cancel: &AtomicBool,
) -> Result<Seam, Stop> {
    let start = Instant::now();
    let seam = measure_inner(b, anchors, scans, t, reach, card, keep_windows, cancel);
    crate::diag::add(crate::diag::Slot::Measure, start.elapsed());
    seam
}

fn measure_inner(
    b: &Piece,
    anchors: &[Piece],
    scans: &HashMap<u32, Arc<Grey>>,
    t: i64,
    reach: i64,
    card: Option<&Matcher>,
    keep_windows: Option<&Windows>,
    cancel: &AtomicBool,
) -> Result<Seam, Stop> {
    let blocks = block::blocks(b, anchors, t);
    let (Some(sb), Some(sa)) = (scans.get(&b.id), anchors.iter().map(|a| scans.get(&a.id).cloned()).collect::<Option<Vec<_>>>()) else {
        return summary(Vec::new(), cancel);
    };
    let r = if reach > 0 && reach < PX.r { reach.max(6) } else { PX.r };
    let (tt, rr) = (t as usize, r as usize);
    let s = tt + 2 * rr;
    // blocks with something to match: grey variance above 100, then thinned evenly. Only the variance is
    // kept here; the templates are made for the picked blocks.
    let began = Instant::now();
    let busy = on_threads(blocks.len(), cancel, |i| block::variance(sb, blocks[i].x, blocks[i].y, tt) > 100.0)?;
    crate::diag::add(crate::diag::Slot::Variance, began.elapsed());
    let textured: Vec<Block> = blocks.into_iter().zip(busy).filter_map(|(blk, busy)| busy.then_some(blk)).collect();
    let keep = (textured.len() as f64 / PX.max_blocks as f64).max(1.0);
    let mut picked: Vec<Block> = Vec::new();
    let mut n = 0.0;
    while (n as usize) < textured.len() {
        picked.push(textured[n as usize]);
        n += keep;
    }
    // block and window of pick `i`, the same for both matchers
    let pair = |i: usize| {
        let blk = picked[i];
        (block::template(sb, blk.x, blk.y, tt), block::window(&sa[blk.anchor], &blk, r, s))
    };
    let hit = |i: usize, m: Match| {
        let (blk, half) = (picked[i], t as f64 / 2.0);
        Hit { x: blk.x as f64 + half, y: blk.y as f64 + half, dx: m.dx, dy: m.dy, w: m.score * m.score }
    };
    if let Some(card) = card.filter(|c| c.usable() && !c.match_slow.get()) {
        match on_card(card, picked.len(), tt, rr, cancel, &pair) {
            Ok(found) => {
                let hits: Vec<Hit> = found.into_iter().enumerate().filter_map(|(i, m)| m.map(|m| hit(i, m))).collect();
                // html: no check point at all in a seam with many candidates is looked at again on the processor
                if !hits.is_empty() || picked.len() < 12 {
                    return summary(hits, cancel);
                }
            }
            Err(Failure::Cancelled) => return Err(Stop),
            Err(Failure::Slower) => {}
            Err(Failure::Card(why)) => *card.failed.borrow_mut() = Some(why),
        }
    }
    let began = Instant::now();
    let found = on_threads(picked.len(), cancel, |i| {
        let blk = picked[i];
        let cutting = Instant::now();
        let tpl = block::template(sb, blk.x, blk.y, tt);
        let cut = || block::window(&sa[blk.anchor], &blk, r, s);
        let win = match keep_windows {
            Some(kept) => kept.get((blk.x, blk.y), r, cut),
            None => Arc::new(cut()),
        };
        crate::diag::add(crate::diag::Slot::Cut, cutting.elapsed());
        let correlating = Instant::now();
        let found = block::match_block(&tpl, &win, tt, rr);
        crate::diag::add(crate::diag::Slot::Correlate, correlating.elapsed());
        found.map(|m| hit(i, m))
    })?;
    crate::diag::add(crate::diag::Slot::Match, began.elapsed());
    summary(found.into_iter().flatten().collect(), cancel)
}

enum Failure {
    Cancelled,
    Card(String),
    /// The processor is faster at this than the card.
    Slower,
}

/// All picks on the card, batch by batch. The first blocks of a run are matched on the processor too;
/// a card that disagrees is not used (html self-test, 0.03 px). The first full batch is also timed on
/// both: how fast a card is differs a lot from PC to PC, and the processor gives the reference result.
fn on_card(
    card: &Matcher,
    count: usize,
    t: usize,
    r: usize,
    cancel: &AtomicBool,
    pair: &(dyn Fn(usize) -> (Vec<f64>, Vec<f64>) + Sync),
) -> Result<Vec<Option<Match>>, Failure> {
    let mut found = Vec::with_capacity(count);
    for first in (0..count).step_by(BATCH) {
        let made = Instant::now();
        let pairs = on_threads(BATCH.min(count - first), cancel, |i| pair(first + i)).map_err(|_| Failure::Cancelled)?;
        crate::diag::add(crate::diag::Slot::Windows, made.elapsed());
        let ran = Instant::now();
        let out = card.run(&pairs, t, r).map_err(Failure::Card)?;
        crate::diag::add(crate::diag::Slot::Card, ran.elapsed());
        if !card.trusted.get() {
            let mut compared = false;
            for ((tpl, win), got) in pairs.iter().zip(&out).take(6) {
                match (block::match_block(tpl, win, t, r), got) {
                    (None, None) => {}
                    (Some(a), Some(b)) if (a.dx - b.dx).abs() <= 0.03 && (a.dy - b.dy).abs() <= 0.03 => compared = true,
                    _ => return Err(Failure::Card("its block matching differs from the processor's".to_string())),
                }
            }
            card.trusted.set(compared);
        }
        if !card.match_timed.get() && pairs.len() == BATCH {
            // timed on a second submit, so that first-use set-up on the card does not count
            let began = Instant::now();
            card.run(&pairs, t, r).map_err(Failure::Card)?;
            let on_gpu = began.elapsed();
            let began = Instant::now();
            on_threads(pairs.len(), cancel, |i| block::match_block(&pairs[i].0, &pairs[i].1, t, r)).map_err(|_| Failure::Cancelled)?;
            let on_cpu = began.elapsed();
            card.match_timed.set(true);
            card.match_slow.set(on_cpu < on_gpu);
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            crate::diag::note(format!(
                "Seam matching, {BATCH} blocks: card {:.0} ms, processor {:.0} ms, using the {}",
                ms(on_gpu),
                ms(on_cpu),
                if on_cpu < on_gpu { "processor" } else { "card" }
            ));
            if on_cpu < on_gpu {
                return Err(Failure::Slower);
            }
        }
        card.batches.set(card.batches.get() + 1);
        found.extend(out);
    }
    Ok(found)
}

/// `work(0..count)` on all cores but one, results in index order.
fn on_threads<T: Send>(count: usize, cancel: &AtomicBool, work: impl Fn(usize) -> T + Sync) -> Result<Vec<T>, Stop> {
    let next = AtomicUsize::new(0);
    let found: Mutex<Vec<(usize, T)>> = Mutex::new(Vec::new());
    let threads = thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1)).clamp(1, 12);
    thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| {
                let mut mine = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= count || cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    mine.push((i, work(i)));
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
    let mut found = found.into_inner().unwrap_or_default();
    found.sort_by_key(|&(i, _)| i);
    Ok(found.into_iter().map(|(_, v)| v).collect())
}

/// Drops blocks that disagree with their neighbours (repeated letters, creases), then the statistics.
fn summary(out: Vec<Hit>, cancel: &AtomicBool) -> Result<Seam, Stop> {
    let began = Instant::now();
    let seam = filtered(out, cancel);
    crate::diag::add(crate::diag::Slot::Summary, began.elapsed());
    seam
}

fn filtered(out: Vec<Hit>, cancel: &AtomicBool) -> Result<Seam, Stop> {
    const K: usize = 16;
    // each block looks for its nearest others: on all cores
    let agrees = on_threads(out.len(), cancel, |i| {
        let m = &out[i];
        // Squared distances: block centres are whole numbers of pixels, so these are exact and order
        // the blocks as the distances do, ties included. The 16 nearest other blocks, ties to the earlier
        // one; only which 16 matter, not their order, so no full sort.
        let mut near: Vec<(f64, usize)> = out
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .map(|(j, o)| {
                let (u, v) = (o.x - m.x, o.y - m.y);
                (u * u + v * v, j)
            })
            .collect();
        let c = near.len().min(K);
        if c < 3 {
            return true;
        }
        if near.len() > K {
            near.select_nth_unstable_by(K - 1, |p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
        }
        let ox: Vec<f64> = near[..c].iter().map(|&(_, j)| out[j].dx).collect();
        let oy: Vec<f64> = near[..c].iter().map(|&(_, j)| out[j].dy).collect();
        (m.dx - median(&ox)).hypot(m.dy - median(&oy)) < 2.5
    })?;
    let good: Vec<Hit> = out.iter().zip(agrees).filter_map(|(m, agrees)| agrees.then_some(*m)).collect();
    let mut e: Vec<f64> = good.iter().map(|m| m.dx.hypot(m.dy)).collect();
    e.sort_by(f64::total_cmp);
    let (med, p90) = if e.is_empty() { (0.0, 0.0) } else { (e[e.len() >> 1], e[(e.len() as f64 * 0.9) as usize]) };
    Ok(Seam { n: good.len(), m: good, med, p90 })
}
