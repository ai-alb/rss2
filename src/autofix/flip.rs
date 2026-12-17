//! Which way is up for pieces that are already put together: the turn of a matched group and the
//! upside-down check of the whole layout (html `afAssemble` to `afOrientGroup` 3343-3415, 4573-4596).

use std::collections::HashMap;
use std::sync::Arc;
use std::thread;

use super::arrange::quarter;
use super::orient::orient;
use crate::io::decode::Scan;
use crate::io::thumb::Thumb;
use crate::model::piece::{Bounds, Piece};

/// Long side of the assembled picture in pixels.
const LONG: f64 = 900.0;

fn bounds(pieces: &[Piece], list: &[usize]) -> Option<Bounds> {
    let mut found: Option<Bounds> = None;
    for &i in list {
        for (x, y) in pieces[i].corners() {
            let b = found.get_or_insert(Bounds { min_x: x, min_y: y, max_x: x, max_y: y });
            (b.min_x, b.min_y) = (b.min_x.min(x), b.min_y.min(y));
            (b.max_x, b.max_y) = (b.max_x.max(x), b.max_y.max(y));
        }
    }
    found
}

/// Grey picture of the pieces as they lie.
struct Sheetlet {
    w: usize,
    h: usize,
    luma: Vec<u8>,
}

/// Grey of the scan's preview at (`x`, `y`) in preview pixels, blended from the four pixels around
/// it, inside `area` (left, top, right, bottom) only. This is how the html's canvas draws a piece into
/// the assembled picture: averaging the whole footprint instead greys out small type and changes the
/// heading cue.
fn sample(pic: &Thumb, x: f64, y: f64, area: [usize; 4]) -> u8 {
    let [left, top, right, bottom] = area;
    let x = (x - 0.5).clamp(left as f64, right as f64);
    let y = (y - 0.5).clamp(top as f64, bottom as f64);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(right), (y0 + 1).min(bottom));
    let (tx, ty) = (x - x0 as f64, y - y0 as f64);
    let at = |x: usize, y: usize, c: usize| f64::from(pic.rgba[(y * pic.w as usize + x) * 4 + c]);
    let mix = |c: usize| {
        let upper = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
        let lower = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
        (upper * (1.0 - ty) + lower * ty).round() as u32
    };
    ((mix(0) * 77 + mix(1) * 150 + mix(2) * 29) >> 8) as u8
}

/// One piece as it is drawn into the assembled picture.
struct Drawn<'a> {
    pic: &'a Thumb,
    /// The cropped part in preview pixels: left, top, width, height.
    at: (f64, f64, f64, f64),
    inside: [usize; 4],
    /// The cropped part in image pixels: width, height.
    size: (f64, f64),
    sin: f64,
    cos: f64,
    /// Centre of the piece in the layout.
    x: f64,
    y: f64,
    /// Output rows and columns its box can cover, `from..to`.
    rows: (usize, usize),
    cols: (usize, usize),
}

