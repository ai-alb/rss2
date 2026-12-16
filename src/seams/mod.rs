//! Pixel-exact seams, part 1 (html 3779-4340, `pixelSeams` 4430 steps 1 to 3): measure the offset left
//! in many blocks along each overlap, then move (and where safe turn) the later scan to remove it.
//! Reshaping the scan (html step 4) is NOT here yet. CPU only.

mod affine;
mod block;
mod measure;
mod rigid;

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
}

pub const PX: Px = Px { t: 96, r: 20, max_blocks: 700, min_score: 0.6, rigid_min_gain: 0.02 };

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

/// Html `pixelSeams` without the reshape: each piece after the first against the ones before it, in list
/// order. `only` = the one piece to fit. Pieces that were moved get a new pose; one still more than a
/// pixel off at the 90th percentile is marked `warn`.
pub fn stage(
    list: &mut [Piece],
    only: Option<usize>,
    scans: &HashMap<u32, Arc<Scan>>,
    cancel: &AtomicBool,
    say: &dyn Fn(String),
) -> Result<(), Stop> {
    // grey planes: made once per run, not once per tap
    let greys: HashMap<u32, Arc<Grey>> = list.iter().filter_map(|p| scans.get(&p.id).map(|s| (p.id, Arc::new(Grey::new(s))))).collect();
    let scans = &greys;
    for i in 1..list.len() {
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
        let mut now = measure::measure(b, head, scans, size(fine), reach, cancel)?;
        if now.n < 6 {
            // sparse line work: smaller blocks
            for t in [64, 48] {
                fine = t;
                let alt = measure::measure(b, head, scans, size(fine), reach, cancel)?;
                if alt.n >= 6 {
                    now = alt;
                    break;
                }
                fine = 0;
            }
        }
        if now.n < 6 {
            continue; // html: console warning only ("too little detail in the overlap")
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
            let next = match measure::measure(b, head, scans, size(fine), reach, cancel) {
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
        if now.p90 > 1.0 {
            b.warn = true;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop);
        }
    }
    Ok(())
}
