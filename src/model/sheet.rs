//! The loaded scans and their grid.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::grid::{self, MAX_SCANS};
use super::piece::{Bounds, Piece};
use super::undo::History;
use crate::io::decode::Scan;

/// Edits of the same kind to the same piece this close together share one undo step (html `pushUndoOnce`).
const MERGE: Duration = Duration::from_millis(600);

/// What undo brings back. The pixels are shared with the sheet, not copied.
struct Snapshot {
    pieces: Vec<Piece>,
    images: HashMap<u32, Arc<Scan>>,
    rows: usize,
    cols: usize,
    sel: Option<u32>,
}

pub struct Sheet {
    pub pieces: Vec<Piece>,
    /// Pixels of each piece, by piece id.
    pub images: HashMap<u32, Arc<Scan>>,
    pub rows: usize,
    pub cols: usize,
    /// Overlap in percent that the grid layout assumes between neighbours.
    pub overlap: f64,
    /// The selected piece.
    pub sel: Option<u32>,
    next_id: u32,
    history: History<Snapshot>,
    /// The last merging edit: piece, kind, time.
    once: Option<(u32, &'static str, Instant)>,
}

impl Sheet {
    pub fn new() -> Self {
        Self {
            pieces: Vec::new(),
            images: HashMap::new(),
            rows: 1,
            cols: 2,
            overlap: 10.0,
            sel: None,
            next_id: 1,
            history: History::new(),
            once: None,
        }
    }

    /// The piece with this id.
    pub fn piece_mut(&mut self, id: u32) -> Option<&mut Piece> {
        self.pieces.iter_mut().find(|p| p.id == id)
    }

    /// The selected piece.
    pub fn selected(&self) -> Option<&Piece> {
        self.pieces.iter().find(|p| Some(p.id) == self.sel)
    }

    /// Moves the piece to the cell; a piece already there takes its old cell.
    pub fn move_cell(&mut self, id: u32, row: usize, col: usize) {
        let Some(at) = self.pieces.iter().position(|p| p.id == id) else {
            return;
        };
        let old = (self.pieces[at].row, self.pieces[at].col);
        if old == (row, col) {
            return;
        }
        self.remember("move cell");
        if let Some(other) = self.pieces.iter_mut().find(|p| p.row == row && p.col == col) {
            (other.row, other.col) = old;
        }
        (self.pieces[at].row, self.pieces[at].col) = (row, col);
    }

    /// Turns the piece by `degrees`, clockwise.
    pub fn turn(&mut self, id: u32, degrees: f64, label: &'static str) {
        if !self.pieces.iter().any(|p| p.id == id) {
            return;
        }
        self.remember(label);
        if let Some(p) = self.piece_mut(id) {
            p.rot += degrees;
            p.warn = false;
        }
    }

    /// Draws the piece over all others (`front`) or under them. Returns its cell.
    pub fn restack(&mut self, id: u32, front: bool) -> Option<(usize, usize)> {
        let at = self.pieces.iter().position(|p| p.id == id)?;
        self.remember(if front { "bring to front" } else { "send to back" });
        let p = self.pieces.remove(at);
        let cell = (p.row, p.col);
        if front {
            self.pieces.push(p);
        } else {
            self.pieces.insert(0, p);
        }
        Some(cell)
    }

    pub fn set_visible(&mut self, id: u32, visible: bool) {
        if !self.pieces.iter().any(|p| p.id == id) {
            return;
        }
        self.remember("toggle visibility");
        if let Some(p) = self.piece_mut(id) {
            p.visible = visible;
        }
    }

    /// Takes the piece off the sheet (undo brings it back). The first piece is selected next.
    pub fn remove(&mut self, id: u32) {
        if !self.pieces.iter().any(|p| p.id == id) {
            return;
        }
        self.remember("remove piece");
        self.pieces.retain(|p| p.id != id);
        self.images.remove(&id);
        self.sel = self.pieces.first().map(|p| p.id);
        (self.rows, self.cols) = grid::trimmed(&self.pieces);
    }

    /// The box round the visible pieces.
    pub fn bounds(&self) -> Option<Bounds> {
        let mut found: Option<Bounds> = None;
        for p in self.pieces.iter().filter(|p| p.visible) {
            for (x, y) in p.corners() {
                found = Some(match found {
                    None => Bounds { min_x: x, min_y: y, max_x: x, max_y: y },
                    Some(b) => Bounds { min_x: b.min_x.min(x), min_y: b.min_y.min(y), max_x: b.max_x.max(x), max_y: b.max_y.max(y) },
                });
            }
        }
        found
    }

    /// The piece under a sheet point: the selected one first, else the topmost visible one.
    pub fn hit(&self, x: f64, y: f64) -> Option<u32> {
        let selected = self.pieces.iter().find(|p| Some(p.id) == self.sel);
        if let Some(p) = selected {
            if p.visible && p.contains(x, y) {
                return Some(p.id);
            }
        }
        self.pieces.iter().rev().find(|p| p.visible && p.contains(x, y)).map(|p| p.id)
    }

