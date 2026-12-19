//! The application state and the frame layout: sidebar, stage.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;

use crate::align::job::Aligner;
use crate::config;
use crate::export::estimate::{self, Estimator, Outcome};
use crate::export::job::{self, Exporter};
use crate::export::plan::Plan;
use crate::io::decode::Scan;
use crate::keys::{Act, KeyMap};
use crate::load::Loader;
use crate::model::piece::Piece;
use crate::model::sheet::Sheet;
use crate::ui::piece::PieceAction;
use crate::ui::export_card::EstimateView;
use crate::ui::sidebar::{Action, Status, Tone};
use crate::ui::{cursor, help, sidebar, stage};
use crate::view::canvas::Canvas;

pub struct App {
    sidebar: sidebar::Sidebar,
    sheet: Sheet,
    canvas: Canvas,
    loader: Loader,
    exporter: Exporter,
    estimator: Estimator,
    aligner: Aligner,
    /// Why pieces of the running alignment could not be placed.
    failures: Vec<String>,
    /// The running job is an Auto-Fix.
    auto: Option<Auto>,
    /// Scans of the running load, added to the sheet together when it is done.
    pending: Vec<(String, Scan)>,
    /// The line under the Scans card.
    status: Status,
    /// The Help window.
    help: help::State,
    /// The keyboard shortcuts.
    keys: KeyMap,
    /// Keeps `settings.txt` equal to the Export and Align cards.
    saver: crate::settings::Saver,
    /// The sidebar is hidden (design D50). Not saved.
    side_hidden: bool,
    /// Side by side was on at the last frame (design D58): the outlines follow the mode when it changes.
    was_butt: bool,
    /// A running Straighten (review R72): the answer of its worker thread, and the pose of every piece when it started.
    straight: Option<(std::sync::mpsc::Receiver<Result<Option<f64>, &'static str>>, Vec<(u32, f64, f64, f64, bool)>)>,
}

mod align;
mod auto;
mod scans;

use auto::Auto;

impl App {
    pub fn new() -> Self {
        let (export, align) = crate::settings::load();
        let saver = crate::settings::Saver::new(&export, &align);
        let mut sidebar = sidebar::Sidebar::new();
        sidebar.export = export;
        sidebar.align = align;
        Self {
            sidebar,
            sheet: Sheet::new(),
            canvas: Canvas::new(),
            loader: Loader::new(),
            exporter: Exporter::new(),
            estimator: Estimator::new(),
            aligner: Aligner::default(),
            failures: Vec::new(),
            auto: None,
            pending: Vec::new(),
            status: Status { text: String::new(), tone: Tone::Plain },
            help: help::State::default(),
            keys: KeyMap::from_text(&config::read("keys.txt").unwrap_or_default()),
            saver,
            side_hidden: false,
            was_butt: false,
            straight: None,
        }
    }

    /// The window's graphics card, for the alignment search.
    pub fn use_card(&mut self, state: &eframe::egui_wgpu::RenderState) {
        self.aligner.card = Some((state.device.clone(), state.queue.clone()));
    }

    fn say(&mut self, text: impl Into<String>, tone: Tone) {
        self.status = Status { text: text.into(), tone };
    }

    /// Writes the changed keys to `keys.txt`; no file is left when every key is the shipped one.
    fn save_keys(&mut self) {
        if let Err(why) = config::write("keys.txt", &self.keys.to_text()) {
            self.say(format!("Could not save the keys: {why}"), Tone::Bad);
        }
    }

    fn undo(&mut self) {
        // a load that is still decoding would land in a sheet it was not aimed at
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        // a drag on the canvas holds its own undo step, a running alignment moves the pieces
        if self.canvas.dragging() || self.aligner.busy() || self.exporter.busy() {
            return;
        }
        self.canvas.set_cropping(false);
        if let Some(label) = self.sheet.undo() {
            self.dpi_from_scans();
            self.say(format!("Undid {label}."), Tone::Ok);
        }
    }

