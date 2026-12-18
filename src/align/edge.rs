//! Order test for Side by side mode (design D54 slice B, D55, D56, D59): pieces on one row or column of the grid,
//! in which order do they join? The edges of the orders are compared; nothing slides.

use super::gray::Cache;
use super::one::Run;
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
/// The largest group whose orders are all tried (8! = 40320), design D59.
const MAX_ORDER: usize = 8;

/// Cost and sureness of the join `before -> after`, per ordered pair of a group (`None`: not testable).
type Joins = Vec<Vec<Option<(f64, f64)>>>;

/// Summed cost and weakest sureness of the joins along `order`; `None` when one join cannot be tested.
fn score(joins: &Joins, order: &[usize]) -> Option<(f64, f64)> {
    let (mut total, mut weakest) = (0.0, f64::INFINITY);
    for pair in order.windows(2) {
        let (cost, sure) = joins[pair[0]][pair[1]]?;
        total += cost;
        weakest = weakest.min(sure);
    }
    Some((total, weakest))
}

/// Tries every order; keeps the cheapest one in which every join is sure.
fn search(joins: &Joins, order: &mut Vec<usize>, used: &mut [bool], best: &mut Option<(f64, f64, Vec<usize>)>) {
    if order.len() == used.len() {
        if let Some((total, weakest)) = score(joins, order) {
            if weakest >= MIN_SURE && best.as_ref().is_none_or(|b| total < b.0) {
                *best = Some((total, weakest, order.clone()));
            }
        }
        return;
    }
    for k in 0..used.len() {
        if !used[k] {
            used[k] = true;
            order.push(k);
            search(joins, order, used, best);
            order.pop();
            used[k] = false;
        }
    }
}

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

/// The strip of `p` next to the cut at grey scale `f`.
fn strip_of(cache: &mut Cache, p: &Piece, scan: &Scan, f: f64, quarters: u32, side: Side) -> Vec<u8> {
    let gray = cache.gray(p, scan, f);
    let plane: Plane = strip::turned(&gray.a, gray.w, gray.h, quarters);
    strip::strip(&plane, side)
}

