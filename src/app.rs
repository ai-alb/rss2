//! The application state and the frame layout: sidebar, stage.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;

use crate::align::job::{self as align_job, Aligner};
use crate::export::job::{self, Exporter};
use crate::export::plan::Plan;
use crate::io::decode::Scan;
use crate::load::{self, Event, Loader, Target};
use crate::model::grid::MAX_SCANS;
use crate::model::piece::Piece;
use crate::model::sheet::Sheet;
use crate::ui::piece::PieceAction;
use crate::ui::sidebar::{Action, Status, Tone};
use crate::ui::{confirm, cursor, sidebar, stage};
use crate::view::canvas::Canvas;

pub struct App {
    sidebar: sidebar::Sidebar,
    sheet: Sheet,
    canvas: Canvas,
    loader: Loader,
    exporter: Exporter,
    aligner: Aligner,
    /// Why pieces of the running alignment could not be placed.
    failures: Vec<String>,
    /// The running job is an Auto-Fix.
    auto: Option<Auto>,
    /// Scans of the running load, added to the sheet together when it is done.
    pending: Vec<(String, Scan)>,
    /// The line under the Scans card.
    status: Status,
    /// The "remove all scans?" question is open.
    confirming: bool,
    /// The Help window is open.
    help_open: bool,
}

mod auto;

use auto::Auto;

impl App {
    pub fn new() -> Self {
        Self {
            sidebar: sidebar::Sidebar::new(),
            sheet: Sheet::new(),
            canvas: Canvas::new(),
            loader: Loader::new(),
            exporter: Exporter::new(),
            aligner: Aligner::default(),
            failures: Vec::new(),
            auto: None,
            pending: Vec::new(),
            status: Status { text: String::new(), tone: Tone::Plain },
            confirming: false,
            help_open: false,
        }
    }

    /// The window's graphics card, for the alignment search.
    pub fn use_card(&mut self, state: &eframe::egui_wgpu::RenderState) {
        self.aligner.card = Some((state.device.clone(), state.queue.clone()));
    }

    fn say(&mut self, text: impl Into<String>, tone: Tone) {
        self.status = Status { text: text.into(), tone };
    }