    /// Selects the next (`step` 1) or previous (-1) piece in drawing order, wrapping round.
    pub fn select_step(&mut self, step: isize) {
        let n = self.pieces.len();
        if n == 0 {
            return;
        }
        let at = self.pieces.iter().position(|p| Some(p.id) == self.sel);
        let next = match at {
            None if step > 0 => 0,
            None => n - 1,
            Some(i) => (i as isize + step).rem_euclid(n as isize) as usize,
        };
        self.sel = Some(self.pieces[next].id);
    }

    /// Like `remember`, but edits of the same `kind` to the same piece within 600 ms share one step.
    pub fn remember_once(&mut self, id: u32, kind: &'static str, label: &'static str) {
        let now = Instant::now();
        if let Some((last_id, last_kind, at)) = self.once {
            if last_id == id && last_kind == kind && now.duration_since(at) < MERGE {
                self.once = Some((id, kind, now));
                return;
            }
        }
        self.remember(label);
        self.once = Some((id, kind, now));
    }

    /// How many more scans fit.
    pub fn room(&self) -> usize {
        MAX_SCANS.saturating_sub(self.pieces.len())
    }

    /// Puts the scans, in the given order, into the empty cells row by row. Returns how many did not fit.
    pub fn add_many(&mut self, scans: Vec<(String, Scan)>) -> usize {
        let take = scans.len().min(self.room());
        let skipped = scans.len() - take;
        if take == 0 {
            return skipped;
        }
        self.remember("add scans");
        let (rows, cols) = grid::grown(self.pieces.len() + take, self.rows, self.cols);
        self.rows = rows;
        self.cols = cols;
        let mut free = grid::free_cells(&self.pieces, rows, cols).into_iter();
        for (name, scan) in scans.into_iter().take(take) {
            let Some((row, col)) = free.next() else {
                break;
            };
            self.place(name, scan, row, col);
        }
        let (rows, cols) = grid::trimmed(&self.pieces);
        self.rows = rows;
        self.cols = cols;
        skipped
    }

    /// Puts one scan into the empty cell (row, column). False when the cell is taken or the sheet is full.
    pub fn add_at(&mut self, name: String, scan: Scan, row: usize, col: usize) -> bool {
        if self.room() == 0 || self.pieces.iter().any(|p| p.row == row && p.col == col) {
            return false;
        }
        self.remember("add scan");
        self.rows = self.rows.max(row + 1);
        self.cols = self.cols.max(col + 1);
        self.place(name, scan, row, col);
        true
    }

    /// Adds the piece where the grid layout puts its cell, and selects it.
    fn place(&mut self, name: String, scan: Scan, row: usize, col: usize) {
        let id = self.next_id;
        self.next_id += 1;
        self.pieces.push(Piece::new(id, name, scan.w, scan.h, row, col));
        // the piece counts in its own column width and row height, so it goes in first
        let (x, y) = grid::cell_centre(&self.pieces, self.rows, self.cols, self.overlap, (row, col));
        if let Some(p) = self.pieces.last_mut() {
            p.x = x;
            p.y = y;
            p.laid = (x, y);
        }
        self.images.insert(id, Arc::new(scan));
        self.sel = Some(id);
    }

    /// Moves every piece back to where the grid layout puts it and forgets alignment results.
    /// Rotation and crop are kept.
    pub fn reset_layout(&mut self) {
        if self.pieces.is_empty() {
            return;
        }
        self.remember("reset layout");
        for i in 0..self.pieces.len() {
            let cell = (self.pieces[i].row, self.pieces[i].col);
            let at = grid::cell_centre(&self.pieces, self.rows, self.cols, self.overlap, cell);
            let p = &mut self.pieces[i];
            (p.x, p.y) = at;
            p.laid = at;
            p.score = None;
            p.warn = false;
        }
    }

    /// Takes back the last change and returns its name. The rough overlap stays as it is.
    pub fn undo(&mut self) -> Option<&'static str> {
        self.once = None;
        let (label, s) = self.history.pop()?;
        self.pieces = s.pieces;
        self.images = s.images;
        self.rows = s.rows;
        self.cols = s.cols;
        self.sel = s.sel;
        Some(label)
    }

    /// What `undo` would take back.
    pub fn undo_label(&self) -> Option<&'static str> {
        self.history.label()
    }

    /// Remembers the state as it is now, before a change that gets its own undo step called `label`.
    pub fn remember(&mut self, label: &'static str) {
        self.once = None;
        let state = Snapshot {
            pieces: self.pieces.clone(),
            images: self.images.clone(),
            rows: self.rows,
            cols: self.cols,
            sel: self.sel,
        };
        self.history.push(label, state);
    }

    /// Removes every scan and the undo steps (this cannot be undone). The rough overlap stays.
    pub fn clear(&mut self) {
        self.pieces.clear();
        self.images.clear();
        self.sel = None;
        self.rows = 1;
        self.cols = 2;
        self.history.clear();
        self.once = None;
    }
}
