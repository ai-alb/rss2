//! The grid of cells: how big it is and where each cell puts its piece.

use super::piece::Piece;

pub const MAX_SCANS: usize = 36;

/// Provisional (rows, columns) for `n` scans; Auto-Fix finds the real grid from the pictures.
pub fn provisional(n: usize) -> (usize, usize) {
    if n <= 3 {
        return (1, n);
    }
    let mut cols = 1;
    while cols * cols < n {
        cols += 1;
    }
    (n.div_ceil(cols), cols)
}

/// The grid to use when the sheet will hold `n` scans: never smaller than the current one.
pub fn grown(n: usize, rows: usize, cols: usize) -> (usize, usize) {
    let (r, c) = provisional(n);
    let (mut r, mut c) = (r.max(rows).max(1), c.max(cols).max(1));
    while r * c < n {
        if c <= r {
            c += 1;
        } else {
            r += 1;
        }
    }
    (r, c)
}

/// The smallest grid that holds `pieces`; an empty sheet shows one row of two cells.
pub fn trimmed(pieces: &[Piece]) -> (usize, usize) {
    if pieces.is_empty() {
        return (1, 2);
    }
    let rows = pieces.iter().map(|p| p.row + 1).max().unwrap_or(1);
    let cols = pieces.iter().map(|p| p.col + 1).max().unwrap_or(1);
    (rows, cols)
}

/// Closes the gaps (design D63): the rows and columns that hold a piece are renumbered 0, 1, 2 without a hole,
/// so an empty row or column is gone. Only the cell numbers change. Returns the new (rows, columns), as `trimmed`.
pub fn compact(pieces: &mut [Piece]) -> (usize, usize) {
    let mut rows: Vec<usize> = pieces.iter().map(|p| p.row).collect();
    let mut cols: Vec<usize> = pieces.iter().map(|p| p.col).collect();
    rows.sort_unstable();
    rows.dedup();
    cols.sort_unstable();
    cols.dedup();
    for p in pieces.iter_mut() {
        p.row = rows.binary_search(&p.row).unwrap_or(0);
        p.col = cols.binary_search(&p.col).unwrap_or(0);
    }
    trimmed(pieces)
}

/// Empty cells, row by row.
pub fn free_cells(pieces: &[Piece], rows: usize, cols: usize) -> Vec<(usize, usize)> {
    let cells = (0..rows).flat_map(|r| (0..cols).map(move |c| (r, c)));
    cells.filter(|&(r, c)| !pieces.iter().any(|p| p.row == r && p.col == c)).collect()
}

/// Where the piece of `cell` starts: neighbours overlap by `overlap` percent. `pieces` includes that piece.
pub fn cell_centre(pieces: &[Piece], rows: usize, cols: usize, overlap: f64, cell: (usize, usize)) -> (f64, f64) {
    let mut widths = vec![0.0_f64; cols];
    let mut heights = vec![0.0_f64; rows];
    for p in pieces {
        let (w, h) = p.extent();
        if let Some(v) = widths.get_mut(p.col) {
            *v = v.max(w);
        }
        if let Some(v) = heights.get_mut(p.row) {
            *v = v.max(h);
        }
    }
    let step = 1.0 - overlap / 100.0;
    (axis(&widths, cell.1, step), axis(&heights, cell.0, step))
}

/// Centre of `piece` (one of `pieces`) in Side by side (design D64, D67): the scan lies against the top left corner of
/// its place. Each row is packed on its own: the scans of a row follow each other from the left edge, touching, and
/// share the top edge; the rows follow each other, touching (a row is as high as its highest scan). So scans of
/// unequal size never leave a gap, and a row can be joined as it is. Equal sizes: the same as `cell_centre`.
/// Only visible scans take room: a hidden scan leaves no gap, along the row or between rows (review R43).
pub fn corner_centre(pieces: &[Piece], _rows: usize, _cols: usize, _overlap: f64, piece: &Piece) -> (f64, f64) {
    let mut above: Vec<usize> = pieces.iter().filter(|q| q.visible && q.row < piece.row).map(|q| q.row).collect();
    above.sort_unstable();
    above.dedup();
    let top: f64 = above.iter().map(|&r| pieces.iter().filter(|q| q.visible && q.row == r).map(|q| q.extent().1).fold(0.0_f64, f64::max)).sum();
    let left: f64 = pieces.iter().filter(|q| q.visible && q.row == piece.row && q.col < piece.col).map(|q| q.extent().0).sum();
    let (w, h) = piece.extent();
    (left + w / 2.0, top + h / 2.0)
}

/// Centre of entry `at` along one axis. Empty rows or columns count as the average of the others.
fn axis(sizes: &[f64], at: usize, step: f64) -> f64 {
    let used: Vec<f64> = sizes.iter().copied().filter(|&v| v > 0.0).collect();
    let average = if used.is_empty() { 0.0 } else { used.iter().sum::<f64>() / used.len() as f64 };
    let before: f64 = sizes.iter().take(at).map(|&v| if v > 0.0 { v } else { average } * step).sum();
    before + sizes.get(at).copied().unwrap_or(0.0) / 2.0
}