    fn redo(&mut self) {
        // same guards as undo
        if self.loader.busy() {
            self.say("Still loading the previous scans...", Tone::Plain);
            return;
        }
        if self.canvas.dragging() || self.aligner.busy() || self.exporter.busy() {
            return;
        }
        self.canvas.set_cropping(false);
        if let Some(label) = self.sheet.redo() {
            self.dpi_from_scans();
            self.say(format!("Redid {label}."), Tone::Ok);
        }
    }

    fn act_piece(&mut self, action: PieceAction) {
        let Some(id) = self.sheet.sel else {
            return;
        };
        match action {
            PieceAction::Cell(row, col) if self.sidebar.align.butt => self.sheet.move_cell_flow(id, row, col),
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
            PieceAction::Remove => {
                self.sheet.remove(id);
                self.dpi_from_scans();
            }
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
            PieceAction::Ungroup => {
                if self.sheet.ungroup(id) {
                    self.say("Un-grouped: both scans are single again.", Tone::Ok);
                }
            }
            PieceAction::Regroup => match self.sheet.regroup(id) {
                Ok(words) => self.say(format!("Grouped {words}: they move and save as one image."), Tone::Ok),
                Err(why) => self.say(why, Tone::Plain),
            },
            // these need the window, so `act` does them
            PieceAction::Replace | PieceAction::AutoFix => {}
        }
    }

    /// Stitches the visible pieces and saves the picture, on a worker thread (html `runExport`).
    fn export(&mut self, ctx: &egui::Context, as_pdf: bool) {
        if self.exporter.busy() {
            return;
        }
        // Side by side: the cells say where the scans lie, so scans off their cell go back first (design D64)
        if self.sheet.butt {
            self.sheet.settle();
        }
        let Some(bounds) = self.sheet.canvas() else {
            self.say("Load at least one scan.", Tone::Plain);
            return;
        };
        let settings = self.sidebar.export.effective();
        let plan = Plan::new(bounds, settings.scale);
        if plan.too_large() {
            self.say(format!("The output would be {:.0} MP, too large. Pick a smaller output size.", plan.pixels() as f64 / 1e6), Tone::Bad);
            return;
        }
        let pieces: Vec<(Piece, Arc<Scan>)> =
            self.sheet.pieces.iter().filter(|p| p.visible).filter_map(|p| Some((p.clone(), Arc::clone(self.sheet.images.get(&p.id)?)))).collect();
        let folder = self.sheet.pieces.iter().find_map(|p| self.sheet.images.get(&p.id)?.folder.clone());
        // a running estimate would only slow the export down; one that is current tells how close it was
        self.estimator.cancel();
        let estimate = self.estimator.current(estimate::signature(&self.sheet, &settings, &plan));
        self.say("Rendering\u{2026} large plans can take a few seconds.", Tone::Plain);
        self.exporter.start(ctx, pieces, plan, settings, folder, as_pdf, estimate);
    }

    /// Why the size estimate cannot run now (design D34: only after stitching), or `None`.
    fn estimate_blocked(&self) -> Option<&'static str> {
        if self.loader.busy() {
            return Some("Still loading the previous scans...");
        }
        if self.aligner.busy() {
            return Some("Wait until the alignment is done.");
        }
        if self.exporter.busy() {
            return Some("An export is running.");
        }
        let Some(bounds) = self.sheet.canvas() else {
            return Some("Load at least one scan.");
        };
        // stitched: one piece, or an alignment ran, or the pieces were placed by hand
        let visible: Vec<&Piece> = self.sheet.pieces.iter().filter(|p| p.visible).collect();
        if visible.len() > 1 && !visible.iter().any(|p| p.score.is_some() || p.image_centre() != p.laid) {
            return Some("Stitch first (Auto-Fix & Align), then estimate.");
        }
        if Plan::new(bounds, self.sidebar.export.effective().scale).too_large() {
            return Some("The output is too large. Pick a smaller output size.");
        }
        None
    }