impl Run<'_> {
    /// Side by side mode, two visible pieces on one row (or one column) of the grid (3 or more: `order_many`):
    /// which way round do they join? The edges of both orders are compared. The other order is taken only when its edges clearly fit
    /// better (lower cost, and a clearer dip than the order on the grid); else the order stays. The pieces
    /// swap cells and go back to the grid places. Returns the line for the message list.
    pub fn order_pair(&mut self, pieces: &mut [Piece], rows: usize, cols: usize, overlap: f64) -> Option<String> {
        let seen: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].visible).collect();
        if seen.len() >= 3 {
            return self.order_many(pieces, &seen, rows, cols, overlap);
        }
        let &[i, j] = seen.as_slice() else { return None };
        let (first, second) = if (pieces[i].row, pieces[i].col) <= (pieces[j].row, pieces[j].col) { (i, j) } else { (j, i) };
        let horizontal = if pieces[first].row == pieces[second].row {
            true
        } else if pieces[first].col == pieces[second].col {
            false
        } else {
            return None;
        };
        let (a, b) = (pieces[first].clone(), pieces[second].clone());
        let side = if horizontal { Side::Right } else { Side::Bottom };
        let keep = self.join_cost(&a, &b, side)?;
        let swap = self.join_cost(&a, &b, side.opposite())?;
        let name = format!("{} / {}", label_of(&a), label_of(&b));
        let line = format!(
            "Order {name}: grid order cost {:.1} sure {:.2}, other order cost {:.1} sure {:.2}",
            keep.0, keep.1, swap.0, swap.1
        );
        if !(swap.0 < keep.0 && swap.1 >= MIN_SURE && swap.1 >= keep.1 + ORDER_MARGIN) {
            return Some(format!("{line}: kept."));
        }
        let (cell_a, cell_b) = ((a.row, a.col), (b.row, b.col));
        (pieces[first].row, pieces[first].col) = cell_b;
        (pieces[second].row, pieces[second].col) = cell_a;
        for k in [first, second] {
            let at = crate::model::grid::cell_centre(pieces, rows, cols, overlap, (pieces[k].row, pieces[k].col));
            let p = &mut pieces[k];
            (p.x, p.y) = at;
            p.laid = p.image_centre();
        }
        Some(format!("{line}: swapped."))
    }

    /// Side by side mode, 3 or more visible pieces (design D59): on one row or one column of the grid, in which
    /// order do they join? The cost and sureness of every ordered pair are measured (as in `order_pair`), then
    /// every order is tried. The best order, every join sure, is taken only when it is cheaper than the grid order
    /// and its weakest join is clearly surer; else the order stays. The pieces take the occupied cells in the
    /// order found and go back to the grid places. Turns kept, nothing slides. Returns the message line.
    fn order_many(&mut self, pieces: &mut [Piece], seen: &[usize], rows: usize, cols: usize, overlap: f64) -> Option<String> {
        let n = seen.len();
        if n > MAX_ORDER {
            return Some(format!("Order: {n} scans, more than {MAX_ORDER}: order kept."));
        }
        let mut cells: Vec<(usize, usize)> = seen.iter().map(|&i| (pieces[i].row, pieces[i].col)).collect();
        cells.sort_unstable();
        let horizontal = cells.iter().all(|c| c.0 == cells[0].0);
        if !horizontal && !cells.iter().all(|c| c.1 == cells[0].1) {
            return Some("Order: the scans are not on one row or one column: order kept.".to_string());
        }
        let side = if horizontal { Side::Right } else { Side::Bottom };
        // positions in `seen`, in grid order
        let mut grid_order: Vec<usize> = (0..n).collect();
        grid_order.sort_by_key(|&k| (pieces[seen[k]].row, pieces[seen[k]].col));
        let mut joins: Joins = vec![vec![None; n]; n];
        for k in 0..n {
            for m in 0..n {
                if k != m {
                    let (a, b) = (pieces[seen[k]].clone(), pieces[seen[m]].clone());
                    joins[k][m] = self.join_cost(&a, &b, side);
                }
            }
        }
        let names = |order: &[usize]| order.iter().map(|&k| label_of(&pieces[seen[k]])).collect::<Vec<_>>().join(" ");
        let mut best = None;
        search(&joins, &mut Vec::with_capacity(n), &mut vec![false; n], &mut best);
        let Some((total, weakest, order)) = best else {
            return Some(format!("Order {}: no order with every join sure: kept.", names(&grid_order)));
        };
        let keep = score(&joins, &grid_order);
        let grid_text = keep.map_or("not testable".to_string(), |(c, s)| format!("cost {c:.1} weakest {s:.2}"));
        let line = format!("Order {}: grid order {grid_text}, best order {} cost {total:.1} weakest {weakest:.2}", names(&grid_order), names(&order));
        let better = keep.is_none_or(|(c, s)| total < c && weakest >= s + ORDER_MARGIN);
        if order == grid_order || !better {
            return Some(format!("{line}: kept."));
        }
        for (cell, &k) in cells.iter().zip(&order) {
            (pieces[seen[k]].row, pieces[seen[k]].col) = *cell;
        }
        for &i in seen {
            let at = crate::model::grid::cell_centre(pieces, rows, cols, overlap, (pieces[i].row, pieces[i].col));
            let p = &mut pieces[i];
            (p.x, p.y) = at;
            p.laid = p.image_centre();
        }
        Some(format!("{line}: reordered."))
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
        let reach = ((ORDER_REACH * na.max(nb) as f64).ceil() as i64).max(4);
        let curve = strip::curve(&sa, &sb, (na - nb) / 2, reach, SHARE);
        let (_, sure) = strip::lowest(&curve, APART)?;
        let cost = curve.iter().map(|&(_, c)| c).fold(f64::INFINITY, f64::min);
        Some((cost, sure))
    }
}
