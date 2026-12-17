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
}

static NANOS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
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
            "Seam detail: {calls} measures {:.1} s (windows {:.1} s, card {:.1} s), reshape rounds {:.1} s (redraw {:.1} s)",
            secs(Slot::Measure),
            secs(Slot::Windows),
            secs(Slot::Card),
            secs(Slot::Reshape),
            secs(Slot::Redraw)
        ));
    }
    if let Ok(mut notes) = NOTES.lock() {
        lines.append(&mut notes);
    }
    lines
}