    /// The Estimate sizes button and its lines for this frame.
    fn estimate_view(&self) -> EstimateView {
        let effective = self.sidebar.export.effective();
        let settings = &effective;
        let blocked = self.estimate_blocked();
        let mut rows = Vec::new();
        let mut notes = Vec::new();
        let mut outdated = false;
        if let Some((made, sizes)) = self.estimator.last {
            let now = self.sheet.canvas().map(|b| estimate::signature(&self.sheet, settings, &Plan::new(b, settings.scale)));
            outdated = now != Some(made);
            (rows, notes) = estimate::rows(&sizes, settings);
        }
        let running = self.estimator.busy();
        // Side by side: the size of each image Download writes (design D69), no estimate run
        let (images, together) = if settings.butt { crate::export::pair_sizes::view(&self.sheet, settings) } else { Default::default() };
        // the running estimate itself blocks nothing here: `running` swaps the button
        EstimateView { enabled: blocked.is_none() && !running, running, hint: blocked.unwrap_or("").to_string(), rows, notes, outdated, images, together }
    }

    /// Draws a few strips of the stitched image and guesses the file sizes, on a worker thread.
    fn estimate(&mut self, ctx: &egui::Context) {
        if self.estimator.busy() {
            return;
        }
        if let Some(why) = self.estimate_blocked() {
            self.say(why, Tone::Plain);
            return;
        }
        let Some(bounds) = self.sheet.canvas() else {
            return;
        };
        let settings = self.sidebar.export.effective();
        let plan = Plan::new(bounds, settings.scale);
        let pieces: Vec<(Piece, Arc<Scan>)> =
            self.sheet.pieces.iter().filter(|p| p.visible).filter_map(|p| Some((p.clone(), Arc::clone(self.sheet.images.get(&p.id)?)))).collect();
        let sig = estimate::signature(&self.sheet, &settings, &plan);
        self.say("Estimating sizes\u{2026} a few seconds. Esc stops it.", Tone::Plain);
        self.estimator.start(ctx, pieces, plan, settings, sig);
    }

    /// What the busy overlay says, `None` while neither an alignment nor an export runs.
    fn working(&self) -> Option<String> {
        let (doing, cancelling) = if self.aligner.busy() {
            (&self.aligner.doing, self.aligner.cancelling())
        } else if self.exporter.busy() {
            (&self.exporter.doing, self.exporter.cancelling())
        } else {
            return None;
        };
        // a line the worker sent before it saw the flag must not hide the answer to the click
        Some(if cancelling { "Cancelling\u{2026}".to_string() } else { doing.clone() })
    }

