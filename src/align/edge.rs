//! Edge match (design D54, slice B). Thin overlap mode, a piece whose strip could not be matched: it is
//! put against the neighbour it touches on the grid and slid along the cut until the picture continues
//! across it. Only the place along the cut is searched; the gap is zero and the tilt stays.

use std::sync::atomic::Ordering;

use super::gray::Cache;
use super::one::{Fail, Found, Run};
use super::strip::{self, Plane, Side};
use super::THIN_MAX;
use crate::io::decode::Scan;
use crate::model::piece::Piece;

/// Longest side of the first pass maps and of the second, grey pixels.
const COARSE_SIDE: f64 = 1024.0;
const FINE_SIDE: f64 = 3600.0;
/// The first pass tries shifts this far each way, as a share of the cut length (at least 4 pixels).
const REACH: f64 = 0.04;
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

/// How two pieces lie to each other on the sheet.
struct Pair {
    qa: u32,
    qb: u32,
    side_a: Side,
    horizontal: bool,
    /// Sizes on the sheet (after the quarter turns), layout pixels.
    wa: f64,
    ha: f64,
    wb: f64,
    hb: f64,
    /// Length both pieces share along the cut.
    shared: f64,
}

/// 0 to 3 quarter turns, or `None` when the piece is tilted.
fn quarters(p: &Piece) -> Option<u32> {
    let q = (p.rot / 90.0).round();
    if (p.rot - 90.0 * q).abs() > 1.0 {
        return None;
    }
    Some((q as i64).rem_euclid(4) as u32)
}

fn sheet_size(p: &Piece, quarters: u32) -> (f64, f64) {
    let (w, h) = p.cropped();
    let (w, h) = (f64::from(w), f64::from(h));
    if quarters % 2 == 1 {
        (h, w)
    } else {
        (w, h)
    }
}

impl Pair {
    /// `b` lies against `a` on the grid: next to it, touching or overlapping by up to `THIN_MAX` percent.
    fn new(a: &Piece, b: &Piece) -> Result<Pair, String> {
        let (qa, qb) = match (quarters(a), quarters(b)) {
            (Some(qa), Some(qb)) => (qa, qb),
            _ => return Err("a piece is tilted".to_string()),
        };
        let ((wa, ha), (wb, hb)) = (sheet_size(a, qa), sheet_size(b, qb));
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let horizontal = dx.abs() / (wa + wb) >= dy.abs() / (ha + hb);
        let (gap, length, shared, side_a) = if horizontal {
            let shared = (a.y + ha / 2.0).min(b.y + hb / 2.0) - (a.y - ha / 2.0).max(b.y - hb / 2.0);
            (dx.abs() - (wa + wb) / 2.0, (wa + wb) / 2.0, shared, if dx > 0.0 { Side::Right } else { Side::Left })
        } else {
            let shared = (a.x + wa / 2.0).min(b.x + wb / 2.0) - (a.x - wa / 2.0).max(b.x - wb / 2.0);
            (dy.abs() - (ha + hb) / 2.0, (ha + hb) / 2.0, shared, if dy > 0.0 { Side::Bottom } else { Side::Top })
        };
        // a gap of a few pixels is the grid's rounding; an overlap is what a strip would be
        if gap > 0.005 * length || gap < -THIN_MAX / 100.0 * length {
            return Err("the pieces do not touch".to_string());
        }
        let cut = if horizontal { ha.min(hb) } else { wa.min(wb) };
        if shared < 0.5 * cut {
            return Err("the pieces do not face each other".to_string());
        }
        Ok(Pair { qa, qb, side_a, horizontal, wa, ha, wb, hb, shared })
    }
}

/// The strip of `p` next to the cut at grey scale `f`.
fn strip_of(cache: &mut Cache, p: &Piece, scan: &Scan, f: f64, quarters: u32, side: Side) -> Vec<u8> {
    let gray = cache.gray(p, scan, f);
    let plane: Plane = strip::turned(&gray.a, gray.w, gray.h, quarters);
    strip::strip(&plane, side)
}

