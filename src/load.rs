//! Loads scan files on a worker thread, so the window stays alive while big files decode.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::thread;

use eframe::egui;

use crate::io::decode::{self, Scan};
use crate::model::natsort;

/// What a load fills.
#[derive(Clone, Copy)]
pub enum Target {
    /// The empty cells in reading order, at most this many scans.
    Many(usize),
    /// One scan into the empty cell (row, column).
    Cell(usize, usize),
}

pub enum Event {
    /// What the worker is doing now.
    Working(String),
    /// One decoded scan: file name and pixels.
    Scan(String, Scan),
    /// The worker is done. `problems` are messages for the user.
    Done { target: Target, skipped: usize, problems: Vec<String> },
}

pub struct Loader {
    rx: Option<Receiver<Event>>,
}

impl Loader {
    pub fn new() -> Self {
        Self { rx: None }
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Shows the file dialog (on the worker thread), then loads what was picked.
    pub fn pick(&mut self, ctx: &egui::Context, target: Target) {
        self.spawn(ctx, target, None);
    }

    /// Loads these files.
    pub fn load(&mut self, ctx: &egui::Context, target: Target, paths: Vec<PathBuf>) {
        self.spawn(ctx, target, Some(paths));
    }

    /// Events since the last call, oldest first.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let Some(rx) = &self.rx else {
            return events;
        };
        let mut finished = false;
        loop {
            match rx.try_recv() {
                Ok(event) => {
                    finished |= matches!(event, Event::Done { .. });
                    events.push(event);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            self.rx = None;
        }
        events
    }

    fn spawn(&mut self, ctx: &egui::Context, target: Target, paths: Option<Vec<PathBuf>>) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let paths = paths.unwrap_or_else(|| {
                let dialog = rfd::FileDialog::new().add_filter("Scans", &["png", "jpg", "jpeg"]);
                match target {
                    Target::Many(_) => dialog.set_title("Add scans").pick_files().unwrap_or_default(),
                    Target::Cell(..) => dialog.set_title("Add scan").pick_file().into_iter().collect(),
                }
            });
            run(&tx, &ctx, paths, target);
        });
    }
}

fn run(tx: &Sender<Event>, ctx: &egui::Context, mut paths: Vec<PathBuf>, target: Target) {
    let send = |event: Event| {
        let _ = tx.send(event);
        ctx.request_repaint();
    };
    let room = match target {
        Target::Many(room) => room,
        Target::Cell(..) => 1,
    };
    let given = paths.len();
    let first = paths.first().map(|p| file_name(p));
    paths.retain(|p| is_scan(p));
    let mut problems = Vec::new();
    if given > 0 && paths.is_empty() {
        problems.push(match (target, first) {
            (Target::Cell(..), Some(name)) => format!("Can't open \"{name}\". Use PNG or JPG."),
            _ => "No image files found. Use PNG or JPG.".to_string(),
        });
    }
    paths.sort_by(|a, b| natsort::compare(&file_name(a), &file_name(b)));
    let skipped = paths.len().saturating_sub(room);
    paths.truncate(room);
    for path in paths {
        let name = file_name(&path);
        send(Event::Working(format!("Loading {name}...")));
        match decode::open(&path) {
            Ok(scan) => send(Event::Scan(name, scan)),
            Err(message) => problems.push(message),
        }
    }
    send(Event::Done { target, skipped, problems });
}

/// True for the file types that can be loaded.
pub fn is_scan(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}
