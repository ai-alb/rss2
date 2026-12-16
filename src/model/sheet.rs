//! The loaded scans and their grid.

use std::collections::HashMap;
use std::sync::Arc;

use super::grid::{self, MAX_SCANS};
use super::piece::Piece;
use super::undo::History;
use crate::io::decode::Scan;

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
}

impl Sheet {
    pub fn new() -> Self {
        Self { pieces: Vec::new(), images: HashMap::new(), rows: 1, cols: 2, overlap: 10.0, sel: None, next_id: 1, history: History::new() }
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

    fn remember(&mut self, label: &'static str) {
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
    }
}
