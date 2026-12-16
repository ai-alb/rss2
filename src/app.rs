//! The application state and the frame layout: header, sidebar, stage.

use std::path::PathBuf;

use eframe::egui;

use crate::io::decode::Scan;
use crate::load::{Event, Loader};
use crate::model::grid::MAX_SCANS;
use crate::model::sheet::Sheet;
use crate::ui::sidebar::{Status, Tone};
use crate::ui::{header, sidebar, stage};

pub struct App {
    sidebar: sidebar::Sidebar,
    sheet: Sheet,
    loader: Loader,
    /// Scans of the running load, added to the sheet together when it is done.
    pending: Vec<(String, Scan)>,
    /// The line under the Scans card.
    status: Status,
}

impl App {
    pub fn new() -> Self {
        Self {
            sidebar: sidebar::Sidebar::new(),
            sheet: Sheet::new(),
            loader: Loader::new(),
            pending: Vec::new(),
            status: Status { text: String::new(), tone: Tone::Plain },
        }
    }

    /// Starts a load: `paths` are dropped files, `None` opens the file dialog.
    fn start(&mut self, ctx: &egui::Context, paths: Option<Vec<PathBuf>>) {
        if self.loader.busy() {
            self.status = Status { text: "Still loading the previous scans...".to_string(), tone: Tone::Plain };
            return;
        }
        let room = self.sheet.room();
        if room == 0 {
            self.status = Status { text: format!("The sheet already holds {MAX_SCANS} scans. Remove some first."), tone: Tone::Bad };
            return;
        }
        match paths {
            Some(paths) => self.loader.load(ctx, room, paths),
            None => self.loader.pick(ctx, room),
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Working(text) => self.status = Status { text, tone: Tone::Plain },
            Event::Scan(name, scan) => self.pending.push((name, scan)),
            Event::Done { skipped, problems } => {
                let scans = std::mem::take(&mut self.pending);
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
                self.sheet.add_many(scans);
                let tone = if skipped > 0 || bad > 0 { Tone::Bad } else { Tone::Ok };
                self.status = Status { text: parts.join(" "), tone };
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        for event in self.loader.poll() {
            self.handle(event);
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.start(&ctx, Some(dropped));
        }

        // order matters: the header spans the window, the sidebar takes the left of what is under it
        header::show(ui);
        let add = self.sidebar.show(ui, &mut self.sheet, &self.status);
        let clicked = stage::show(ui, self.sheet.pieces.is_empty());
        if add || clicked {
            self.start(&ctx, None);
        }
    }
}
