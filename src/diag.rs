//! Timings and checks of the last run, shown under the Align card. Measure first, then fix.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Copy)]
pub enum Slot {
    /// All of `seams::measure::measure`.
    Measure,
    /// Blocks and windows made on threads for the card.
    Windows,
    /// Matching on the card.
    Card,
    /// All reshape rounds (they measure too).
    Reshape,
    /// Redrawing the scan in a reshape round and making its grey plane.
    Redraw,
    /// Which blocks have something to match (grey variance of every candidate block).
    Variance,
    /// Blocks, windows and matching on the processor.
    Match,
    /// The outlier filter after matching.
    Summary,
    /// Fitting the correction field of a reshape round.
    Fit,
    /// Making the reshaped scan's preview.
    Settle,
    /// The last full redraw of a reshaped scan (part of `Redraw`).
    Final,
    /// Grey planes of the scans at the start of the seam fit.
    Planes,
    /// Grey copies of the pieces for the alignment search and polish.
    Copies,
    /// The upside-down check of the finished layout.
    Flip,
    /// Blurred grey copies of the joint solve.
    Blur,
    /// Making blocks and windows on the processor, added up over the threads.
    Cut,
    /// Matching them, added up over the threads.
    Correlate,
}

static NANOS: [AtomicU64; 17] = [const { AtomicU64::new(0) }; 17];
static CALLS: AtomicU64 = AtomicU64::new(0);
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Start of a run.
pub fn reset() {
    NANOS.iter().for_each(|n| n.store(0, Relaxed));
    CALLS.store(0, Relaxed);
    if let Ok(mut notes) = NOTES.lock() {
        notes.clear();
    }
}

pub fn add(slot: Slot, time: Duration) {
    NANOS[slot as usize].fetch_add(time.as_nanos() as u64, Relaxed);
    if matches!(slot, Slot::Measure) {
        CALLS.fetch_add(1, Relaxed);
    }
}

pub fn note(text: String) {
    if let Ok(mut notes) = NOTES.lock() {
        notes.push(text);
    }
}

/// The notes of the run, the seam timing first.
pub fn take() -> Vec<String> {
    let secs = |slot: Slot| NANOS[slot as usize].load(Relaxed) as f64 / 1e9;
    let mut lines = Vec::new();
    let calls = CALLS.load(Relaxed);
    if calls > 0 {
        lines.push(format!(
            "Seam detail: {calls} measures {:.2} s (windows {:.2} s, card {:.2} s), reshape rounds {:.2} s (redraw {:.2} s)",
            secs(Slot::Measure),
            secs(Slot::Windows),
            secs(Slot::Card),
            secs(Slot::Reshape),
            secs(Slot::Redraw)
        ));
        lines.push(format!(
            "Seam parts: block variance {:.2} s, blocks + windows + matching on the processor {:.2} s, outlier filter {:.2} s, field fit {:.2} s, new preview {:.2} s",
            secs(Slot::Variance),
            secs(Slot::Match),
            secs(Slot::Summary),
            secs(Slot::Fit),
            secs(Slot::Settle)
        ));
        lines.push(format!(
            "Matching, added up over the threads: making blocks + windows {:.2} s, correlating {:.2} s",
            secs(Slot::Cut),
            secs(Slot::Correlate)
        ));
    }
    let other = [Slot::Copies, Slot::Planes, Slot::Final, Slot::Flip, Slot::Blur];
    if other.iter().any(|&slot| NANOS[slot as usize].load(Relaxed) > 0) {
        lines.push(format!(
            "Other parts: grey copies for align {:.2} s, seam grey planes {:.2} s, final redraw {:.2} s (inside redraw), flip check {:.2} s, joint solve blur {:.2} s",
            secs(Slot::Copies),
            secs(Slot::Planes),
            secs(Slot::Final),
            secs(Slot::Flip),
            secs(Slot::Blur)
        ));
    }
    if let Ok(mut notes) = NOTES.lock() {
        lines.append(&mut notes);
    }
    lines
}
