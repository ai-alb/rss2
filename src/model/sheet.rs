//! The loaded scans and their grid.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::crop::Side;
use super::frame::Frame;
use super::grid::{self, MAX_SCANS};
use super::piece::{Bounds, Crop, Piece};
use super::undo::History;
use super::unit;
use crate::io::decode::Scan;

/// Edits of the same kind to the same piece this close together share one undo step (html `pushUndoOnce`).
const MERGE: Duration = Duration::from_millis(600);

/// Undo goes back over this many seam fits with the scans as they were before. Older steps bring back
/// the positions only, so that their full-size scans do not stay in memory.
const KEEP_UNBENT: usize = 5;

/// What undo brings back. The pixels are shared with the sheet, not copied.
struct Snapshot {
    pieces: Vec<Piece>,
    images: HashMap<u32, Arc<Scan>>,
    rows: usize,
    cols: usize,
    sel: Option<u32>,
    turned: bool,
    frame: Frame,
}

pub struct Sheet {
    pub pieces: Vec<Piece>,
    /// Pixels of each piece, by piece id.
    pub images: HashMap<u32, Arc<Scan>>,
    pub rows: usize,
    pub cols: usize,
    /// Overlap in percent that the grid layout assumes between neighbours.
    pub overlap: f64,
    /// Side by side mode (set by the app each frame, not part of undo): scans lie against the top left corner of
    /// their cell, new scans flow into one line (design D64).
    pub butt: bool,
    /// The selected piece.
    pub sel: Option<u32>,
    /// The whole layout was turned 180 degrees.
    pub turned: bool,
    /// Margins that grow or cut the output canvas (`model/frame.rs`).
    pub frame: Frame,
    /// Seconds the last Auto-Fix & Align took (html `alignSecs`); not part of undo.
    pub align_secs: Option<f64>,
    next_id: u32,
    history: History<Snapshot>,
    /// Steps that undo took back, newest last; a new change drops them.
    redo: Vec<(&'static str, Snapshot)>,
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
            butt: false,
            sel: None,
            turned: false,
            frame: Frame::default(),
            align_secs: None,
            next_id: 1,
            history: History::new(),
            redo: Vec::new(),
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
        // a cell past the grid (design D62) makes the grid bigger; an empty row or column closes up (design D63)
        (self.rows, self.cols) = grid::compact(&mut self.pieces);
        unit::heal(&mut self.pieces);
    }

    /// Side by side (design D62): the piece is forced into a cell and the others rearrange. All scans on one row
    /// (or column) and the cell on that line: the piece takes that place in the line, the others shift along, the
    /// line has no gaps. Any other case: a piece in the cell takes the old cell. Then every visible piece goes to
    /// its cell, so the scans touch.
    pub fn move_cell_flow(&mut self, id: u32, row: usize, col: usize) {
        let Some(at) = self.pieces.iter().position(|p| p.id == id) else {
            return;
        };
        let old = (self.pieces[at].row, self.pieces[at].col);
        if old == (row, col) {
            return;
        }
        let in_row = row == old.0 && self.pieces.iter().all(|p| p.row == old.0);
        let in_col = col == old.1 && self.pieces.iter().all(|p| p.col == old.1);
        if !in_row && !in_col {
            self.move_cell(id, row, col);
            self.place_all();
            return;
        }
        self.remember("move cell");
        let along = |c: (usize, usize)| if in_row { c.1 } else { c.0 };
        let mut order: Vec<usize> = (0..self.pieces.len()).filter(|&i| i != at).collect();
        order.sort_by_key(|&i| along((self.pieces[i].row, self.pieces[i].col)));
        order.insert(along((row, col)).min(order.len()), at);
        for (k, &i) in order.iter().enumerate() {
            let p = &mut self.pieces[i];
            if in_row {
                p.col = k;
            } else {
                p.row = k;
            }
        }
        (self.rows, self.cols) = grid::compact(&mut self.pieces);
        unit::heal(&mut self.pieces);
        self.place_all();
    }

    /// Every visible piece goes to the place its cell has in the grid layout (design D61, D62).
    fn place_all(&mut self) {
        for i in 0..self.pieces.len() {
            if !self.pieces[i].visible {
                continue;
            }
            let at = self.home(i);
            let p = &mut self.pieces[i];
            (p.x, p.y) = at;
            p.laid = p.image_centre();
            p.warn = false;
        }
    }

    /// Where the grid layout puts piece `i`: the middle of its cell, in Side by side its top left corner (design D64).
    fn home(&self, i: usize) -> (f64, f64) {
        let p = &self.pieces[i];
        if self.butt {
            grid::corner_centre(&self.pieces, self.rows, self.cols, self.overlap, p)
        } else {
            grid::cell_centre(&self.pieces, self.rows, self.cols, self.overlap, (p.row, p.col))
        }
    }