impl Run<'_> {
    /// Thin overlap mode: a piece that the strip match could not place gets the edge match. When that
    /// fails too, the error says both.
    pub fn or_edge(&mut self, result: Result<Found, Fail>, b: &Piece, anchors: &[Piece]) -> Result<Found, Fail> {
        match result {
            Err(Fail::Why(why)) if self.params.thin => match self.edge(b, anchors) {
                Ok(found) => Ok(found),
                Err(Fail::Cancelled) => Err(Fail::Cancelled),
                Err(Fail::Why(edge)) => Err(Fail::Why(format!("{why}; edge match: {edge}"))),
            },
            other => other,
        }
    }

    /// Thin overlap mode: a strip match must put the piece where it touches a placed neighbour, or overlaps it
    /// by up to `THIN_MAX` percent. Pieces with no strip can match by chance far from the cut; such a place is
    /// refused and the edge match gets its turn. Only "does not touch" for every neighbour refuses; any other
    /// verdict (tilted, not facing) cannot be judged here and the result is kept.
    pub fn strip_fits(&self, result: Result<Found, Fail>, b: &Piece, anchors: &[Piece]) -> Result<Found, Fail> {
        let found = match result {
            Ok(found) => found,
            Err(e) => return Err(e),
        };
        if !self.params.thin || found.edge || anchors.is_empty() {
            return Ok(found);
        }
        let mut moved = b.clone();
        (moved.x, moved.y, moved.rot) = (found.x, found.y, found.rot);
        let mut apart = 0;
        for a in anchors {
            match Pair::new(a, &moved) {
                Ok(_) => return Ok(found),
                Err(why) if why == "the pieces do not touch" => apart += 1,
                Err(_) => return Ok(found),
            }
        }
        if apart == anchors.len() {
            return Err(Fail::Why("the strip match put it away from its neighbour (no strip found)".to_string()));
        }
        Ok(found)
    }

    /// Thin overlap mode, two visible pieces on one row (or one column) of the grid: which way round do they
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

    /// Thin overlap mode: the edges first. Pieces cut from one picture touch, and the strip match can take a
    /// wrong place for them with a fair score. Only a clear edge result (0.6 or more) is taken here.
    pub fn edge_first(&mut self, b: &Piece, anchors: &[Piece]) -> Option<Found> {
        if !self.params.thin {
            return None;
        }
        self.edge(b, anchors).ok().filter(|f| f.score >= 0.6)
    }

    fn edge(&mut self, b: &Piece, anchors: &[Piece]) -> Result<Found, Fail> {
        let mut pick: Option<(&Piece, Pair)> = None;
        let mut reason = "no placed piece next to it".to_string();
        for a in anchors {
            match Pair::new(a, b) {
                Ok(pair) => {
                    if pick.as_ref().is_none_or(|(_, best)| pair.shared > best.shared) {
                        pick = Some((a, pair));
                    }
                }
                Err(why) => reason = why,
            }
        }
        let Some((a, pair)) = pick else {
            return Err(Fail::Why(reason));
        };
        let (Some(scan_a), Some(scan_b)) = (self.images.get(&a.id).cloned(), self.images.get(&b.id).cloned()) else {
            return Err(Fail::Why("the scan is missing".to_string()));
        };
        (self.say)("Matching the edges\u{2026}".to_string());
        let longest = [a, b].iter().map(|p| p.w.max(p.h)).max().map_or(1.0, f64::from);
        let f1 = (COARSE_SIDE / longest).min(1.0);
        let side_b = pair.side_a.opposite();
        let (sa, sb) = (
            strip_of(&mut self.cache, a, &scan_a, f1, pair.qa, pair.side_a),
            strip_of(&mut self.cache, b, &scan_b, f1, pair.qb, side_b),
        );
        let (na, nb) = (sa.len() / strip::DEPTH, sb.len() / strip::DEPTH);
        if na.min(nb) < 32 {
            return Err(Fail::Why("the pieces are too small".to_string()));
        }
        // where `b` starts along the cut, against where `a` starts: the grid's offset first, then the search
        let (a_start, b_start) = if pair.horizontal { (a.y - pair.ha / 2.0, b.y - pair.hb / 2.0) } else { (a.x - pair.wa / 2.0, b.x - pair.wb / 2.0) };
        let centre = ((b_start - a_start) * f1).round() as i64;
        let reach = ((REACH * na.max(nb) as f64).ceil() as i64).max(4);
        let coarse = strip::curve(&sa, &sb, centre, reach, SHARE);
        let Some((s1, sure)) = strip::lowest(&coarse, APART) else {
            return Err(Fail::Why("too little of the edges face each other".to_string()));
        };
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Fail::Cancelled);
        }
        if sure < MIN_SURE {
            return Err(Fail::Why(format!("the edges do not show where it joins (sure {sure:.2})")));
        }
        // the second pass: the same on finer maps, close round the first result
        let f2 = (FINE_SIDE / longest).min(1.0);
        let mut shift = s1 / f1;
        if f2 >= f1 * 1.2 {
            let (fa, fb) = (
                strip_of(&mut self.cache, a, &scan_a, f2, pair.qa, pair.side_a),
                strip_of(&mut self.cache, b, &scan_b, f2, pair.qb, side_b),
            );
            let ratio = f2 / f1;
            let fine = strip::curve(&fa, &fb, (s1 * ratio).round() as i64, (2.0 * ratio).ceil() as i64 + 3, SHARE);
            if let Some((s2, _)) = strip::lowest(&fine, (APART as f64 * ratio) as i64) {
                shift = s2 / f2;
            }
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Fail::Cancelled);
        }
        // `b` touches `a` on the cut side, and starts `shift` further along the cut than `a`
        let (x, y) = if pair.horizontal {
            let x = if pair.side_a == Side::Right { a.x + (pair.wa + pair.wb) / 2.0 } else { a.x - (pair.wa + pair.wb) / 2.0 };
            (x, a.y - pair.ha / 2.0 + shift + pair.hb / 2.0)
        } else {
            let y = if pair.side_a == Side::Bottom { a.y + (pair.ha + pair.hb) / 2.0 } else { a.y - (pair.ha + pair.hb) / 2.0 };
            (a.x - pair.wa / 2.0 + shift + pair.wb / 2.0, y)
        };
        Ok(Found { x, y, rot: b.rot, score: sure, unsure: false, edge: true })
    }
}
