//! One Auto-Fix run (html `autoFixRun` 3420-3471, `afRegrid` 3183): quarter turns, pieces the
//! user has not touched back on the grid, matched pieces onto their overlap, big groups turned upright,
//! rows and columns from the result.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use super::bed::{page_box, Shot};
use super::flip;
use super::lines;
use super::mask::grey;
use super::orient::orient;
use super::solve::{solve, Node};
use crate::io::decode::Scan;
use crate::model::grid::{self, MAX_SCANS};
use crate::model::piece::{Crop, Piece};

/// Long side of a match map in pixels (html `AFM`).
const MAP_SIDE: f64 = 256.0;
/// Width of the copy the ink direction is read from (html `AF.W`).
const INK_WIDTH: usize = 384;

pub struct Arranged {
    /// All pieces of the sheet, the fixed ones as they were.
    pub pieces: Vec<Piece>,
    pub rows: usize,
    pub cols: usize,
    /// Pieces placed from a sure match: the aligner may start its search from there.
    pub matched: Vec<u32>,
    /// Which way is up is a guess.
    pub guess: bool,
}

pub enum Stop {
    Cancelled,
    Why(String),
}

fn label(p: &Piece) -> String {
    format!("R{}C{}", p.row + 1, p.col + 1)
}

/// The quarter turn the piece has now: 0, 90, 180 or 270.
pub(super) fn quarter(p: &Piece) -> u32 {
    ((p.rot / 90.0).round() as i64).rem_euclid(4) as u32 * 90
}

