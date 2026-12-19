//! Order test for Side by side mode (design D54 slice B, D55, D56, D59, D63, D67): the pieces on the cells of the grid, which
//! scan goes in which cell? The edges of the orders are compared; nothing slides.

use std::sync::Arc;

use super::gray::Cache;
use super::group;
use super::one::Run;
use super::order::{self, Cells, Joins};
use super::strip::{self, Plane, Side};
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// Longest side of the grey maps the order test uses, pixels.
const COARSE_SIDE: f64 = 1024.0;
/// A shift is compared only where this share of the shorter side is covered.
const SHARE: f64 = 0.5;
/// Peaks closer than this (first pass pixels) are the same peak.
const APART: i64 = 3;
/// Below this the edges do not show where the piece joins.
const MIN_SURE: f64 = 0.15;
/// The order test slides each way this far, as a share of the cut length.
const ORDER_REACH: f64 = 0.10;
/// The other order must be this much surer than the grid order to be taken.
const ORDER_MARGIN: f64 = 0.15;
/// The most scans whose orders are tried (design D59, D63); the search drops dear branches early.
const MAX_ORDER: usize = 10;
/// The most scans whose pairs are looked for (design D67): every ordered pair is measured.
const MAX_GROUP: usize = 16;

fn label_of(p: &Piece) -> String {
    format!("R{}C{}", p.row + 1, p.col + 1)
}

/// 0 to 3 quarter turns, or `None` when the piece is tilted.
fn quarters(p: &Piece) -> Option<u32> {
    let q = (p.rot / 90.0).round();
    if (p.rot - 90.0 * q).abs() > 1.0 {
        return None;
    }
    Some((q as i64).rem_euclid(4) as u32)
}

/// Hidden scans keep no old cell that a visible scan now takes: they go on a row of their own below (review R42).
fn park_hidden(pieces: &mut [Piece], rows: &mut usize, cols: &mut usize) {
    let hidden: Vec<usize> = (0..pieces.len()).filter(|&i| !pieces[i].visible).collect();
    let one_row = *rows == 1;
    for (k, &i) in hidden.iter().enumerate() {
        (pieces[i].row, pieces[i].col) = if one_row { (0, *cols + k) } else { (*rows, k) };
    }
    if !hidden.is_empty() {
        if one_row {
            *cols += hidden.len();
        } else {
            *rows += 1;
            *cols = (*cols).max(hidden.len());
        }
    }
}

/// The pieces `ids` go back to the places of their cells (turns kept, nothing slides).
fn place(pieces: &mut [Piece], ids: &[usize], rows: usize, cols: usize, overlap: f64) {
    for &i in ids {
        let at = crate::model::grid::corner_centre(pieces, rows, cols, overlap, &pieces[i]);
        let p = &mut pieces[i];
        (p.x, p.y) = at;
        p.laid = p.image_centre();
    }
}

/// The strip of `p` next to the cut at grey scale `f`.
fn strip_of(cache: &mut Cache, p: &Piece, scan: &Scan, f: f64, quarters: u32, side: Side) -> Arc<Vec<u8>> {
    cache.strip_with((p.id, f.to_bits(), quarters, side as u8), |c| {
        let gray = c.gray(p, scan, f);
        let plane: Plane = strip::turned(&gray.a, gray.w, gray.h, quarters);
        strip::strip(&plane, side)
    })
}

