//! Auto-align (html 1075-1763, 4510-4553): coarse-to-fine search of x, y and tilt against the
//! neighbouring pieces, then a sub-pixel polish, then a joint polish of all pieces. The search and
//! the seam work can run on the graphics card; the rest is CPU.

pub mod gpu;
mod gray;
pub mod job;
mod joint;
mod lin;
mod one;
mod polish;
mod search;

use crate::model::piece::{Bounds, Piece};

/// The alignment settings of the Align card (html 271, 284-286).
#[derive(Clone, Copy)]
pub struct Params {
    /// "Also correct rotation".
    pub rotate: bool,
    /// Largest tilt tried, degrees.
    pub max_tilt: f64,
    /// How far the search goes, as a share of the longest side.
    pub range: f64,
    /// Run Auto-Fix All & Align after scans are added.
    pub auto_load: bool,
    /// Auto-Fix: cut each scan to its page edge. Off by default: one scan alone says too little about
    /// what is margin, so the only automatic crop is the one of the stitched picture (`borders`).
    pub crop: bool,
    /// Auto-Fix: margin inside the found page edge, percent. Used only with `crop`.
    pub inset: f64,
    /// Auto-Fix & Align: after aligning, turn the stitched picture upright by its lines.
    pub straighten: bool,
    /// Auto-Fix & Align: after aligning, set the canvas so the borders have one width.
    pub borders: bool,
    /// "Pixel-exact seams (reshape if needed)": bend a scan where moving it cannot fix the seam.
    pub reshape: bool,
    /// Auto-Fix & Align: start each piece from the place the matching step found.
    pub fast_start: bool,
    /// Auto-Fix & Align, 3 or more pieces: one joint solve instead of the per-piece polish and refine.
    pub global: bool,
    /// Run the position and tilt search and the seam work on the graphics card.
    pub gpu: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { rotate: true, max_tilt: 2.0, range: 0.2, auto_load: true, crop: false, inset: 1.0, straighten: true, borders: true, reshape: true, fast_start: true, global: true, gpu: true }
    }
}

/// A piece's place while it is being aligned. `th` in radians.
#[derive(Clone, Copy)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub th: f64,
}

/// Longer side of the cropped piece.
fn long_side(p: &Piece) -> f64 {
    let (w, h) = p.cropped();
    f64::from(w.max(h))
}

fn aabb(p: &Piece) -> Bounds {
    let c = p.corners();
    let mut b = Bounds { min_x: c[0].0, min_y: c[0].1, max_x: c[0].0, max_y: c[0].1 };
    for (x, y) in c {
        b.min_x = b.min_x.min(x);
        b.min_y = b.min_y.min(y);
        b.max_x = b.max_x.max(x);
        b.max_y = b.max_y.max(y);
    }
    b
}

/// Area shared by the boxes round two pieces (html `aabbOverlap`).
fn overlap(a: &Piece, b: &Piece) -> f64 {
    let (a, b) = (aabb(a), aabb(b));
    (a.max_x.min(b.max_x) - a.min_x.max(b.min_x)).max(0.0) * (a.max_y.min(b.max_y) - a.min_y.max(b.min_y)).max(0.0)
}

/// Only the pieces that can overlap `b` inside the search window; all of them if none can
/// (html `nearAnc`).
fn near_anchors(b: &Piece, list: &[Piece], range: f64) -> Vec<Piece> {
    let area = aabb(b);
    let m = (range + 0.05) * long_side(b);
    let near: Vec<Piece> = list
        .iter()
        .filter(|a| {
            let q = aabb(a);
            q.min_x < area.max_x + m && q.max_x > area.min_x - m && q.min_y < area.max_y + m && q.max_y > area.min_y - m
        })
        .cloned()
        .collect();
    if near.is_empty() {
        list.to_vec()
    } else {
        near
    }
}