/// `targets` are fixed up, the other visible pieces are what they are matched against. `whole`: all
/// pieces, with the alignment to follow (untouched ones go back on the grid). `butt`: Side by side mode (design
/// D55), no edge match.
#[allow(clippy::too_many_arguments)]
pub fn run(
    mut pieces: Vec<Piece>,
    images: &HashMap<u32, Arc<Scan>>,
    targets: &[u32],
    whole: bool,
    (mut rows, mut cols, overlap): (usize, usize, f64),
    butt: bool,
    cancel: &AtomicBool,
    say: &dyn Fn(String),
) -> Result<Arranged, Stop> {
    let index = |id: &u32| pieces.iter().position(|p| p.id == *id);
    let work: Vec<usize> = targets.iter().filter_map(index).collect();
    let fixed: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].visible && !work.contains(&i)).collect();
    // fixed pieces first, as html: node -> piece
    let owner: Vec<usize> = fixed.iter().chain(&work).copied().collect();
    let mut scans = Vec::with_capacity(owner.len());
    let began = Instant::now();
    for &i in &owner {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        let p = &pieces[i];
        say(format!("Analysing {}\u{2026}", label(p)));
        let scan = images.get(&p.id).map(Arc::clone).ok_or_else(|| Stop::Why(format!("{}: the scan is missing.", label(p))))?;
        scans.push(scan);
    }
    // ink direction and page box: each piece stands alone
    let sizes: Vec<(u32, u32)> = owner.iter().map(|&i| (pieces[i].w, pieces[i].h)).collect();
    let (inks, pages): (Vec<_>, Vec<_>) = crate::par::map(scans.len(), |k| {
        let (scan, (w, h)) = (&scans[k], sizes[k]);
        let height = ((INK_WIDTH as f64 * f64::from(h) / f64::from(w.max(1))).round() as usize).max(1);
        let mut ink = orient(&grey(&scan.preview, INK_WIDTH, height), INK_WIDTH, height);
        // letter shapes need the full preview (design D38)
        let (pw, ph) = (scan.preview.w as usize, scan.preview.h as usize);
        if !ink.ambiguous && pw > 0 && ph > 0 {
            ink.text = lines::vote(&grey(&scan.preview, pw, ph), pw, ph, ink.vertical);
        }
        (ink, page_box(&Shot::new(&scan.preview, INK_WIDTH)))
    })
    .into_iter()
    .unzip();
    for (k, ink) in inks.iter().enumerate() {
        if ink.text != 0.0 {
            crate::diag::note(format!("Text lines {}: vote {:+.2} for the {} turn", label(&pieces[owner[k]]), ink.text, if ink.vertical { 90 } else { 0 }));
        }
    }
    let analysed = began.elapsed();
    // one map scale for every piece, so shifts between maps are comparable
    let longest = pieces.iter().map(|p| p.w.max(p.h)).max().unwrap_or(1).max(1);
    let scale = MAP_SIDE / f64::from(longest);
    let nodes: Vec<Node> = owner
        .iter()
        .zip(&scans)
        .zip(inks)
        .enumerate()
        .map(|(k, ((&i, scan), ink))| {
            let p = &pieces[i];
            Node { pic: &scan.preview, w: p.w, h: p.h, page: pages[k], row: p.row, col: p.col, turn: quarter(p), fixed: k < fixed.len(), orient: ink }
        })
        .collect();
    let matching = |a: usize, b: usize| say(format!("Matching {} with {}\u{2026}", label(&pieces[owner[a]]), label(&pieces[owner[b]])));
    // side by side (design D55): nothing overlaps, so no edge match is tried; each piece keeps its quarter turn
    // and the grid places it
    let solution = if nodes.len() > 1 && !butt { Some(solve(&nodes, scale, cancel, &matching).ok_or(Stop::Cancelled)?) } else { None };
    let solved = began.elapsed();

    let untouched: Vec<bool> = pieces
        .iter()
        .map(|p| {
            let (x, y) = p.image_centre();
            (x - p.laid.0).hypot(y - p.laid.1) < 2.0
        })
        .collect();
    let mut guess = solution.as_ref().is_some_and(|s| s.guess);
    let mut turns: Vec<u32> = nodes.iter().map(|n| n.turn).collect();
    for k in fixed.len()..nodes.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        say(format!("Fixing {}\u{2026}", label(&pieces[owner[k]])));
        let theta = match solution.as_ref().and_then(|s| s.turns[k]) {
            Some(turn) => turn,
            // side by side: scans from the internet lie upright; the ink guess turned a piece 180 degrees on the
            // first click and back on the second, so each piece keeps its turn
            None if butt => nodes[k].turn,
            None => {
                // no match at all: the piece's own ink decides (html `afTheta`)
                let (o, now) = (&nodes[k].orient, nodes[k].turn);
                let vertical = if o.ambiguous { now % 180 == 90 } else { o.vertical };
                let (base, e) = if vertical { (90, o.ev) } else { (0, o.eh) };
                // letter shapes count beside the ink balance (design D38)
                let s = e + o.text;
                guess |= work.len() > 1 && s.abs() < 0.1;
                if s.abs() >= 0.05 {
                    if o.text != 0.0 && (e.abs() < 0.05 || (e < 0.0) != (s < 0.0)) {
                        crate::diag::note(format!("Which way up {}: from text lines (vote {:+.2}, ink {e:+.2})", label(&pieces[owner[k]]), o.text));
                    }
                    base + if s < 0.0 { 180 } else { 0 }
                } else if now % 180 == base {
                    now
                } else {
                    base
                }
            }
        };
        turns[k] = theta;
        // about the centre of the whole image; a small tilt stays
        let p = &mut pieces[owner[k]];
        let (cx, cy) = p.image_centre();
        p.rot = f64::from(theta) + (p.rot - 90.0 * (p.rot / 90.0).round());
        p.set_image_centre(cx, cy);
        p.recrop(Crop::default());
        p.score = None;
        p.warn = false;
    }
    // letter-shape vote of each piece and the turn it is for, for the group turn below
    let texts: HashMap<usize, (f64, u32)> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.orient.text != 0.0)
        .map(|(k, n)| (owner[k], (n.orient.text, if n.orient.vertical { 90 } else { 0 })))
        .collect();
    drop(nodes);

    if whole {
        for &i in &work {
            // side by side (design D60): nothing is matched, so every piece goes back to its cell, also one
            // that was dragged away
            if untouched[i] || butt {
                let at = if butt {
                    grid::corner_centre(&pieces, rows, cols, overlap, &pieces[i])
                } else {
                    grid::cell_centre(&pieces, rows, cols, overlap, (pieces[i].row, pieces[i].col))
                };
                let p = &mut pieces[i];
                (p.x, p.y) = at;
                p.laid = p.image_centre();
            }
        }
    }

    let mut matched = Vec::new();
    for place in solution.iter().flat_map(|s| &s.places) {
        let half = |p: &Piece, turn: u32| {
            let (w, h) = (f64::from(p.w) / 2.0, f64::from(p.h) / 2.0);
            if turn % 180 == 90 {
                (h, w)
            } else {
                (w, h)
            }
        };
        // top left of a node's match map (its page box) in its turned, uncropped image
        let corner = |p: &Piece, node: usize| {
            let (b, w, h) = (&pages[node], f64::from(p.w), f64::from(p.h));
            match turns[node] {
                90 => ((1.0 - b.b) * h, b.l * w),
                180 => ((1.0 - b.r) * w, (1.0 - b.b) * h),
                270 => (b.t * h, (1.0 - b.r) * w),
                _ => (b.l * w, b.t * h),
            }
        };
        let parent = &pieces[owner[place.parent]];
        let ((px, py), (pw, ph), (pox, poy)) = (parent.image_centre(), half(parent, turns[place.parent]), corner(parent, place.parent));
        let child = &mut pieces[owner[place.node]];
        let ((cw, ch), (cox, coy)) = (half(child, turns[place.node]), corner(child, place.node));
        child.set_image_centre(px - pw + pox + place.x as f64 / scale - cox + cw, py - ph + poy + place.y as f64 / scale - coy + ch);
        matched.push(child.id);
    }

    // 2 x 2 and larger: the group's turn is decided from the pieces put together
    for group in solution.iter().flat_map(|s| &s.groups).filter(|g| g.len() >= 4) {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        let list: Vec<usize> = group.iter().map(|&k| owner[k]).collect();
        flip::orient_group(&mut pieces, &list, images, &texts);
    }

    let secs = |d: std::time::Duration| d.as_secs_f64();
    crate::diag::note(format!(
        "Auto-Fix detail: analyse {:.2} s, match {:.2} s, place + group turn {:.2} s",
        secs(analysed),
        secs(solved - analysed),
        secs(began.elapsed() - solved)
    ));
    let visible: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].visible).collect();
    if work.len() > 1 && work.len() == visible.len() && matched.len() == work.len() - 1 {
        if let Some((cells, r, c)) = regrid(&pieces, &visible) {
            for (&i, (row, col)) in visible.iter().zip(cells) {
                (pieces[i].row, pieces[i].col) = (row, col);
            }
            (rows, cols) = (r, c);
        }
    }
    Ok(Arranged { pieces, rows, cols, matched, guess })
}

