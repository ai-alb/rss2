//! Side by side layout on the sheet: moving a scan to a cell, placing every scan on its cell, settling the scans when
//! the mode is switched on, dropping a scan after a drag (designs D61 to D75). Split from `sheet.rs` (review R38).

use std::sync::Arc;

use super::frame::Frame;
use super::grid;
use super::piece::Crop;
use super::sheet::Sheet;
use super::unit;

impl Sheet {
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
    pub(super) fn place_all(&mut self) {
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
    pub(super) fn home(&self, i: usize) -> (f64, f64) {
        let p = &self.pieces[i];
        if self.butt {
            grid::corner_centre(&self.pieces, self.rows, self.cols, self.overlap, p)
        } else {
            grid::cell_centre(&self.pieces, self.rows, self.cols, self.overlap, (p.row, p.col))
        }
    }

    /// Side by side (design D64): `Some(true)` when the scans lie on one row (or there are none), `Some(false)` when
    /// they lie on one column, `None` when they form a grid.
    pub(super) fn line_axis(&self) -> Option<bool> {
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

    /// Side by side was switched on (design D75): the layout stays as it is, one row, one column or a grid; the cells
    /// do not change. Scans that lie off their cell go back to it, touching. One undo step, none when nothing moves.
    pub fn start_side_by_side(&mut self) {
        if self.pieces.len() >= 2 {
            self.settle();
        }
    }

    /// The mode was switched (design D81): every scan goes back to the way it was loaded (no turn, no tilt, no crop,
    /// visible, no group, the pixels before any seam fit) in load order, and the mode lays them out as a fresh
    /// load: Side by side on one row, touching, Overlap on the provisional grid. One undo step, none without scans.
    pub fn refresh(&mut self, butt: bool) {
        if self.pieces.is_empty() {
            return;
        }
        self.remember("fresh layout");
        self.butt = butt;
        self.turned = false;
        self.frame = Frame::default();
        self.pieces.sort_by_key(|p| p.id);
        let n = self.pieces.len();
        let (rows, cols) = if butt { (1, n) } else { grid::provisional(n) };
        (self.rows, self.cols) = (rows, cols);
        for (k, p) in self.pieces.iter_mut().enumerate() {
            (p.row, p.col) = (k / cols, k % cols);
            p.rot = 0.0;
            p.crop = Crop::default();
            p.visible = true;
            p.group = None;
            p.score = None;
            p.warn = false;
            if let Some(scan) = self.originals.get(&p.id) {
                (p.w, p.h) = (scan.w, scan.h);
                self.images.insert(p.id, Arc::clone(scan));
            }
        }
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
}
