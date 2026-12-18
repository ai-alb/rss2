//! Taking scans in: the file dialog, dropped files and what a finished load does.

use std::path::PathBuf;

use eframe::egui;

use super::App;
use crate::io::decode::Scan;
use crate::load::{self, Event, Target};
use crate::model::grid::MAX_SCANS;
use crate::ui::cursor;
use crate::ui::sidebar::Tone;

impl App {
    /// False (with a line for the user) while the alignment, an export or another load is running.
    fn can_load(&mut self) -> bool {
        if self.aligner.busy() {
            self.say("Wait for the alignment to finish, or cancel it.", Tone::Plain);
            return false;
        }
        if self.exporter.busy() {
            self.say("Wait for the export to finish.", Tone::Plain);
            return false;
        }
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return false;
        }
        true
    }

    /// The folder dialog: the scans directly inside the folder go into the free cells.
    pub(super) fn start_folder(&mut self, ctx: &egui::Context) {
        if !self.can_load() {
            return;
        }
        let room = self.sheet.room();
        if room == 0 {
            self.say(format!("The sheet already holds {MAX_SCANS} scans. Remove some first."), Tone::Bad);
            return;
        }
        self.loader.pick_folder(ctx, Target::Many(room));
    }

    /// Starts a load into `cell`, or into the free cells when `None`. `paths` are dropped files;
    /// `None` opens the file dialog.
    pub(super) fn start(&mut self, ctx: &egui::Context, cell: Option<(usize, usize)>, paths: Option<Vec<PathBuf>>) {
        if !self.can_load() {
            return;
        }
        let room = self.sheet.room();
        // replacing a piece needs no room
        let replacing = cell.is_some_and(|(row, col)| self.sheet.at_cell(row, col).is_some());
        if room == 0 && !replacing {
            self.say(format!("The sheet already holds {MAX_SCANS} scans. Remove some first."), Tone::Bad);
            return;
        }
        let target = cell.map_or(Target::Many(room), |(row, col)| Target::Cell(row, col));
        match paths {
            Some(paths) => self.loader.load(ctx, target, paths),
            None => self.loader.pick(ctx, target),
        }
    }

    /// Files dropped on the window. One file on an empty grid cell goes into that cell, everything
    /// else fills the free cells (html 596 and 1067-1073).
    pub(super) fn dropped(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        // a dropped folder stands for the scans inside it
        let given = paths.len();
        let paths = load::expand(paths);
        if paths.is_empty() && given > 0 {
            self.say("No PNG or JPG files in the dropped folder.", Tone::Bad);
            return;
        }
        let cell = cursor::position(ctx).and_then(|p| self.sidebar.cell_at(p));
        if let Some((row, col)) = cell {
            let scans: Vec<PathBuf> = paths.iter().filter(|p| load::is_scan(p)).cloned().collect();
            if scans.len() == 1 && self.sheet.at_cell(row, col).is_none() {
                self.start(ctx, Some((row, col)), Some(scans));
                return;
            }
        }
        self.start(ctx, None, Some(paths));
    }

    pub(super) fn handle(&mut self, ctx: &egui::Context, event: Event) {
        match event {
            Event::Working(text) => self.say(text, Tone::Plain),
            Event::Scan(name, scan) => self.pending.push((name, scan)),
            Event::Done { target, skipped, problems } => {
                let scans = std::mem::take(&mut self.pending);
                // the dialog was closed with nothing picked: sheet and status line stay as they are
                if scans.is_empty() && skipped == 0 && problems.is_empty() {
                    return;
                }
                match target {
                    Target::Many(_) => {
                        let loaded = !scans.is_empty();
                        self.added_many(scans, skipped, problems);
                        // html 562: scans that were added are arranged and aligned at once
                        if loaded && self.sheet.pieces.len() > 1 && self.sidebar.align.auto_load {
                            let problems = (self.status.tone == Tone::Bad).then(|| self.status.text.clone());
                            self.auto_fix(ctx, true);
                            if let Some(auto) = &mut self.auto {
                                auto.load_problems = problems;
                            }
                        }
                    }
                    Target::Cell(row, col) => self.added_one(scans, row, col, problems),
                }
            }
        }
    }

    fn added_many(&mut self, scans: Vec<(String, Scan)>, skipped: usize, problems: Vec<String>) {
        let loaded = scans.len();
        let mut parts: Vec<String> = Vec::new();
        if loaded > 0 {
            parts.push(format!("Loaded {loaded} scan(s)."));
        }
        if skipped > 0 {
            parts.push(format!("{skipped} skipped (max {MAX_SCANS} scans)."));
        }
        parts.extend(scans.iter().flat_map(|(_, scan)| scan.notes.iter().cloned()));
        let bad = problems.len();
        parts.extend(problems);
        let first = self.sheet.pieces.is_empty();
        self.sheet.add_many(scans);
        self.dpi_from_scans();
        self.canvas.fit_wanted |= first && !self.sheet.pieces.is_empty();
        let tone = if skipped > 0 || bad > 0 { Tone::Bad } else { Tone::Ok };
        self.say(parts.join(" "), tone);
    }

    fn added_one(&mut self, mut scans: Vec<(String, Scan)>, row: usize, col: usize, problems: Vec<String>) {
        let Some((name, scan)) = scans.pop() else {
            self.say(problems.join(" "), Tone::Bad);
            return;
        };
        let mut parts = vec![format!("Loaded {name}.")];
        parts.extend(scan.notes.iter().cloned());
        let first = self.sheet.pieces.is_empty();
        if self.sheet.add_at(name, scan, row, col) {
            self.dpi_from_scans();
            self.canvas.fit_wanted |= first;
            self.say(parts.join(" "), Tone::Ok);
        }
    }

    /// The DPI field follows the first scan that states a resolution.
    pub(super) fn dpi_from_scans(&mut self) {
        let dpi = self.sheet.pieces.iter().find_map(|p| self.sheet.images.get(&p.id)?.dpi);
        self.sidebar.export.take_dpi(dpi);
    }
}
