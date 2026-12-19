//! Pixel-exact seams (html 3779-4509, `pixelSeams` 4430): measure the offset left in many blocks along
//! each overlap, move (and where safe turn) the later scan to remove it, then bend it slightly where
//! that is not enough. Block matching and reshape can run on the graphics card; the rest is CPU.

mod affine;
mod block;
mod field;
pub mod gpu;
mod measure;
mod reshape;
mod rigid;
mod simd;
mod warp;
mod warp_gpu;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use block::Grey;
use measure::Seam;
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// Html `PX` (3784).
pub struct Px {
    /// Block size and search radius, px.
    pub t: i64,
    pub r: i64,
    pub max_blocks: usize,
    pub min_score: f64,
    pub rigid_min_gain: f64,
    /// Reshape rounds go on while the 90th percentile offset is above this, px.
    pub warp_above: f64,
    /// A reshape round that gains less than this stops the rounds, px.
    pub warp_min_gain: f64,
    /// From the second round on, try a correction this many times as strong first.
    pub over_relax: f64,
}

pub const PX: Px =
    Px { t: 96, r: 20, max_blocks: 700, min_score: 0.6, rigid_min_gain: 0.02, warp_above: 0.2, warp_min_gain: 0.03, over_relax: 2.0 };

/// The run was cancelled.
pub struct Stop;

/// Html `better`: not fewer than 70 % of the check points and a smaller offset.
fn better(a: &Seam, b: &Seam) -> bool {
    a.n as f64 >= 0.7 * b.n as f64 && a.med + 0.5 * a.p90 < b.med + 0.5 * b.p90
}

/// How far the later blocks need to search: the offsets found plus 4 px, between 8 and `PX.r`.
fn reach_of(s: &Seam) -> i64 {
    let m = s.m.iter().fold(0.0f64, |m, o| m.max(o.dx.abs()).max(o.dy.abs()));
    PX.r.min(8i64.max(m.ceil() as i64 + 4))
}

/// Html `pixelSeams`: each piece after the first against the ones before it, in list order. `only` = the
/// one piece to fit. Pieces that were moved get a new pose; one still more than a pixel off at the 90th
/// percentile is marked `warn`. `reshape`: also bend a scan where moving is not enough; a bent scan is
/// handed to `emit` (piece id, new scan) as soon as the piece is done, the old one stays in `images`.
pub fn stage(
    list: &mut [Piece],
    only: Option<usize>,
    images: &HashMap<u32, Arc<Scan>>,
    cancel: &AtomicBool,
    say: &dyn Fn(String),
    reshape: bool,
    card: Option<&gpu::Matcher>,
    emit: &dyn Fn(u32, Arc<Scan>),
) -> Result<(), Stop> {
    // grey planes: made once per run, not once per tap; a reshaped scan gets a new one
    let planes = std::time::Instant::now();
    let mut greys: HashMap<u32, Arc<Grey>> = list.iter().filter_map(|p| images.get(&p.id).map(|s| (p.id, Arc::new(Grey::new(s))))).collect();
    crate::diag::add(crate::diag::Slot::Planes, planes.elapsed());
    let total = list.len();
    for i in 1..total {
        if only.is_some_and(|o| o != i) {
            continue;
        }
        let (head, tail) = list.split_at_mut(i);
        let b = &mut tail[0];
        let name = format!("R{}C{}", b.row + 1, b.col + 1);
        say(format!("{name} \u{b7} measuring seam"));
        let mut reach = 0;
        let mut fine = 0;
        let size = |fine: i64| if fine == 0 { PX.t } else { fine };
        let mut now = measure::measure(b, head, &greys, size(fine), reach, card, None, cancel)?;
        if now.n < 6 {
            // sparse line work: smaller blocks
            for t in [64, 48] {
                fine = t;
                let alt = measure::measure(b, head, &greys, size(fine), reach, card, None, cancel)?;
                if alt.n >= 6 {
                    now = alt;
                    break;
                }
                fine = 0;
            }
        }
        if now.n < 6 {
            // html: console warning only; here the status line says it too
            say(format!("R{}C{}: too little detail in the overlap, left as it is.", b.row + 1, b.col + 1));
            continue;
        }
        reach = reach_of(&now);
        // position, and a turn only where the seam can vouch for it
        for _ in 0..4 {
            if now.med <= 0.05 {
                break;
            }
            let pose = (b.x, b.y, b.rot);
            let r = rigid::seam_rigid(b, &now.m);
            rigid::apply(b, &r);
            let next = match measure::measure(b, head, &greys, size(fine), reach, card, None, cancel) {
                Ok(next) => next,
                Err(stop) => {
                    (b.x, b.y, b.rot) = pose; // the unmeasured move is taken back
                    return Err(stop);
                }
            };
            if !better(&next, &now) {
                (b.x, b.y, b.rot) = pose;
                break;
            }
            let gain = now.med - next.med;
            now = next;
            reach = reach_of(&now);
            if gain < PX.rigid_min_gain {
                break;
            }
        }
        // what moving cannot remove: bend the scan; a cancel or an error keeps the rounds accepted so far
        let mut stopped: Result<(), Stop> = Ok(());
        if reshape && now.p90 > PX.warp_above {
            if let Some(base) = images.get(&b.id) {
                let job = reshape::Job { b: &*b, head: &*head, base: &**base, size: size(fine), card, cancel, last: i + 1 == total };
                let mut best = None;
                let started = std::time::Instant::now();
                stopped = reshape::rounds(&job, &mut greys, &mut now, &mut reach, say, &name, &mut best);
                crate::diag::add(crate::diag::Slot::Reshape, started.elapsed());
                if let Some(data) = best {
                    let made = std::time::Instant::now();
                    let scan = reshape::settle(base, data);
                    crate::diag::add(crate::diag::Slot::Settle, made.elapsed());
                    emit(b.id, Arc::new(scan));
                }
            }
        }
        if now.p90 > 1.0 {
            b.warn = true;
        }
        stopped?;
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop);
        }
    }
    Ok(())
}