/// The listed pieces drawn at their places on white, later ones on top. `None` for fewer than two. The
/// rows are shared out over the cores; each band draws the pieces in the same order, so the picture is the
/// one a single pass makes.
fn assemble(pieces: &[Piece], list: &[usize], images: &HashMap<u32, Arc<Scan>>) -> Option<Sheetlet> {
    if list.len() < 2 {
        return None;
    }
    let b = bounds(pieces, list)?;
    let k = (LONG / b.w().max(b.h()).max(1.0)).min(1.0);
    let (w, h) = (((b.w() * k).ceil() as usize).max(8), ((b.h() * k).ceil() as usize).max(8));
    let mut drawn: Vec<Drawn> = Vec::with_capacity(list.len());
    for &i in list {
        let p = &pieces[i];
        let Some(scan) = images.get(&p.id) else {
            continue;
        };
        let pic = &scan.preview;
        let (sw, sh) = (pic.w as usize, pic.h as usize);
        if sw == 0 || sh == 0 || pic.rgba.len() < sw * sh * 4 {
            continue;
        }
        // the cropped part in preview pixels
        let (kx, ky) = (sw as f64 / f64::from(p.w.max(1)), sh as f64 / f64::from(p.h.max(1)));
        let (cw, ch) = p.cropped();
        let (left, top) = (f64::from(p.crop.l) * kx, f64::from(p.crop.t) * ky);
        let (rw, rh) = (f64::from(cw) * kx, f64::from(ch) * ky);
        let (x0, y0) = ((left as usize).min(sw - 1), (top as usize).min(sh - 1));
        let inside = [x0, y0, (((left + rw).ceil() as usize).max(x0 + 1) - 1).min(sw - 1), (((top + rh).ceil() as usize).max(y0 + 1) - 1).min(sh - 1)];
        let (cw, ch) = (f64::from(cw), f64::from(ch));
        let (sin, cos) = p.rot.to_radians().sin_cos();
        let Some(area) = bounds(pieces, &[i]) else {
            continue;
        };
        let px = |v: f64, min: f64, len: usize| (((v - min) * k).floor().max(0.0) as usize).min(len);
        drawn.push(Drawn {
            pic,
            at: (left, top, rw, rh),
            inside,
            size: (cw, ch),
            sin,
            cos,
            x: p.x,
            y: p.y,
            rows: (px(area.min_y, b.min_y, h), (px(area.max_y, b.min_y, h) + 1).min(h)),
            cols: (px(area.min_x, b.min_x, w), (px(area.max_x, b.min_x, w) + 1).min(w)),
        });
    }
    let mut luma = vec![255u8; w * h];
    let (min_x, min_y) = (b.min_x, b.min_y);
    let band = h.div_ceil(thread::available_parallelism().map_or(2, usize::from)).max(1);
    thread::scope(|scope| {
        for (n, part) in luma.chunks_mut(band * w).enumerate() {
            let drawn = &drawn;
            scope.spawn(move || {
                let first = n * band;
                let last = first + part.len() / w;
                for d in drawn {
                    for oy in d.rows.0.max(first)..d.rows.1.min(last) {
                        for ox in d.cols.0..d.cols.1 {
                            let (dx, dy) = (min_x + (ox as f64 + 0.5) / k - d.x, min_y + (oy as f64 + 0.5) / k - d.y);
                            let (u, v) = ((d.cos * dx + d.sin * dy) / d.size.0 + 0.5, (-d.sin * dx + d.cos * dy) / d.size.1 + 0.5);
                            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                                continue;
                            }
                            part[(oy - first) * w + ox] = sample(d.pic, d.at.0 + u * d.at.2, d.at.1 + v * d.at.3, d.inside);
                        }
                    }
                }
            });
        }
    });
    Some(Sheetlet { w, h, luma })
}

