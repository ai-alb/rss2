//! The loaded scans and their grid.

use std::collections::HashMap;
use std::sync::Arc;

use super::grid::{self, MAX_SCANS};
use super::piece::Piece;
use crate::io::decode::Scan;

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
}

impl Sheet {
    pub fn new() -> Self {
        Self { pieces: Vec::new(), images: HashMap::new(), rows: 1, cols: 2, overlap: 10.0, sel: None, next_id: 1 }
    }

    /// How many more scans fit.
    pub fn room(&self) -> usize {
        MAX_SCANS.saturating_sub(self.pieces.len())
    }

    /// Puts the scans, in the given order, into the empty cells row by row. Returns how many did not fit.
    pub fn add_many(&mut self, scans: Vec<(String, Scan)>) -> usize {
        let take = scans.len().min(self.room());
        let skipped = scans.len() - take;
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

    /// Removes every scan. The rough overlap stays.
    pub fn clear(&mut self) {
        self.pieces.clear();
        self.images.clear();
        self.sel = None;
        self.rows = 1;
        self.cols = 2;
    }
}