    /// Side by side (design D64): `Some(true)` when the scans lie on one row (or there are none), `Some(false)` when
    /// they lie on one column, `None` when they form a grid.
    fn line_axis(&self) -> Option<bool> {
        let Some(first) = self.pieces.first() else {
            return Some(true);
        };
        if self.pieces.iter().all(|p| p.row == first.row) {
            Some(true)
        } else if self.pieces.iter().all(|p| p.col == first.col) {
            Some(false)
        } else {
            None
        }
    }

    /// Side by side: pieces that lie off their cell (left there by the Overlap mode, say) go back to it, touching.
    /// One undo step, none when nothing moves. Called when the mode is switched on and before an export.
    pub fn settle(&mut self) {
        let off = (0..self.pieces.len()).any(|i| {
            let p = &self.pieces[i];
            let (x, y) = self.home(i);
            p.visible && ((p.x - x).abs() > 0.01 || (p.y - y).abs() > 0.01)
        });
        if off {
            self.remember("side by side");
            self.place_all();
        }
    }

    /// Side by side was switched on (design D64): scans that lie on a grid flow into one row, in cell order, touching.
    /// A row or a column stays as it is but settles on its cells. One undo step.
    pub fn flow_line(&mut self) {
        if self.pieces.len() < 2 {
            return;
        }
        if self.line_axis().is_some() {
            self.settle();
            return;
        }
        self.remember("side by side");
        let mut order: Vec<usize> = (0..self.pieces.len()).collect();
        order.sort_by_key(|&i| (self.pieces[i].row, self.pieces[i].col));
        for (k, &i) in order.iter().enumerate() {
            self.pieces[i].row = 0;
            self.pieces[i].col = k;
        }
        (self.rows, self.cols) = grid::compact(&mut self.pieces);
        unit::heal(&mut self.pieces);
        self.place_all();
    }

    /// Side by side (design D61, D63): after a drag the piece takes the place nearest to where it lies (`snap.rs`):
    /// a cell, where a piece already there takes its old cell, or a new row or column beside the other scans. Empty
    /// rows and columns close up, and every visible piece goes to its cell, so the scans touch. No undo step of its
    /// own: the drag took one. A pair of continuing scans (design D68) is dropped as one unit.
    pub fn snap_to_cell(&mut self, id: u32) {
        (self.rows, self.cols) = unit::drop_unit(&mut self.pieces, id, self.overlap);
        self.place_all();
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
        // Side by side: the others close up or make room at once (review R44)
        if self.butt {
            self.place_all();
        }
    }

    /// Sets one side of the piece's crop; changes close together share one undo step.
    pub fn set_crop(&mut self, id: u32, side: Side, value: f64) {
        if !self.pieces.iter().any(|p| p.id == id) {
            return;
        }
        self.remember_once(id, "crop", "crop");
        if let Some(p) = self.piece_mut(id) {
            p.set_crop_side(side, value);
        }
    }

    pub fn reset_crop(&mut self, id: u32) {
        if !self.pieces.iter().any(|p| p.id == id) {
            return;
        }
        self.remember("reset crop");
        if let Some(p) = self.piece_mut(id) {
            p.recrop(Crop::default());
        }
    }

    /// Copies the piece's crop to all others. False when there is no other piece.
    pub fn apply_crop_all(&mut self, id: u32) -> bool {
        let Some(crop) = self.pieces.iter().find(|p| p.id == id).map(|p| p.crop) else {
            return false;
        };
        if self.pieces.len() < 2 {
            return false;
        }
        self.remember("apply crop to all");
        for p in self.pieces.iter_mut().filter(|p| p.id != id) {
            p.recrop(Crop::default());
            p.set_crop_side(Side::Left, f64::from(crop.l));
            p.set_crop_side(Side::Right, f64::from(crop.r));
            p.set_crop_side(Side::Top, f64::from(crop.t));
            p.set_crop_side(Side::Bottom, f64::from(crop.b));
        }
        true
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
        (self.rows, self.cols) = grid::compact(&mut self.pieces);
        unit::heal(&mut self.pieces);
        if self.butt {
            self.place_all();
        }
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
        // an empty row or column is gone before the new scans take the free cells (design D63)
        (self.rows, self.cols) = grid::compact(&mut self.pieces);
        // Side by side (design D64): the new scans follow the row (or column) the scans lie on, touching
        if let (true, Some(along_row)) = (self.butt, self.line_axis()) {
            let have = self.pieces.len();
            for (k, (name, scan)) in scans.into_iter().take(take).enumerate() {
                let (row, col) = if along_row { (0, have + k) } else { (have + k, 0) };
                self.rows = self.rows.max(row + 1);
                self.cols = self.cols.max(col + 1);
                self.place(name, scan, row, col);
            }
            (self.rows, self.cols) = grid::compact(&mut self.pieces);
            self.place_all();
            return skipped;
        }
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
        (self.rows, self.cols) = grid::compact(&mut self.pieces);
        skipped
    }

