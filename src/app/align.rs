//! "Align all" and "Align selected": starting the run and taking what the worker sends.

use eframe::egui;

use super::App;
use crate::align::job as align_job;
use crate::model::piece::Piece;
use crate::ui::sidebar::Tone;

impl App {
    /// Starts "Align all" (`all`) or "Align selected" on a worker thread (html 1763-1790).
    pub(super) fn align(&mut self, ctx: &egui::Context, all: bool) {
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
        let task = if all {
            let mut pieces: Vec<Piece> = self.sheet.pieces.iter().filter(|p| p.visible).cloned().collect();
            pieces.sort_by_key(|p| (p.row, p.col));
            if pieces.len() < 2 {
                self.say("Load at least two pieces.", Tone::Bad);
                return;
            }
            align_job::Task::All(pieces)
        } else {
            let Some(piece) = self.sheet.selected().cloned() else {
                self.say("Select a piece first.", Tone::Bad);
                return;
            };
            let others: Vec<Piece> = self.sheet.pieces.iter().filter(|p| p.visible && p.id != piece.id).cloned().collect();
            if others.is_empty() {
                self.say("Load at least one other piece to align against.", Tone::Bad);
                return;
            }
            align_job::Task::One(Box::new(piece), others)
        };
        self.canvas.end_modes();
        self.sheet.remember(if all { "align all" } else { "align selected" });
        self.failures.clear();
        self.auto = None;
        self.say("Aligning\u{2026}", Tone::Plain);
        self.aligner.start(ctx, task, self.sheet.images.clone(), self.sidebar.align);
    }

    pub(super) fn aligned(&mut self, event: align_job::Event) {
        match event {
            align_job::Event::Working(text) => {
                self.aligner.doing = text.clone();
                self.say(text, Tone::Plain);
            }
            align_job::Event::Placed { id, x, y, rot, score, warn } => {
                if let Some(p) = self.sheet.piece_mut(id) {
                    (p.x, p.y, p.rot) = (x, y, rot);
                    p.score = score;
                    p.warn = warn;
                }
            }
            align_job::Event::Arranged { pieces, rows, cols, guess } => {
                for new in pieces {
                    if let Some(p) = self.sheet.piece_mut(new.id) {
                        *p = new;
                    }
                }
                (self.sheet.rows, self.sheet.cols) = (rows, cols);
                if let Some(auto) = &mut self.auto {
                    auto.guess = guess;
                }
            }
            align_job::Event::Settled { pieces, turned, notes } => {
                if let Some(auto) = &mut self.auto {
                    auto.notes.extend(notes);
                }
                for new in pieces {
                    if let Some(p) = self.sheet.piece_mut(new.id) {
                        *p = new;
                    }
                }
                self.sheet.turned = turned;
            }
            align_job::Event::Reshaped { id, scan } => {
                self.sheet.set_reshaped(id, scan);
            }
            align_job::Event::Failed(why) => self.failures.push(why),
            align_job::Event::Note(line) => {
                if let Some(auto) = self.auto.as_mut() {
                    auto.notes.push(line);
                }
            }
            // kept by the aligner itself (`Aligner::poll`)
            align_job::Event::Searched { .. } => {}
            align_job::Event::Done { cancelled, fit } => {
                self.canvas.fit_wanted |= fit;
                let auto = self.auto.take();
                if auto.as_ref().is_some_and(|a| a.all) {
                    // the same turn, written as 0..360
                    for p in self.sheet.pieces.iter_mut().filter(|p| p.visible) {
                        p.rot = p.rot.rem_euclid(360.0);
                    }
                }
                if cancelled {
                    self.say("Cancelled.", Tone::Plain);
                } else if let Some(auto) = auto {
                    self.auto_done(auto);
                } else if self.sheet.pieces.iter().any(|p| p.visible && p.warn) {
                    let mut text = "Weak match: check the seam".to_string();
                    for why in &self.failures {
                        text.push_str(". ");
                        text.push_str(why.trim_end_matches('.'));
                    }
                    self.say(text, Tone::Bad);
                } else if !self.failures.is_empty() {
                    let text = format!("Alignment done. {}", self.failures.join(" "));
                    self.say(text, Tone::Bad);
                } else {
                    self.say("Alignment done.", Tone::Ok);
                }
            }
        }
    }
}
