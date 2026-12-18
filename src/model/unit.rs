//! Side by side groups (design D68): the two halves of a continuation pair move as one image. No sheet, no pixels.

use super::grid;
use super::piece::Piece;
use super::snap;

/// The place in `pieces` of the other half of the pair that piece `id` belongs to. `None` when the piece has no
/// group, or the group is not two pieces on neighbouring cells of one row.
pub fn partner(pieces: &[Piece], id: u32) -> Option<usize> {
    let me = pieces.iter().find(|p| p.id == id)?;
    let group = me.group?;
    let mut others = pieces.iter().enumerate().filter(|(_, p)| p.id != id && p.group == Some(group));
    let (at, other) = others.next()?;
    if others.next().is_some() {
        return None;
    }
    (other.row == me.row && other.col.abs_diff(me.col) == 1).then_some(at)
}

/// Every pair as `(left, right)` places in `pieces`, left half first.
pub fn pairs(pieces: &[Piece]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for i in 0..pieces.len() {
        if let Some(j) = partner(pieces, pieces[i].id) {
            if i < j {
                out.push(if pieces[i].col < pieces[j].col { (i, j) } else { (j, i) });
            }
        }
    }
    out
}

/// A group that is not a pair of neighbours on one row any more (a half moved by Row / Column, removed, ...) is
/// dissolved: its pieces go single.
pub fn heal(pieces: &mut [Piece]) {
    let broken: Vec<u32> = pieces.iter().filter(|p| p.group.is_some_and(|_| partner(pieces, p.id).is_none())).map(|p| p.id).collect();
    for p in pieces.iter_mut().filter(|p| broken.contains(&p.id)) {
        p.group = None;
    }
}

/// The units of the sheet: a pair (left half first) or a single piece, as places in `pieces`, in drawing order of
/// their first piece. Each unit goes left half first.
pub fn units(pieces: &[Piece]) -> Vec<Vec<usize>> {
    let mut done = vec![false; pieces.len()];
    let mut out = Vec::new();
    for i in 0..pieces.len() {
        if done[i] {
            continue;
        }
        done[i] = true;
        let mut unit = vec![i];
        if let Some(j) = partner(pieces, pieces[i].id) {
            done[j] = true;
            unit.push(j);
            unit.sort_by_key(|&k| pieces[k].col);
        }
        out.push(unit);
    }
    out
}