/// Group number of each value: a new group starts where the gap to the value before is over `gap`.
fn groups(values: &[f64], gap: f64) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut of = vec![0; values.len()];
    let mut group = 0;
    for pair in order.windows(2) {
        if values[pair[1]] - values[pair[0]] > gap {
            group += 1;
        }
        of[pair[1]] = group;
    }
    (of, group + 1)
}

/// Cells for the pieces from where they lie now, with the grid size. `None` when they fit no grid.
fn regrid(pieces: &[Piece], list: &[usize]) -> Option<(Vec<(usize, usize)>, usize, usize)> {
    let count = list.len() as f64;
    let (mut mean_w, mut mean_h) = (0.0, 0.0);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for &i in list {
        let (w, h) = pieces[i].extent();
        mean_w += w / count;
        mean_h += h / count;
        let (x, y) = pieces[i].image_centre();
        xs.push(x);
        ys.push(y);
    }
    // a quarter piece apart is another row or column; finer when two pieces would share a cell
    for share in [0.25, 0.1, 0.03] {
        let ((row, rows), (col, cols)) = (groups(&ys, share * mean_h), groups(&xs, share * mean_w));
        let cells: Vec<(usize, usize)> = row.into_iter().zip(col).collect();
        let mut unique = cells.clone();
        unique.sort_unstable();
        unique.dedup();
        if rows <= 12 && cols <= 12 && rows * cols <= MAX_SCANS && unique.len() == list.len() {
            return Some((cells, rows, cols));
        }
    }
    None
}
