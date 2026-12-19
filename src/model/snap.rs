//! Side by side drag (design D61, D63): where a dropped piece goes in the grid. No sheet, no pixels.

use super::grid;
use super::piece::Piece;

/// Where a dropped piece goes: a cell of the grid, or a new column or row at one edge. The number is the row
/// (new column) or the column (new row) it lies in.
enum Spot {
    Cell(usize, usize),
    Left(usize),
    Right(usize),
    Above(usize),
    Below(usize),
}

/// The line (row or column number) whose centre lies nearest to `v`.
fn nearest(lines: &[usize], v: f64, at: impl Fn(usize) -> f64) -> usize {
    lines.iter().copied().min_by(|&a, &b| (at(a) - v).abs().total_cmp(&(at(b) - v).abs())).unwrap_or(0)
}

/// The place nearest to the dragged piece `at`: a cell the other scans use, or the place where the piece would
/// touch the other scans on the left, right, above or below. `None` when there are no other scans.
fn find_spot(pieces: &[Piece], at: usize, overlap: f64) -> Option<Spot> {
    let me = &pieces[at];
    let (x, y) = (me.x, me.y);
    let others: Vec<&Piece> = pieces.iter().enumerate().filter(|&(i, _)| i != at).map(|(_, p)| p).collect();
    if others.is_empty() {
        return None;
    }
    let mut rows_used: Vec<usize> = others.iter().map(|p| p.row).collect();
    let mut cols_used: Vec<usize> = others.iter().map(|p| p.col).collect();
    rows_used.sort_unstable();
    rows_used.dedup();
    cols_used.sort_unstable();
    cols_used.dedup();
    // the grid as it lies now, with the dragged piece in it
    let (rows, cols) = grid::trimmed(pieces);
    // Side by side lies on `corner_centre` (rows packed from the left, touching), so the candidates are where the dragged
    // piece would lie in that cell among the other scans, not the centre of a grid box (review R71)
    let rest: Vec<Piece> = others.iter().map(|p| (*p).clone()).collect();
    let centre = |r: usize, c: usize| {
        let mut probe = me.clone();
        (probe.row, probe.col) = (r, c);
        grid::corner_centre(&rest, rows, cols, overlap, &probe)
    };
    let mut best: Option<(f64, Spot)> = None;
    let mut offer = |place: (f64, f64), spot: Spot| {
        let d = (place.0 - x).hypot(place.1 - y);
        if best.as_ref().is_none_or(|b| d < b.0) {
            best = Some((d, spot));
        }
    };
    for &r in &rows_used {
        for &c in &cols_used {
            offer(centre(r, c), Spot::Cell(r, c));
        }
    }
    let seen: Vec<&&Piece> = others.iter().filter(|p| p.visible).collect();
    if !seen.is_empty() {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in &seen {
            for (px, py) in p.corners() {
                (min_x, min_y, max_x, max_y) = (min_x.min(px), min_y.min(py), max_x.max(px), max_y.max(py));
            }
        }
        let (w, h) = me.extent();
        let near_row = nearest(&rows_used, y, |r| centre(r, 0).1);
        let near_col = nearest(&cols_used, x, |c| centre(0, c).0);
        let (cx, cy) = (centre(0, near_col).0, centre(near_row, 0).1);
        offer((min_x - w / 2.0, cy), Spot::Left(near_row));
        offer((max_x + w / 2.0, cy), Spot::Right(near_row));
        offer((cx, min_y - h / 2.0), Spot::Above(near_col));
        offer((cx, max_y + h / 2.0), Spot::Below(near_col));
    }
    best.map(|b| b.1)
}

