//! Reshaping the later scan where moving and turning cannot make the seam match (html `pixelSeams`
//! 4430 step 4, lines 4473-4503). Rounds of: fit a field to what is still off, bend the ORIGINAL scan
//! once with all fields composed, measure again, keep it only if it measures better.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::block::{self, Grey};
use super::field::{self, Field};
use super::gpu::Matcher;
use super::measure::{self, Seam, Windows};
use super::{better, reach_of, warp, Stop, PX};
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// What the rounds work on.
pub struct Job<'a> {
    pub b: &'a Piece,
    pub head: &'a [Piece],
    /// The scan as it is before the reshape: every trial bends this one.
    pub base: &'a Scan,
    /// Block size the seam is measured with.
    pub size: i64,
    pub card: Option<&'a Matcher>,
    pub cancel: &'a AtomicBool,
    /// The last piece of the run: no later piece measures against it, so its grey plane is not made again.
    pub last: bool,
}

/// Runs the trial rounds, then redraws the whole scan once with the accepted field: the trials redraw
/// only what the seam blocks read. `best` is whole on return, also after a cancel; so is `greys[b.id]`,
/// unless `job.last` (nothing reads it after that).
pub fn rounds(
    job: &Job,
    greys: &mut HashMap<u32, Arc<Grey>>,
    now: &mut Seam,
    reach: &mut i64,
    say: &dyn Fn(String),
    name: &str,
    best: &mut Option<Vec<u8>>,
) -> Result<(), Stop> {
    let mut total = None;
    let ended = trials(job, greys, now, reach, say, name, &mut total);
    if let Some(field) = total {
        // a cancel must not lose the accepted rounds: this redraw runs to the end
        let go = AtomicBool::new(false);
        let began = std::time::Instant::now();
        let data = warp::warp(job.base, &field, job.card, &go)?;
        if !job.last {
            greys.insert(job.b.id, Arc::new(Grey::raw(job.base.w, job.base.h, job.base.channels, &data)));
        }
        crate::diag::add(crate::diag::Slot::Redraw, began.elapsed());
        crate::diag::add(crate::diag::Slot::Final, began.elapsed());
        *best = Some(data);
    }
    ended
}

/// Up to six rounds. `now` and `reach` follow the last accepted round. `greys[b.id]` always holds the
/// grey of the last accepted scan (seam blocks only); its field goes to `total`. An error or cancel keeps
/// what was accepted so far.
fn trials(
    job: &Job,
    greys: &mut HashMap<u32, Arc<Grey>>,
    now: &mut Seam,
    reach: &mut i64,
    say: &dyn Fn(String),
    name: &str,
    total: &mut Option<Field>,
) -> Result<(), Stop> {
    let spans = block::spans(&block::blocks(job.b, job.head, job.size), job.size, job.base.h);
    let windows = Windows::default();
    // how much of the worst offset the previous round removed, and with which strength
    let (mut last_ratio, mut last_g) = (0.0f64, 1.0f64);
    // a plane made by `grey_spans` that nothing reads any more, for the next trial; and whether the
    // accepted plane is such a plane (the first one is the whole scan's grey: never reused)
    let mut spare: Option<Vec<f32>> = None;
    let mut accepted_is_trial = false;
    for k in 0..6 {
        if now.p90 <= PX.warp_above {
            break;
        }
        say(format!("{name} \u{b7} fitting seam"));
        let began = std::time::Instant::now();
        let f0 = field::fit(job.base.w, job.base.h, &now.m);
        crate::diag::add(crate::diag::Slot::Fit, began.elapsed());
        // each round keeps a steady share of what is left: ask for about 60 % of the way to zero,
        // between 2x and 3x
        let mut g1 = PX.over_relax;
        if k > 1 && last_ratio > 0.0 {
            let rho = (1.0 - (1.0 - last_ratio) / last_g).min(0.95);
            g1 = PX.over_relax.max((0.6 / (1.0 - rho)).min(3.0));
        }
        // stronger step first (rounds 2 and later), the normal one if that does not measure better
        let (two, one) = ([g1, 1.0], [1.0]);
        let strengths: &[f64] = if k > 0 { &two[..] } else { &one[..] };
        let mut accepted_grey = greys.get(&job.b.id).cloned();
        let mut accepted = None;
        for &gam in strengths {
            let step = if gam == 1.0 { f0.clone() } else { f0.scaled(gam) };
            let trial = field::compose((*total).as_ref(), step);
            let began = std::time::Instant::now();
            let grey = warp::grey_spans(job.base, &trial, &spans, spare.take(), job.cancel)?;
            greys.insert(job.b.id, Arc::new(grey));
            crate::diag::add(crate::diag::Slot::Redraw, began.elapsed());
            let next = match measure::measure(job.b, job.head, greys, job.size, *reach, job.card, Some(&windows), job.cancel) {
                Ok(next) => next,
                Err(stop) => {
                    restore(greys, job.b.id, &accepted_grey);
                    return Err(stop);
                }
            };
            if better(&next, now) {
                accepted = Some((trial, next, gam));
                break;
            }
            // the rejected trial's plane is free again
            spare = restore(greys, job.b.id, &accepted_grey).and_then(|old| Arc::try_unwrap(old).ok()).map(Grey::into_plane);
        }
        let Some((trial, next, used)) = accepted else { break };
        // the plane accepted before is free now, if a trial made it
        if accepted_is_trial {
            if let Some(old) = accepted_grey.take().and_then(|old| Arc::try_unwrap(old).ok()) {
                spare = Some(old.into_plane());
            }
        }
        accepted_is_trial = true;
        let gain = now.p90 - next.p90;
        last_ratio = next.p90 / now.p90;
        last_g = used;
        *now = next;
        *reach = reach_of(now);
        *total = Some(trial);
        if gain < PX.warp_min_gain {
            break;
        }
    }
    Ok(())
}

/// Puts the accepted plane back; returns the plane it replaces.
fn restore(greys: &mut HashMap<u32, Arc<Grey>>, id: u32, grey: &Option<Arc<Grey>>) -> Option<Arc<Grey>> {
    grey.as_ref().and_then(|g| greys.insert(id, Arc::clone(g)))
}

/// The reshaped scan: new pixels, the thumbnail kept (html: invisible at 140 px), preview made again.
pub fn settle(old: &Scan, data: Vec<u8>) -> Scan {
    let preview = crate::io::thumb::preview(old.w, old.h, old.channels, &data);
    Scan { serial: crate::io::decode::next_serial(), w: old.w, h: old.h, channels: old.channels, data, dpi: old.dpi, thumb: old.thumb.clone(), preview, notes: old.notes.clone(), folder: old.folder.clone(), source: None }
}