    fn act(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Export => self.export(ctx, false),
            Action::ExportPdf => self.export(ctx, true),
            Action::EstimateSizes => self.estimate(ctx),
            Action::CancelEstimate => self.estimator.cancel(),
            Action::AlignSelected => self.align(ctx, false),
            Action::AlignAll => self.align(ctx, true),
            Action::AutoAll => self.auto_fix(ctx, true),
            Action::Piece(PieceAction::AutoFix) => self.auto_fix(ctx, false),
            Action::Piece(PieceAction::Replace) => {
                if let Some(cell) = self.sheet.selected().map(|p| (p.row, p.col)) {
                    self.start(ctx, Some(cell));
                }
            }
            Action::Piece(action) => self.act_piece(action),
            Action::UngroupAll => {
                if self.sheet.ungroup_all() {
                    self.say("All pairs split: every scan is single.", Tone::Ok);
                }
            }
            Action::TurnAll(degrees) => self.turn_all(degrees),
            Action::Straighten => self.straighten(ctx),
            Action::Borders(way) => self.sheet.step_borders(way),
            Action::FrameMode => self.canvas.set_framing(!self.canvas.framing),
            Action::TurnMode => self.canvas.set_turning(!self.canvas.turning),
            Action::Grid(on) => self.canvas.grid = on,
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::AddMany => self.start(ctx, None),
            Action::AddFolder => self.start_folder(ctx),
            Action::AddOne(row, col) => self.start(ctx, Some((row, col))),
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
                    self.say("Still loading the previous scans...", Tone::Plain);
                    return;
                }
                if self.sheet.pieces.is_empty() {
                    self.say("There are no scans to remove.", Tone::Plain);
                } else {
                    // no question asked (user 2026-12-18)
                    let count = self.sheet.pieces.len();
                    self.sheet.clear();
                    self.canvas.end_modes();
                    self.sidebar.export.take_dpi(None);
                    self.say(format!("Removed {count} scan(s)."), Tone::Ok);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_straighten(&ctx);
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
        match self.estimator.poll() {
            Some(Outcome::Done) => self.say("Sizes estimated. See the Export card.", Tone::Ok),
            // an export that started the stop has its own message
            Some(Outcome::Cancelled) => {
                if !self.exporter.busy() {
                    self.say("Estimate stopped.", Tone::Plain);
                }
            }
            Some(Outcome::Failed(text)) => self.say(text, Tone::Bad),
            None => {}
        }
        for event in self.aligner.poll() {
            self.aligned(event);
        }
        // Esc steps back in the Help window first (stop waiting for a key, leave the key list, close) and does
        // nothing else then (html 1020-1024)
        if self.help.open && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.help.escape();
        }
        // a key cap waits for its key: the key is for the cap, no shortcut may act on it
        let capturing = self.help.capturing();
        // Esc stops a running job (html: every long job)
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.exporter.busy() {
                self.exporter.cancel();
            }
            if self.estimator.busy() {
                self.estimator.cancel();
            }
            if self.aligner.busy() {
                self.aligner.cancel();
            }
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.dropped(&ctx, dropped);
        }
        // the grid cell under dragged files lights up; a drag sends no events while it moves
        let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
        let drag = hovering.then(|| cursor::position(&ctx)).flatten();
        if hovering {
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        // Ctrl+Z, unless a number is being typed
        let undo_key = !capturing
            && !ctx.text_edit_focused()
            && ui.input_mut(|i| {
                let m = i.modifiers;
                m.command && !m.shift && !m.alt && i.consume_key(egui::Modifiers::COMMAND, self.keys.get(Act::Undo))
            });
        if undo_key {
            self.undo();
        }
        // Ctrl+Y or Ctrl+Shift+Z (the redo key, or the undo key with Shift)
        let redo_key = !capturing
            && !ctx.text_edit_focused()
            && ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, self.keys.get(Act::Redo))
                    || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, self.keys.get(Act::Undo))
            });
        if redo_key {
            self.redo();
        }
        // `?` opens or closes the Help window, unless a number is being typed
        let help = self.keys.get(Act::Help);
        let help_key = !capturing
            && !ctx.text_edit_focused()
            && ui.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == help)
                        // `?` is Shift + `/` on some keyboards
                        || matches!(e, egui::Event::Key { key: egui::Key::Slash, pressed: true, repeat: false, modifiers, .. }
                            if modifiers.shift && help == egui::Key::Questionmark)
                })
            });
        if help_key {
            self.help.toggle();
        }

        // the sidebar key shows or hides the sidebar, unless a number is being typed, a job runs
        let side = self.keys.get(Act::Sidebar);
        let side_key = !capturing
            && !ctx.text_edit_focused()
            && !(self.aligner.busy() || self.exporter.busy())
            && ui.input(|i| {
                let m = i.modifiers;
                !(m.command || m.ctrl || m.alt) && i.events.iter().any(|e| matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == side))
            });
        if side_key {
            self.side_hidden = !self.side_hidden;
        }

        // Delete removes the selected piece (same as its Remove button, one undo step), unless a number is being
        // typed, a job runs, Help is open, a canvas mode is on, or the key was given to an action
        let taken = crate::keys::ALL.iter().any(|&act| self.keys.get(act) == egui::Key::Delete);
        let delete_key = !taken
            && !capturing
            && !self.help.open
            && !ctx.text_edit_focused()
            && !(self.aligner.busy() || self.exporter.busy() || self.loader.busy())
            && !(self.canvas.cropping || self.canvas.framing || self.canvas.turning || self.canvas.dragging())
            && self.sheet.sel.is_some()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete));
        if delete_key {
            if let Some(id) = self.sheet.sel {
                self.sheet.remove(id);
                self.dpi_from_scans();
            }
        }

        // order matters: the sidebar takes the left of the window, the stage gets what is left
        let locked = self.aligner.busy() || self.exporter.busy();
        let estimate_view = self.estimate_view();
        let look = sidebar::Look { status: &self.status, cropping: self.canvas.cropping, framing: self.canvas.framing, turning: self.canvas.turning, grid: self.canvas.grid, drag: drag.filter(|_| !locked), busy: locked, loading: self.loader.busy(), estimate: &estimate_view, keys: &self.keys };
        let action = if self.side_hidden {
            self.sidebar.forget_cells();
            None
        } else {
            self.sidebar.show(ui, &mut self.sheet, &look)
        };
        // side by side (design D58): the outlines would hide a gap between the scans, so they start off there
        self.sheet.butt = self.sidebar.align.butt;
        if self.sidebar.align.butt != self.was_butt {
            self.was_butt = self.sidebar.align.butt;
            self.canvas.outlines = !self.was_butt;
            // either way (design D81): the scans go back to the way they were loaded and the mode lays them out as a
            // fresh load, Auto-Fix All & Align after it when it runs after a load
            if !self.sheet.pieces.is_empty() {
                self.canvas.end_modes();
                self.sheet.refresh(self.was_butt);
                self.canvas.fit_wanted = true;
                if self.sheet.pieces.len() > 1 && self.sidebar.align.auto_load {
                    self.auto_fix(&ctx, true);
                } else {
                    self.say("Scans reset to as loaded. Undo brings them back.", Tone::Plain);
                }
            }
        }
        let working = self.working();
        // not while Help is open: the click that closes it, the wheel and the keys must not reach the canvas behind it
        let free = working.is_none() && !capturing && !self.help.open;
        let dropping = hovering && working.is_none() && !self.loader.busy();
        self.help.settings_changed = self.saver.changed();
        let (card, stop) = stage::show(ui, &mut self.canvas, &mut self.sheet, free, &self.sidebar.export.effective(), dropping, &mut self.help, working.as_deref(), &mut self.keys, &mut self.side_hidden);
        if stop {
            // only one of the two runs; a flag set on the idle one is cleared at its next start
            self.aligner.cancel();
            self.exporter.cancel();
        }
        if self.help.take_changed() {
            self.save_keys();
        }
        if self.help.take_reset_settings() {
            // the file name belongs to the job, not to the settings
            let name = std::mem::take(&mut self.sidebar.export.name);
            self.sidebar.export = crate::export::plan::Settings::new();
            self.sidebar.export.name = name;
            self.sidebar.align = crate::align::Params::default();
            // back in the Overlap mode: side by side holds the number at 0
            if self.sheet.overlap == 0.0 {
                self.sheet.overlap = self.sheet.kept_overlap;
            }
            // the reset is not a mode switch: the scans stay as they lie (no fresh layout, no Auto-Fix); outlines as in Overlap
            if self.was_butt {
                self.was_butt = false;
                self.canvas.outlines = true;
            }
            self.dpi_from_scans();
        }
        // a slider drag changes the value every frame: write when the pointer is up
        if !ui.input(|i| i.pointer.any_down()) {
            if let Err(why) = self.saver.sync(&self.sidebar.export, &self.sidebar.align) {
                self.say(format!("Could not save the settings: {why}"), Tone::Bad);
            }
        }
        if let Some(text) = self.canvas.fin.take_error() {
            self.say(text, Tone::Bad);
        }
        if let Some(action) = action {
            self.act(&ctx, action);
        }
        match card {
            Some(stage::CardPick::Files) => self.start(&ctx, None),
            Some(stage::CardPick::Folder) => self.start_folder(&ctx),
            None => {}
        }
    }
}