    /// The piece in the cell (row, column).
    pub fn at_cell(&self, row: usize, col: usize) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.row == row && p.col == col)
    }

    /// Puts one scan into the cell (row, column). A piece already there gets the new image and keeps
    /// its place. False when the cell is empty and the sheet is full.
    pub fn add_at(&mut self, name: String, scan: Scan, row: usize, col: usize) -> bool {
        if let Some(at) = self.pieces.iter().position(|p| p.row == row && p.col == col) {
            self.remember("replace image");
            self.replace(at, name, scan);
            return true;
        }
        if self.room() == 0 {
            return false;
        }
        self.remember("add scan");
        self.rows = self.rows.max(row + 1);
        self.cols = self.cols.max(col + 1);
        self.place(name, scan, row, col);
        true
    }

    /// Swaps the image of the piece at `at` for this scan, at the same drawing position, and selects it.
    fn replace(&mut self, at: usize, name: String, scan: Scan) {
        let id = self.next_id;
        self.next_id += 1;
        let old = &self.pieces[at];
        let mut piece = Piece::new(id, name, scan.w, scan.h, old.row, old.col);
        piece.inherit(old);
        let gone = old.id;
        self.images.remove(&gone);
        self.pieces[at] = piece;
        self.images.insert(id, Arc::new(scan));
        self.sel = Some(id);
    }

    /// Adds the piece where the grid layout puts its cell, and selects it.
    fn place(&mut self, name: String, scan: Scan, row: usize, col: usize) {
        let id = self.next_id;
        self.next_id += 1;
        self.pieces.push(Piece::new(id, name, scan.w, scan.h, row, col));
        // the piece counts in its own column width and row height, so it goes in first
        let (x, y) = self.home(self.pieces.len() - 1);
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
            let at = self.home(i);
            let p = &mut self.pieces[i];
            (p.x, p.y) = at;
            p.laid = p.image_centre();
            p.score = None;
            p.warn = false;
        }
    }

    /// Takes the reshaped copy of a piece's scan (seam fit). It has the same size as the one it replaces.
    pub fn set_reshaped(&mut self, id: u32, scan: Arc<Scan>) {
        if let Some(slot) = self.images.get_mut(&id) {
            *slot = scan;
            self.drop_old_pixels();
        }
    }

    /// Past `KEEP_UNBENT` seam fits, undo steps share the scan of the newer state. A removed or replaced
    /// piece has no newer scan under its id, so its step keeps its own.
    fn drop_old_pixels(&mut self) {
        let mut newer = self.images.clone();
        let mut fits = 0;
        for step in self.history.newest_first() {
            let differs = step.images.iter().any(|(id, a)| newer.get(id).is_some_and(|n| !Arc::ptr_eq(a, n)));
            if differs && fits < KEEP_UNBENT {
                fits += 1;
            } else if differs {
                for (id, a) in &mut step.images {
                    if let Some(n) = newer.get(id) {
                        a.clone_from(n);
                    }
                }
            }
            newer.extend(step.images.iter().map(|(&id, a)| (id, Arc::clone(a))));
        }
    }

    /// Takes back the last change and returns its name. The rough overlap stays as it is.
    pub fn undo(&mut self) -> Option<&'static str> {
        self.once = None;
        let (label, before) = self.history.pop()?;
        let now = self.snapshot();
        self.redo.push((label, now));
        self.restore(before);
        Some(label)
    }

    /// Brings back the change that undo took back last, and returns its name.
    pub fn redo(&mut self) -> Option<&'static str> {
        self.once = None;
        let (label, after) = self.redo.pop()?;
        let now = self.snapshot();
        self.history.push(label, now);
        self.restore(after);
        Some(label)
    }

    /// What `undo` would take back.
    pub fn undo_label(&self) -> Option<&'static str> {
        self.history.label()
    }

    /// What `redo` would bring back.
    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|&(label, _)| label)
    }

    /// Remembers the state as it is now, before a change that gets its own undo step called `label`.
    /// A new change ends the redo steps.
    pub fn remember(&mut self, label: &'static str) {
        self.once = None;
        self.redo.clear();
        let state = self.snapshot();
        self.history.push(label, state);
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pieces: self.pieces.clone(),
            images: self.images.clone(),
            rows: self.rows,
            cols: self.cols,
            sel: self.sel,
            turned: self.turned,
            frame: self.frame,
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.pieces = s.pieces;
        self.images = s.images;
        self.rows = s.rows;
        self.cols = s.cols;
        self.sel = s.sel;
        self.turned = s.turned;
        self.frame = s.frame;
    }

    /// Removes every scan and the undo steps (this cannot be undone). The rough overlap stays.
    pub fn clear(&mut self) {
        self.pieces.clear();
        self.images.clear();
        self.sel = None;
        self.turned = false;
        self.frame = Frame::default();
        self.rows = 1;
        self.cols = 2;
        self.history.clear();
        self.redo.clear();
        self.once = None;
    }
}
