//! "Auto-Fix All & Align" and "Auto-Fix Selected": starting the run and its last message.

use eframe::egui;

use super::App;
use crate::align::job as align_job;
use crate::autofix::flip;
use crate::finish;
use crate::model::piece::{Crop, Piece};
use crate::ui::sidebar::Tone;

/// What a running Auto-Fix says when it is done.
pub(super) struct Auto {
    /// Of all pieces, followed by the alignment. False: of the selected one only.
    pub all: bool,
    pub guess: bool,
    /// What the straightening had to say.
    pub notes: Vec<String>,
    /// What went wrong while the scans were loaded, kept for the last message.
    pub load_problems: Option<String>,
    /// When the click came (html `t0`, 4561).
    pub started: std::time::Instant,
    /// Targets that had a crop when the run started: Auto-Fix resets it, the last message says so (design D83).
    pub cropped: Vec<u32>,
}

impl App {
    /// Starts "Auto-Fix All & Align" (`all`) or "Auto-Fix Selected" on a worker thread (html 4549-4571).
    pub(super) fn auto_fix(&mut self, ctx: &egui::Context, all: bool) {
        if self.aligner.busy() {
            return;
        }
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        if self.exporter.busy() {
            self.say("Wait for the export to finish.", Tone::Plain);
            return;
        }
        let targets: Vec<u32> = if all {
            let mut visible: Vec<&Piece> = self.sheet.pieces.iter().filter(|p| p.visible).collect();
            visible.sort_by_key(|p| (p.row, p.col));
            visible.iter().map(|p| p.id).collect()
        } else {
            self.sheet.selected().map(|p| p.id).into_iter().collect()
        };
        if targets.is_empty() {
            self.say(if all { "Load at least one scan." } else { "Select a piece first." }, Tone::Bad);
            return;
        }
        self.canvas.end_modes();
        let cropped: Vec<u32> = self.sheet.pieces.iter().filter(|p| targets.contains(&p.id) && p.crop != Crop::default()).map(|p| p.id).collect();
        self.sheet.remember(if all { "auto-fix all & align" } else { "auto-fix selected" });
        self.sheet.turned &= !all;
        if all {
            self.sheet.align_secs = None;
        }
        self.failures.clear();
        self.auto = Some(Auto { all, guess: false, notes: Vec::new(), load_problems: None, started: std::time::Instant::now(), cropped });
        self.say("Auto-Fix\u{2026}", Tone::Plain);
        let task = align_job::Task::Auto { pieces: self.sheet.pieces.clone(), targets, grid: (self.sheet.rows, self.sheet.cols, self.sheet.overlap), align: all };
        self.aligner.start(ctx, task, self.sheet.images.clone(), self.sidebar.align);
    }

    /// "Turn layout 180°" (html `turnLayout180`, 4573).
    pub(super) fn turn_layout(&mut self) {
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        if self.aligner.busy() || self.canvas.dragging() {
            return;
        }
        if !self.sheet.pieces.iter().any(|p| p.visible) {
            return;
        }
        self.sheet.remember("turn layout 180\u{b0}");
        flip::turn_around(&mut self.sheet.pieces);
        self.sheet.turned = !self.sheet.turned;
        // the margins of the canvas turn with the picture
        self.sheet.frame = self.sheet.frame.quarter(2);
        self.canvas.fit_wanted = true;
        self.say("Layout turned 180\u{b0}.", Tone::Ok);
    }

    /// "Turn the whole image": every visible piece about the middle of the layout (design D18).
    pub(super) fn turn_all(&mut self, degrees: f64) {
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        if self.aligner.busy() || self.canvas.dragging() {
            return;
        }
        if !self.sheet.turn_all(degrees) {
            return;
        }
        // a quarter turn swaps width and height
        self.canvas.fit_wanted |= degrees.abs() >= 45.0;
        let size = format!("{:.2}", degrees.abs());
        let size = size.trim_end_matches('0').trim_end_matches('.');
        let way = if degrees < 0.0 { "anticlockwise" } else { "clockwise" };
        self.say(format!("Image turned {size}\u{b0} {way}."), Tone::Ok);
    }

    /// The pose of every piece: a Straighten result is only used while this has not changed.
    fn pose_signature(&self) -> Vec<(u32, f64, f64, f64, bool)> {
        self.sheet.pieces.iter().map(|p| (p.id, p.x, p.y, p.rot, p.visible)).collect()
    }

    /// "Straighten": turns the whole image upright by its own lines (design D22). The lines are looked for on a worker
    /// thread (review R72), `poll_straighten` takes the answer.
    pub(super) fn straighten(&mut self, ctx: &egui::Context) {
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        if self.aligner.busy() || self.canvas.dragging() || self.straight.is_some() {
            return;
        }
        let pieces = self.sheet.pieces.clone();
        let images = self.sheet.images.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(finish::upright(&pieces, &images));
        });
        self.straight = Some((rx, self.pose_signature()));
        self.say("Straightening\u{2026}", Tone::Plain);
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// The answer of a running Straighten, once it is there.
    pub(super) fn poll_straighten(&mut self, ctx: &egui::Context) {
        let Some((rx, before)) = &self.straight else {
            return;
        };
        let answer = match rx.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        let unchanged = *before == self.pose_signature();
        self.straight = None;
        let Some(result) = answer else {
            self.say("Not straightened: the search stopped.", Tone::Bad);
            return;
        };
        if !unchanged {
            self.say("The layout changed while straightening: nothing turned. Click Straighten again.", Tone::Plain);
            return;
        }
        match result {
            Ok(Some(degrees)) => {
                self.sheet.remember("straighten");
                finish::turn(&mut self.sheet.pieces, degrees);
                self.say(finish::turned_text(degrees), Tone::Ok);
            }
            Ok(None) => self.say("The image is straight already.", Tone::Ok),
            Err(why) => self.say(format!("Not straightened: {why}."), Tone::Bad),
        }
    }

    /// The last message of an Auto-Fix that was not cancelled.
    pub(super) fn auto_done(&mut self, auto: Auto) {
        if auto.all {
            self.sheet.align_secs = Some(auto.started.elapsed().as_secs_f64());
        }
        let weak = auto.all && self.sheet.pieces.iter().any(|p| p.visible && p.warn);
        let mut parts: Vec<String> = Vec::new();
        if weak {
            parts.push("Weak match: check the seam.".to_string());
        } else if self.failures.is_empty() {
            parts.push(match self.sheet.selected() {
                Some(p) if !auto.all => format!("Auto-fixed R{}C{}.", p.row + 1, p.col + 1),
                _ => "Auto-Fix & Align done.".to_string(),
            });
        }
        if self.sheet.pieces.iter().any(|p| auto.cropped.contains(&p.id) && p.crop == Crop::default()) {
            parts.push("Crop cleared.".to_string());
        }
        parts.extend(self.failures.iter().cloned());
        parts.extend(auto.notes);
        if auto.guess {
            parts.push("Which way is up is a best guess: if everything is upside down, press \u{201c}Turn layout 180\u{b0}\u{201d}.".to_string());
        }
        let bad = weak || !self.failures.is_empty() || auto.load_problems.is_some();
        parts.extend(auto.load_problems);
        self.say(parts.join(" "), if bad { Tone::Bad } else { Tone::Ok });
    }
}
