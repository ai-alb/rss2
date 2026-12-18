//! Order test for Side by side mode (design D54 slice B, D55, D56): two pieces on one row or column of the grid,
//! which way round do they join? The edges of both orders are compared; nothing slides.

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
    /// Side by side mode, two visible pieces on one row (or one column) of the grid: which way round do they
    /// join? The edges of both orders are compared. The other order is taken only when its edges clearly fit
    /// better (lower cost, and a clearer dip than the order on the grid); else the order stays. The pieces
    /// swap cells and go back to the grid places. Returns the line for the message list.
    pub fn order_pair(&mut self, pieces: &mut [Piece], rows: usize, cols: usize, overlap: f64) -> Option<String> {
        let seen: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].visible).collect();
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