/// The piece `id` was dragged and let go (side by side, design D61, D63, D68). A pair is dragged as one image: it
/// is one unit that takes the place nearest to where it lies, as a single piece does (`snap::drop_piece`). A unit
/// already there takes the old place of the dragged one. Rows are packed again, a pair on two neighbouring cells,
/// left half first. Returns the new (rows, columns).
pub fn drop_unit(pieces: &mut [Piece], id: u32, overlap: f64) -> (usize, usize) {
    heal(pieces);
    let units = units(pieces);
    if units.iter().all(|u| u.len() == 1) {
        return snap::drop_piece(pieces, id, overlap);
    }
    // each unit as one stand-in piece: as wide as its pieces together, centred on their box, in its row, at its
    // number in the row
    let mut stand: Vec<Piece> = Vec::new();
    for unit in &units {
        let row = pieces[unit[0]].row;
        let mut cols: Vec<usize> = units.iter().filter(|u| pieces[u[0]].row == row).map(|u| pieces[u[0]].col).collect();
        cols.sort_unstable();
        let col = cols.iter().position(|&c| c == pieces[unit[0]].col).unwrap_or(0);
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        let (mut width, mut height) = (0.0_f64, 0.0_f64);
        for &k in unit {
            for (x, y) in pieces[k].corners() {
                (min_x, min_y, max_x, max_y) = (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y));
            }
            let (w, h) = pieces[k].extent();
            width += w;
            height = height.max(h);
        }
        let dragged = unit.iter().any(|&k| pieces[k].id == id);
        let first = if dragged { id } else { pieces[unit[0]].id };
        let mut p = Piece::new(first, String::new(), width.round().max(1.0) as u32, height.round().max(1.0) as u32, row, col);
        (p.x, p.y) = ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
        p.visible = unit.iter().any(|&k| pieces[k].visible);
        stand.push(p);
    }
    snap::drop_piece(&mut stand, id, overlap);
    // back to the real pieces: rows as the stand-ins lie, in a row by their number, a pair on two cells
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by_key(|&u| (stand[u].row, stand[u].col, u));
    let mut at = (usize::MAX, 0);
    for u in order {
        if at.0 != stand[u].row {
            at = (stand[u].row, 0);
        }
        for &k in &units[u] {
            (pieces[k].row, pieces[k].col) = at;
            at.1 += 1;
        }
    }
    grid::compact(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 100 x 100 piece in a cell, laid on the grid (touching, rows packed from the left).
    fn piece(id: u32, row: usize, col: usize) -> Piece {
        let mut p = Piece::new(id, format!("p{id}"), 100, 100, row, col);
        p.x = 50.0 + 100.0 * col as f64;
        p.y = 50.0 + 100.0 * row as f64;
        p
    }

    fn pair(a: &mut Piece, b: &mut Piece) {
        a.group = Some(a.id);
        b.group = Some(a.id);
    }

    fn cells(pieces: &[Piece]) -> Vec<(u32, usize, usize)> {
        pieces.iter().map(|p| (p.id, p.row, p.col)).collect()
    }

    fn shift(p: &mut Piece, dx: f64, dy: f64) {
        p.x += dx;
        p.y += dy;
    }

    #[test]
    fn partner_needs_neighbours_in_a_row() {
        let (mut a, mut b) = (piece(1, 0, 0), piece(2, 0, 1));
        pair(&mut a, &mut b);
        let v = vec![a, b, piece(3, 0, 2)];
        assert_eq!(partner(&v, 1), Some(1));
        assert_eq!(partner(&v, 2), Some(0));
        assert_eq!(partner(&v, 3), None);
        assert_eq!(pairs(&v), vec![(0, 1)]);
    }

    #[test]
    fn heal_dissolves_a_split_pair() {
        let (mut a, mut b) = (piece(1, 0, 0), piece(2, 1, 0));
        pair(&mut a, &mut b);
        let mut v = vec![a, b];
        heal(&mut v);
        assert!(v.iter().all(|p| p.group.is_none()));
        let (mut a, mut b) = (piece(1, 0, 0), piece(2, 0, 1));
        pair(&mut a, &mut b);
        let mut v = vec![a, b];
        heal(&mut v);
        assert!(v.iter().all(|p| p.group == Some(1)));
    }

    #[test]
    fn pair_dragged_below_opens_a_row_and_stays_together() {
        // row 0: pair 1 + 2, single 3
        let (mut a, mut b) = (piece(1, 0, 0), piece(2, 0, 1));
        pair(&mut a, &mut b);
        let mut v = vec![a, b, piece(3, 0, 2)];
        // the pair dragged under the single (its box centre goes to y = 160)
        for k in 0..2 {
            shift(&mut v[k], 200.0, 110.0);
        }
        assert_eq!(drop_unit(&mut v, 1, 0.0), (2, 2));
        assert_eq!(cells(&v), vec![(1, 1, 0), (2, 1, 1), (3, 0, 0)]);
    }

    #[test]
    fn single_dropped_on_a_pair_swaps_with_the_pair() {
        // row 0: pair 1 + 2; row 1: single 3
        let (mut a, mut b) = (piece(1, 0, 0), piece(2, 0, 1));
        pair(&mut a, &mut b);
        let mut v = vec![a, b, piece(3, 1, 0)];
        // the single dropped on the pair's middle
        (v[2].x, v[2].y) = (100.0, 50.0);
        assert_eq!(drop_unit(&mut v, 3, 0.0), (2, 2));
        assert_eq!(cells(&v), vec![(1, 1, 0), (2, 1, 1), (3, 0, 0)]);
    }

    #[test]
    fn pair_dropped_back_stays() {
        let (mut a, mut b) = (piece(1, 0, 0), piece(2, 0, 1));
        pair(&mut a, &mut b);
        let mut v = vec![a, b, piece(3, 0, 2)];
        for k in 0..2 {
            shift(&mut v[k], 8.0, -6.0);
        }
        assert_eq!(drop_unit(&mut v, 2, 0.0), (1, 3));
        assert_eq!(cells(&v), vec![(1, 0, 0), (2, 0, 1), (3, 0, 2)]);
    }

    #[test]
    fn pair_dropped_right_of_the_row_goes_last() {
        let (mut a, mut b) = (piece(1, 0, 0), piece(2, 0, 1));
        pair(&mut a, &mut b);
        let mut v = vec![a, b, piece(3, 0, 2), piece(4, 0, 3)];
        for k in 0..2 {
            shift(&mut v[k], 420.0, 0.0);
        }
        drop_unit(&mut v, 1, 0.0);
        let mut by_col = cells(&v);
        by_col.sort_by_key(|c| (c.1, c.2));
        assert_eq!(by_col.iter().map(|c| c.0).collect::<Vec<_>>(), vec![3, 4, 1, 2]);
    }

    #[test]
    fn no_pair_is_the_plain_drop() {
        let mut v = vec![piece(1, 0, 0), piece(2, 0, 1)];
        (v[1].x, v[1].y) = (50.0, 160.0);
        assert_eq!(drop_unit(&mut v, 2, 0.0), (2, 1));
        assert_eq!(cells(&v), vec![(1, 0, 0), (2, 1, 0)]);
    }
}