impl Run<'_> {
    /// Side by side mode, two visible pieces (3 or more: `order_many`; two on no common line are packed into a column, design D76):
    /// which way round do they join? The edges of both orders are compared. The other order is taken only when its edges clearly fit
    /// better (lower cost, and a clearer dip than the order on the grid); else the order stays. The pieces
    /// swap cells and go back to the grid places. Returns the line for the message list.
    pub fn order_pair(&mut self, pieces: &mut [Piece], rows: &mut usize, cols: &mut usize, overlap: f64) -> Option<String> {
        let seen: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].visible).collect();
        if seen.len() >= 3 {
            // continuation pairs first (design D67); no pair found: the order of all scans (design D59, D63)
            if let Some(line) = self.order_groups(pieces, &seen, rows, cols, overlap) {
                return Some(line);
            }
            return self.order_many(pieces, &seen, rows, cols, overlap);
        }
        let &[i, j] = seen.as_slice() else { return None };
        let (first, second) = if (pieces[i].row, pieces[i].col) <= (pieces[j].row, pieces[j].col) { (i, j) } else { (j, i) };
        let mut note = "";
        let horizontal = if pieces[first].row == pieces[second].row {
            true
        } else if pieces[first].col == pieces[second].col {
            false
        } else {
            // two scans on no common line are packed into a column (design D76)
            (pieces[first].row, pieces[first].col) = (0, 0);
            (pieces[second].row, pieces[second].col) = (1, 0);
            (*rows, *cols) = (2, 1);
            park_hidden(pieces, rows, cols);
            place(pieces, &[first, second], *rows, *cols, overlap);
            note = " Packed into a column.";
            false
        };
        let (a, b) = (pieces[first].clone(), pieces[second].clone());
        let side = if horizontal { Side::Right } else { Side::Bottom };
        let name = format!("{} / {}", label_of(&a), label_of(&b));
        let (Some(keep), Some(swap)) = (self.join_cost(&a, &b, side), self.join_cost(&a, &b, side.opposite())) else {
            return Some(format!("Order {name}: the edges can not be compared (a scan is tilted, small or blank): kept.{note}"));
        };
        let line = format!(
            "Order {name}: grid order cost {:.1} sure {:.2}, other order cost {:.1} sure {:.2}",
            keep.0, keep.1, swap.0, swap.1
        );
        if !(swap.0 < keep.0 && swap.1 >= MIN_SURE && swap.1 >= keep.1 + ORDER_MARGIN) {
            return Some(format!("{line}: kept.{note}"));
        }
        let (cell_a, cell_b) = ((a.row, a.col), (b.row, b.col));
        (pieces[first].row, pieces[first].col) = cell_b;
        (pieces[second].row, pieces[second].col) = cell_a;
        place(pieces, &[first, second], *rows, *cols, overlap);
        Some(format!("{line}: swapped.{note}"))
    }

    /// Side by side mode, 3 or more visible pieces (design D67): which scans continue each other? Every ordered pair is
    /// measured (`join_cost`); a pair is two scans whose edges fit one way round only (`group::pairs`). Pairs and the
    /// scans without a pair are units; the units keep the rows they lie on, or go in a grid when the scans lie on one row (design D71), a pair
    /// side by side, left half first. Turns kept, nothing slides. `None`: no pair found (the caller tries the order
    /// of all scans). Returns the message line.
    fn order_groups(&mut self, pieces: &mut [Piece], seen: &[usize], rows: &mut usize, cols: &mut usize, overlap: f64) -> Option<String> {
        // groups of an earlier Reorder are forgotten (design D68)
        let n = seen.len();
        if n > MAX_GROUP {
            return None;
        }
        for p in pieces.iter_mut() {
            p.group = None;
        }
        // scan `s` is the piece in cell `s` now (row by row); `owner[s]` is its place in `pieces`
        let mut owner: Vec<usize> = seen.to_vec();
        owner.sort_by_key(|&i| (pieces[i].row, pieces[i].col));
        let mut join: Vec<Vec<group::Join>> = vec![vec![None; n]; n];
        for a in 0..n {
            for b in 0..n {
                if a != b {
                    let (pa, pb) = (pieces[owner[a]].clone(), pieces[owner[b]].clone());
                    join[a][b] = self.join_cost(&pa, &pb, Side::Right);
                }
            }
        }
        let found = group::pairs(&join, MIN_SURE, ORDER_MARGIN);
        if found.is_empty() {
            return None;
        }
        // the two halves of a pair move as one image (design D68)
        for &(a, b) in &found {
            let group = pieces[owner[a]].id;
            pieces[owner[a]].group = Some(group);
            pieces[owner[b]].group = Some(group);
        }
        let names: Vec<String> = owner.iter().map(|&i| label_of(&pieces[i])).collect();
        let rank: Vec<usize> = (0..n).collect();
        let units = group::units(&rank, &found);
        // the row each unit lies on now: the row of its first scan in reading order (design D71)
        let unit_rows: Vec<usize> = units.iter().map(|u| pieces[owner[u.iter().copied().min().unwrap_or(0)]].row).collect();
        let lines = group::shape(&unit_rows);
        let cells = group::cells(&units, &lines, n);
        for (s, &(row, col)) in cells.iter().enumerate() {
            (pieces[owner[s]].row, pieces[owner[s]].col) = (row, col);
        }
        *rows = cells.iter().map(|c| c.0 + 1).max().unwrap_or(1);
        *cols = cells.iter().map(|c| c.1 + 1).max().unwrap_or(1);
        park_hidden(pieces, rows, cols);
        place(pieces, &owner, *rows, *cols, overlap);
        let list = found.iter().map(|&(a, b)| format!("{} + {}", names[a], names[b])).collect::<Vec<_>>().join(", ");
        let widest = lines.iter().copied().max().unwrap_or(1);
        Some(format!(
            "Order: {} continuation pair{} found (left + right: {list}), {} unit{} in {} row{} of up to {widest}: reordered. A pair moves as one image.",
            found.len(),
            if found.len() == 1 { "" } else { "s" },
            units.len(),
            if units.len() == 1 { "" } else { "s" },
            lines.len(),
            if lines.len() == 1 { "" } else { "s" }
        ))
    }

    /// Side by side mode, 3 or more visible pieces (design D59, D63): which scan goes in which cell? The cells that
    /// hold a scan are filled row by row; a cell joins the cell on its left and the cell above it. The cost and
    /// sureness of every ordered pair are measured (as in `order_pair`), then the orders are tried (`order.rs`). The
    /// best order, every join sure, is taken only when it is cheaper than the grid order and its weakest join is
    /// clearly surer; else the order stays. The pieces take the cells in the order found and go back to the grid
    /// places. Turns kept, nothing slides. Returns the message line.
    fn order_many(&mut self, pieces: &mut [Piece], seen: &[usize], rows: &mut usize, cols: &mut usize, overlap: f64) -> Option<String> {
        let n = seen.len();
        if n > MAX_ORDER {
            return Some(format!("Order: {n} scans, more than {MAX_ORDER}: order kept."));
        }
        // scan `s` is the piece in cell `s` now; `owner[s]` is its place in `pieces`
        let mut owner: Vec<usize> = seen.to_vec();
        owner.sort_by_key(|&i| (pieces[i].row, pieces[i].col));
        // a ragged shape (an L, a T, a hole) is packed into a grid first (design D76); a grid or one row stays
        let unit_rows: Vec<usize> = owner.iter().map(|&i| pieces[i].row).collect();
        let singles: Vec<Vec<usize>> = (0..n).map(|s| vec![s]).collect();
        let cells = group::cells(&singles, &group::repack(&unit_rows), n);
        let moved = owner.iter().zip(&cells).any(|(&i, &c)| (pieces[i].row, pieces[i].col) != c);
        let neighbours = Cells::new(&cells);
        let (across, down) = (neighbours.left.iter().any(Option::is_some), neighbours.above.iter().any(Option::is_some));
        let mut joins = Joins { right: vec![vec![None; n]; n], below: vec![vec![None; n]; n] };
        for a in 0..n {
            for b in 0..n {
                if a == b {
                    continue;
                }
                let (pa, pb) = (pieces[owner[a]].clone(), pieces[owner[b]].clone());
                if across {
                    joins.right[a][b] = self.join_cost(&pa, &pb, Side::Right);
                }
                if down {
                    joins.below[a][b] = self.join_cost(&pa, &pb, Side::Bottom);
                }
            }
        }
        let grid_order: Vec<usize> = (0..n).collect();
        let names = |order: &[usize]| order.iter().map(|&s| label_of(&pieces[owner[s]])).collect::<Vec<_>>().join(" ");
        let (line, chosen) = match order::best(&neighbours, &joins, MIN_SURE) {
            None => (format!("Order {}: no order with every join sure", names(&grid_order)), grid_order.clone()),
            Some((total, weakest, best)) => {
                let keep = order::score(&neighbours, &joins, &grid_order);
                let grid_text = keep.map_or("not testable".to_string(), |(c, s)| format!("cost {c:.1} weakest {s:.2}"));
                let line = format!("Order {}: grid order {grid_text}, best order {} cost {total:.1} weakest {weakest:.2}", names(&grid_order), names(&best));
                let better = keep.is_none_or(|(c, s)| total < c && weakest >= s + ORDER_MARGIN);
                if best == grid_order || !better {
                    (line, grid_order.clone())
                } else {
                    (line, best)
                }
            }
        };
        let reordered = chosen != grid_order;
        if !moved && !reordered {
            return Some(format!("{line}: kept."));
        }
        // cell `k` gets scan `chosen[k]`
        for (cell, &s) in cells.iter().zip(&chosen) {
            (pieces[owner[s]].row, pieces[owner[s]].col) = *cell;
        }
        *rows = cells.iter().map(|c| c.0 + 1).max().unwrap_or(1);
        *cols = cells.iter().map(|c| c.1 + 1).max().unwrap_or(1);
        park_hidden(pieces, rows, cols);
        place(pieces, &owner, *rows, *cols, overlap);
        let what = if reordered { "reordered" } else { "kept" };
        let packed = if moved { " Packed into a grid." } else { "" };
        Some(format!("{line}: {what}.{packed}"))
    }

    /// Cost and sureness of the best join of `b` with `a` when `a` lies against `b` with its `side_a` side,
    /// the cut centred and `b` free to slide along it. `None` when a piece is tilted, too small, or no
    /// shift can be compared.
    fn join_cost(&mut self, a: &Piece, b: &Piece, side_a: Side) -> Option<(f64, f64)> {
        let (qa, qb) = (quarters(a)?, quarters(b)?);
        let (scan_a, scan_b) = (self.images.get(&a.id).cloned()?, self.images.get(&b.id).cloned()?);
        let longest = [a, b].iter().map(|p| p.w.max(p.h)).max().map_or(1.0, f64::from);
        let f1 = (COARSE_SIDE / longest).min(1.0);
        let sa = strip_of(&mut self.cache, a, &scan_a, f1, qa, side_a);
        let sb = strip_of(&mut self.cache, b, &scan_b, f1, qb, side_a.opposite());
        let (na, nb) = ((sa.len() / strip::DEPTH) as i64, (sb.len() / strip::DEPTH) as i64);
        if na.min(nb) < 32 {
            return None;
        }
        // every shift where the shorter strip lies inside the longer one (design D65, D66): scans of unequal size
        let reach = ((ORDER_REACH * na.max(nb) as f64).ceil() as i64).max((na - nb).abs() / 2 + 4).max(4);
        let curve = strip::curve(&sa, &sb, (na - nb) / 2, reach, SHARE);
        let (_, sure) = strip::lowest(&curve, APART)?;
        let cost = curve.iter().map(|&(_, c)| c).fold(f64::INFINITY, f64::min);
        Some((cost, sure))
    }
}