/// The piece `id` was dragged and let go: it takes the place nearest to where it lies. A cell of the grid: a piece
/// already there takes the old cell of the dragged one. Beside the other scans, at an edge: a new column or row
/// opens there. Then empty rows and columns close up. Returns the new (rows, columns).
pub fn drop_piece(pieces: &mut [Piece], id: u32, overlap: f64) -> (usize, usize) {
    let Some(at) = pieces.iter().position(|p| p.id == id) else {
        return grid::trimmed(pieces);
    };
    let old = (pieces[at].row, pieces[at].col);
    let target = match find_spot(pieces, at, overlap) {
        None => old,
        Some(Spot::Cell(r, c)) => (r, c),
        Some(Spot::Left(r)) => {
            for p in pieces.iter_mut().filter(|p| p.id != id) {
                p.col += 1;
            }
            (r, 0)
        }
        Some(Spot::Right(r)) => (r, pieces.iter().map(|p| p.col + 1).max().unwrap_or(1)),
        Some(Spot::Above(c)) => {
            for p in pieces.iter_mut().filter(|p| p.id != id) {
                p.row += 1;
            }
            (0, c)
        }
        Some(Spot::Below(c)) => (pieces.iter().map(|p| p.row + 1).max().unwrap_or(1), c),
    };
    if target != old {
        if let Some(other) = pieces.iter_mut().find(|p| p.id != id && (p.row, p.col) == target) {
            (other.row, other.col) = old;
        }
        (pieces[at].row, pieces[at].col) = target;
    }
    grid::compact(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 100 x 100 piece in a cell, laid on the grid (touching).
    fn piece(id: u32, row: usize, col: usize) -> Piece {
        let mut p = Piece::new(id, format!("p{id}"), 100, 100, row, col);
        p.x = 50.0 + 100.0 * col as f64;
        p.y = 50.0 + 100.0 * row as f64;
        p
    }

    fn cells(pieces: &[Piece]) -> Vec<(u32, usize, usize)> {
        pieces.iter().map(|p| (p.id, p.row, p.col)).collect()
    }

    #[test]
    fn compact_closes_gaps() {
        let mut v = vec![piece(1, 0, 0), piece(2, 2, 3), piece(3, 2, 0)];
        assert_eq!(grid::compact(&mut v), (2, 2));
        assert_eq!(cells(&v), vec![(1, 0, 0), (2, 1, 1), (3, 1, 0)]);
    }

    #[test]
    fn drop_below_opens_a_row() {
        let mut v = vec![piece(1, 0, 0), piece(2, 0, 1)];
        // the second one dragged under the first
        (v[1].x, v[1].y) = (50.0, 160.0);
        assert_eq!(drop_piece(&mut v, 2, 0.0), (2, 1));
        assert_eq!(cells(&v), vec![(1, 0, 0), (2, 1, 0)]);
    }

    #[test]
    fn drop_right_of_the_row_goes_last() {
        let mut v = vec![piece(1, 0, 0), piece(2, 0, 1), piece(3, 0, 2)];
        (v[0].x, v[0].y) = (360.0, 55.0);
        assert_eq!(drop_piece(&mut v, 1, 0.0), (1, 3));
        assert_eq!(cells(&v), vec![(1, 0, 2), (2, 0, 0), (3, 0, 1)]);
    }

    #[test]
    fn drop_left_of_the_row_goes_first() {
        let mut v = vec![piece(1, 0, 0), piece(2, 0, 1)];
        (v[1].x, v[1].y) = (-60.0, 50.0);
        assert_eq!(drop_piece(&mut v, 2, 0.0), (1, 2));
        assert_eq!(cells(&v), vec![(1, 0, 1), (2, 0, 0)]);
    }

    #[test]
    fn drop_on_a_cell_swaps() {
        let mut v = vec![piece(1, 0, 0), piece(2, 0, 1), piece(3, 1, 0), piece(4, 1, 1)];
        (v[0].x, v[0].y) = (150.0, 150.0);
        assert_eq!(drop_piece(&mut v, 1, 0.0), (2, 2));
        assert_eq!(cells(&v), vec![(1, 1, 1), (2, 0, 1), (3, 1, 0), (4, 0, 0)]);
    }

    #[test]
    fn dropped_back_stays() {
        let mut v = vec![piece(1, 0, 0), piece(2, 0, 1)];
        (v[1].x, v[1].y) = (155.0, 45.0);
        assert_eq!(drop_piece(&mut v, 2, 0.0), (1, 2));
        assert_eq!(cells(&v), vec![(1, 0, 0), (2, 0, 1)]);
    }

    #[test]
    fn alone_stays() {
        let mut v = vec![piece(1, 2, 3)];
        assert_eq!(drop_piece(&mut v, 1, 0.0), (1, 1));
        assert_eq!(cells(&v), vec![(1, 0, 0)]);
    }
}