    /// Starts a load into `cell`, or into the free cells when `None`. `paths` are dropped files;
    /// `None` opens the file dialog.
    fn start(&mut self, ctx: &egui::Context, cell: Option<(usize, usize)>, paths: Option<Vec<PathBuf>>) {
        if self.aligner.busy() {
            self.say("Wait for the alignment to finish, or cancel it.", Tone::Plain);
            return;
        }
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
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
    fn dropped(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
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

    fn handle(&mut self, ctx: &egui::Context, event: Event) {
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
            self.canvas.fit_wanted |= first;
            self.say(parts.join(" "), Tone::Ok);
        }
    }

    fn undo(&mut self) {
        // a load that is still decoding would land in a sheet it was not aimed at
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        // a drag on the canvas holds its own undo step, a running alignment moves the pieces
        if self.canvas.dragging() || self.aligner.busy() {
            return;
        }
        self.canvas.set_cropping(false);
        if let Some(label) = self.sheet.undo() {
            self.say(format!("Undid {label}."), Tone::Ok);
        }
    }

    fn redo(&mut self) {
        // same guards as undo
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        if self.canvas.dragging() || self.aligner.busy() {
            return;
        }
        self.canvas.set_cropping(false);
        if let Some(label) = self.sheet.redo() {
            self.say(format!("Redid {label}."), Tone::Ok);
        }
    }

    fn act_piece(&mut self, action: PieceAction) {
        let Some(id) = self.sheet.sel else {
            return;
        };
        match action {
            PieceAction::Cell(row, col) => self.sheet.move_cell(id, row, col),
            PieceAction::Turn(degrees) => {
                let label = if degrees < 0.0 { "rotate -90\u{b0}" } else { "rotate +90\u{b0}" };
                self.sheet.turn(id, degrees, label);
            }
            PieceAction::Stack(front) => {
                if let Some((row, col)) = self.sheet.restack(id, front) {
                    let now = if front { "on top" } else { "at the back" };
                    self.say(format!("R{}C{} is now {now}.", row + 1, col + 1), Tone::Plain);
                }
            }
            PieceAction::Visible(visible) => self.sheet.set_visible(id, visible),
            PieceAction::Remove => self.sheet.remove(id),
            PieceAction::CropMode => self.canvas.set_cropping(!self.canvas.cropping),
            PieceAction::CropReset => self.sheet.reset_crop(id),
            PieceAction::CropAll => {
                if self.sheet.apply_crop_all(id) {
                    self.say("Crop applied to all pieces.", Tone::Ok);
                } else {
                    self.say("There is only one scan, so there is nothing to apply the crop to.", Tone::Plain);
                }
            }
            PieceAction::TurnLayout => self.turn_layout(),
            // these need the window, so `act` does them
            PieceAction::Replace | PieceAction::AutoFix => {}
        }
    }

    /// Stitches the visible pieces and saves the picture, on a worker thread (html `runExport`).
    fn export(&mut self, ctx: &egui::Context, as_pdf: bool) {
        if self.exporter.busy() {
            return;
        }
        let Some(bounds) = self.sheet.canvas() else {
            self.say("Load at least one scan.", Tone::Plain);
            return;
        };
        let settings = self.sidebar.export.clone();
        let plan = Plan::new(bounds, settings.scale);
        if plan.too_large() {
            self.say(format!("The output would be {:.0} MP, too large. Pick a smaller output size.", plan.pixels() as f64 / 1e6), Tone::Bad);
            return;
        }
        let pieces: Vec<(Piece, Arc<Scan>)> =
            self.sheet.pieces.iter().filter(|p| p.visible).filter_map(|p| Some((p.clone(), Arc::clone(self.sheet.images.get(&p.id)?)))).collect();
        let folder = self.sheet.pieces.iter().find_map(|p| self.sheet.images.get(&p.id)?.folder.clone());
        self.say("Rendering\u{2026} large plans can take a few seconds.", Tone::Plain);
        self.exporter.start(ctx, pieces, plan, settings, folder, as_pdf);
    }

    /// Starts "Align all" (`all`) or "Align selected" on a worker thread (html 1763-1790).
    fn align(&mut self, ctx: &egui::Context, all: bool) {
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

    fn aligned(&mut self, event: align_job::Event) {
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
            align_job::Event::Settled { pieces, turned, frame, notes } => {
                if let Some(frame) = frame {
                    self.sheet.frame = frame;
                }
                if let Some(auto) = &mut self.auto {
                    auto.notes = notes;
                }
                for new in pieces {
                    if let Some(p) = self.sheet.piece_mut(new.id) {
                        *p = new;
                    }
                }
                self.sheet.turned = turned;
            }
            align_job::Event::Reshaped { id, scan } => {
                if let Some(slot) = self.sheet.images.get_mut(&id) {
                    *slot = scan;
                }
            }
            align_job::Event::Failed(why) => self.failures.push(why),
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

    fn act(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Export => self.export(ctx, false),
            Action::ExportPdf => self.export(ctx, true),
            Action::CancelExport => self.exporter.cancel(),
            Action::AlignSelected => self.align(ctx, false),
            Action::AlignAll => self.align(ctx, true),
            Action::CancelAlign => self.aligner.cancel(),
            Action::AutoAll => self.auto_fix(ctx, true),
            Action::Piece(PieceAction::AutoFix) => self.auto_fix(ctx, false),
            Action::Piece(PieceAction::Replace) => {
                if let Some(cell) = self.sheet.selected().map(|p| (p.row, p.col)) {
                    self.start(ctx, Some(cell), None);
                }
            }
            Action::Piece(action) => self.act_piece(action),
            Action::TurnAll(degrees) => self.turn_all(degrees),
            Action::Straighten => self.straighten(),
            Action::EvenBorders => self.even_borders(),
            Action::EdgeCrop => self.edge_crop(),
            Action::Borders(way) => self.sheet.step_borders(way),
            Action::FrameMode => self.canvas.set_framing(!self.canvas.framing),
            Action::Grid(on) => self.canvas.grid = on,
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::AddMany => self.start(ctx, None, None),
            Action::AddOne(row, col) => self.start(ctx, Some((row, col)), None),
            Action::ResetLayout => {
                if !self.sheet.pieces.is_empty() {
                    self.sheet.reset_layout();
                    self.canvas.fit_wanted = true;
                    self.say("Layout reset to the grid with the assumed overlap.", Tone::Plain);
                }
            }
            Action::RemoveAll => {
                // files still decoding would be added right after the wipe
                if self.loader.busy() {
                    return;
                }
                if self.sheet.pieces.is_empty() {
                    self.say("There are no scans to remove.", Tone::Plain);
                } else {
                    self.confirming = true;
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        for event in self.loader.poll() {
            self.handle(&ctx, event);
        }
        for event in self.exporter.poll() {
            match event {
                job::Event::Working(text) => self.say(text, Tone::Plain),
                job::Event::Done { text, bad, saved } => {
                    let tone = if bad {
                        Tone::Bad
                    } else if saved {
                        Tone::Ok
                    } else {
                        Tone::Plain
                    };
                    self.say(text, tone);
                }
            }
        }
        for event in self.aligner.poll() {
            self.aligned(event);
        }
        // Esc closes the Help window first and does nothing else then (html 1020-1024)
        if self.help_open && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.help_open = false;
        }
        // Esc stops a running job (html: every long job)
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.exporter.busy() {
                self.exporter.cancel();
            }
            if self.aligner.busy() {
                self.aligner.cancel();
            }
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        // nothing is loaded while the question is open
        if !dropped.is_empty() && !self.confirming {
            self.dropped(&ctx, dropped);
        }
        // the grid cell under dragged files lights up; a drag sends no events while it moves
        let hovering = !self.confirming && ui.input(|i| !i.raw.hovered_files.is_empty());
        let drag = hovering.then(|| cursor::position(&ctx)).flatten();
        if hovering {
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        // Ctrl+Z, unless a number is being typed or the question is open
        let undo_key = !self.confirming
            && !ctx.text_edit_focused()
            && ui.input_mut(|i| {
                let m = i.modifiers;
                m.command && !m.shift && !m.alt && i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)
            });
        if undo_key {
            self.undo();
        }
        // Ctrl+Y or Ctrl+Shift+Z
        let redo_key = !self.confirming
            && !ctx.text_edit_focused()
            && ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y) || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z)
            });
        if redo_key {
            self.redo();
        }

        // order matters: the sidebar takes the left of the window, the stage gets what is left
        let aligning = self.aligner.busy().then_some(self.aligner.doing.as_str());
        let look = sidebar::Look { status: &self.status, cropping: self.canvas.cropping, framing: self.canvas.framing, grid: self.canvas.grid, drag, exporting: self.exporter.busy(), aligning, searched: &self.aligner.searched };
        let action = self.sidebar.show(ui, &mut self.sheet, &look);
        let free = !self.confirming && !self.aligner.busy();
        let busy = self.aligner.busy() || self.loader.busy() || self.exporter.busy();
        let clicked = stage::show(ui, &mut self.canvas, &mut self.sheet, free, &self.sidebar.export, hovering && !busy, &mut self.help_open);
        if let Some(text) = self.canvas.fin.take_error() {
            self.say(text, Tone::Bad);
        }
        if let Some(action) = action {
            self.act(&ctx, action);
        }
        if clicked {
            self.start(&ctx, None, None);
        }
        if self.confirming {
            let count = self.sheet.pieces.len();
            if let Some(yes) = confirm::remove_all(&ctx, count) {
                self.confirming = false;
                if yes {
                    self.sheet.clear();
                    self.canvas.end_modes();
                    self.say(format!("Removed {count} scan(s)."), Tone::Ok);
                }
            }
        }
    }
}