/// Height of the type at the top against the type at the bottom: over 1 means bigger type on top.
/// `None` when either band has fewer than three usable ink blobs (html `afHeightOf`).
fn type_ratio(a: &Sheetlet) -> (Option<f64>, String) {
    let (w, h) = (a.w, a.h);
    let n = w * h;
    let mut hist = [0usize; 256];
    for &v in &a.luma {
        hist[usize::from(v)] += 1;
    }
    let (mut seen, mut p85) = (0, 255i32);
    for (v, &count) in hist.iter().enumerate() {
        seen += count;
        if seen > n * 85 / 100 {
            p85 = v as i32;
            break;
        }
    }
    let ink: Vec<bool> = a.luma.iter().map(|&v| i32::from(v) < p85 - 60).collect();
    let (mut columns, mut rows) = (vec![0; w], vec![0; h]);
    for (i, _) in ink.iter().enumerate().filter(|&(_, &on)| on) {
        columns[i % w] += 1;
        rows[i / w] += 1;
    }
    let need = |len: usize| ((0.003 * len as f64).round() as usize).max(2);
    let (x0, x1, y0, y1) = super::bed::extent(&columns, &rows, need(h), need(w));
    let (bw, bh) = ((x1 - x0 + 1) as f64, (y1 - y0 + 1) as f64);
    let (area_max, short) = (0.05 * bw * bh, bw.min(bh));
    let band = (bh * 0.2).round().max(4.0);
    let mut seen = vec![false; n];
    let mut stack = Vec::new();
    let (mut top, mut bottom) = (Vec::new(), Vec::new());
    for start in 0..n {
        if !ink[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut area, mut sum_y) = (0usize, 0usize);
        let (mut left, mut right, mut up, mut down) = (w, 0, h, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            area += 1;
            sum_y += y;
            (left, right, up, down) = (left.min(x), right.max(x), up.min(y), down.max(y));
            let next = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
            for j in next.into_iter().flatten() {
                if ink[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        let (cw, ch) = ((right - left + 1) as f64, (down - up + 1) as f64);
        let shape = cw / ch;
        let seal = cw >= 0.1 * short && ch >= 0.1 * short && (0.6..=1.6).contains(&shape);
        if area < 4 || area as f64 > area_max || cw > 0.5 * bw || ch > 0.5 * bh || !(0.2..=5.0).contains(&shape) || seal {
            continue;
        }
        let centre = sum_y as f64 / area as f64;
        if centre < y0 as f64 + band {
            top.push(down - up + 1);
        } else if centre > y1 as f64 - band {
            bottom.push(down - up + 1);
        }
    }
    let blobs = format!("{}/{} blobs", top.len(), bottom.len());
    if top.len() < 3 || bottom.len() < 3 {
        return (None, format!("too few type blobs ({blobs})"));
    }
    top.sort_unstable();
    bottom.sort_unstable();
    let (t, b) = (top[top.len() / 2], bottom[bottom.len() / 2]);
    (Some(t as f64 / b as f64), format!("type top {t} px vs bottom {b} px ({blobs})"))
}

/// Turns the listed pieces 90 degrees clockwise about the centre of their box.
fn quarter_turn(pieces: &mut [Piece], list: &[usize]) {
    let Some(b) = bounds(pieces, list) else {
        return;
    };
    let (cx, cy) = (b.min_x + b.w() / 2.0, b.min_y + b.h() / 2.0);
    for &i in list {
        let p = &mut pieces[i];
        let (dx, dy) = (p.x - cx, p.y - cy);
        (p.x, p.y) = (cx - dy, cy + dx);
        p.rot += 90.0;
    }
}

/// Mean over the listed pieces of the letter-shape vote (`lines.rs`) for the way each lies now (design
/// D38). `texts`: piece index -> (vote, the turn it is for). A piece without a vote counts 0.
fn text_vote(pieces: &[Piece], list: &[usize], texts: &HashMap<usize, (f64, u32)>) -> f64 {
    let sum: f64 = list
        .iter()
        .filter_map(|i| {
            let &(vote, base) = texts.get(i)?;
            Some(match (quarter(&pieces[*i]) + 360 - base) % 360 {
                0 => vote,
                180 => -vote,
                _ => 0.0,
            })
        })
        .sum();
    sum / list.len().max(1) as f64
}

/// Turns a group of matched pieces as a whole to the quarter turn whose ink, headings and letter
/// shapes look most upright (html `afOrientGroup`, the letter shapes are design D38).
pub fn orient_group(pieces: &mut [Piece], list: &[usize], images: &HashMap<u32, Arc<Scan>>, texts: &HashMap<usize, (f64, u32)>) {
    let mut scores = [0.0f64; 4];
    let mut plain = [0.0f64; 4];
    let mut cues = Vec::new();
    for (n, score) in scores.iter_mut().enumerate() {
        let (without, with) = match assemble(pieces, list, images) {
            None => (-1.0, -1.0),
            Some(a) => {
                let o = orient(&a.luma, a.w, a.h);
                let level = if !o.ambiguous && !o.vertical { 0.25 } else { 0.0 };
                let (cue, text) = type_ratio(&a);
                let heading = match cue {
                    Some(r) if r >= 1.2 => 0.35,
                    Some(r) if r < 0.83 => -0.35,
                    _ => 0.0,
                };
                cues.push(format!("{text}, eV {:.2} eH {:.2}", o.ev, o.eh));
                let base = o.ev + 0.5 * o.eh + level + heading;
                (base, base + text_vote(pieces, list, texts))
            }
        };
        plain[n] = without;
        *score = with;
        quarter_turn(pieces, list);
    }
    let (mut best, mut best_plain) = (0, 0);
    for k in 1..4 {
        if scores[k] > scores[best] {
            best = k;
        }
        if plain[k] > plain[best_plain] {
            best_plain = k;
        }
    }
    let by_text = if best != best_plain { " (text lines)" } else { "" };
    for _ in 0..best {
        quarter_turn(pieces, list);
    }
    let shown: Vec<String> = scores.iter().map(|s| format!("{s:.2}")).collect();
    crate::diag::note(format!("Group turn: picked {best}{by_text} of scores {} ({})", shown.join(" "), cues.join("; ")));
    // the four scoring turns came full circle
    for &i in list {
        pieces[i].rot -= 360.0;
    }
}

/// Turns every visible piece 180 degrees about the middle of the layout. False when none is visible.
pub fn turn_around(pieces: &mut [Piece]) -> bool {
    let list: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].visible).collect();
    let Some(b) = bounds(pieces, &list) else {
        return false;
    };
    for &i in &list {
        let p = &mut pieces[i];
        p.rot += 180.0;
        (p.x, p.y) = (b.min_x + b.max_x - p.x, b.min_y + b.max_y - p.y);
    }
    true
}

/// True when the finished layout is clearly upside down (html `layoutFlipCheck`): the type at the
/// top and bottom decides when it is clear, else the ink balance.
pub fn upside_down(pieces: &[Piece], images: &HashMap<u32, Arc<Scan>>) -> bool {
    let list: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].visible).collect();
    let Some(a) = assemble(pieces, &list, images) else {
        return false;
    };
    let (cue, text) = type_ratio(&a);
    let turn = match cue {
        Some(r) if r < 0.83 => true,
        Some(r) if r >= 1.2 => false,
        _ => {
            let o = orient(&a.luma, a.w, a.h);
            !o.ambiguous && !o.vertical && o.ev < -0.04
        }
    };
    let ratio = cue.map_or_else(|| "none".to_string(), |r| format!("{r:.2}"));
    crate::diag::note(format!("Flip check: {text}, ratio {ratio}, turned {turn}"));
    turn
}
