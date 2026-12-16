//! Crop with the mouse: which edges are under the pointer and how the cropped piece is shown
//! (html `cropEdgeHit` 658-668, `drawCropView` 669-683, cursors in `pointermove`).

use eframe::egui::{Color32, CursorIcon, Mesh, Painter, Pos2, Shape, Stroke, Vec2};

use crate::model::crop::Side;
use crate::model::piece::Piece;
use crate::ui::theme;

/// How close to a crop edge the pointer takes hold of it, in points (html 12).
pub const REACH: f64 = 12.0;
/// Side of a square handle in points (html 9).
const HANDLE: f32 = 9.0;
/// Html rgba(0,0,0,.62) over what is cut away.
const DIM: u8 = 158;

/// The edges a drag moves: one, or two at a corner.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Edges {
    l: bool,
    t: bool,
    r: bool,
    b: bool,
}

impl Edges {
    /// Moves the held edges to the sheet point.
    pub fn drag(self, p: &mut Piece, x: f64, y: f64) {
        // the picture stays put while the crop changes, so this holds for all four sides
        let (ix, iy) = p.to_image(x, y);
        if self.l {
            p.set_crop_side(Side::Left, ix);
        }
        if self.r {
            p.set_crop_side(Side::Right, f64::from(p.w) - ix);
        }
        if self.t {
            p.set_crop_side(Side::Top, iy);
        }
        if self.b {
            p.set_crop_side(Side::Bottom, f64::from(p.h) - iy);
        }
    }

    pub fn cursor(self) -> CursorIcon {
        let across = self.l || self.r;
        let down = self.t || self.b;
        match (across, down) {
            (true, true) if (self.l && self.t) || (self.r && self.b) => CursorIcon::ResizeNwSe,
            (true, true) => CursorIcon::ResizeNeSw,
            (true, false) => CursorIcon::ResizeHorizontal,
            _ => CursorIcon::ResizeVertical,
        }
    }
}

/// The edges within `reach` sheet pixels of the sheet point. A hidden piece has none.
pub fn hit(p: &Piece, x: f64, y: f64, reach: f64) -> Option<Edges> {
    if !p.visible {
        return None;
    }
    let (ix, iy) = p.to_image(x, y);
    let (left, right) = (f64::from(p.crop.l), f64::from(p.w) - f64::from(p.crop.r));
    let (top, bottom) = (f64::from(p.crop.t), f64::from(p.h) - f64::from(p.crop.b));
    let in_y = iy > top - reach && iy < bottom + reach;
    let in_x = ix > left - reach && ix < right + reach;
    let mut e = Edges {
        l: in_y && (ix - left).abs() < reach,
        r: in_y && (ix - right).abs() < reach,
        t: in_x && (iy - top).abs() < reach,
        b: in_x && (iy - bottom).abs() < reach,
    };
    // when both opposite edges are within reach the nearer one wins
    if e.l && e.r {
        if (ix - left).abs() < (ix - right).abs() {
            e.r = false;
        } else {
            e.l = false;
        }
    }
    if e.t && e.b {
        if (iy - top).abs() < (iy - bottom).abs() {
            e.b = false;
        } else {
            e.t = false;
        }
    }
    (e.l || e.r || e.t || e.b).then_some(e)
}

/// Dims what is cut away and draws the frame and its handles over the whole image.
pub fn overlay(painter: &Painter, p: &Piece, at: impl Fn(f64, f64) -> Pos2) {
    let image = p.image_corners().map(|(x, y)| at(x, y));
    let across: Vec2 = image[1] - image[0];
    let down: Vec2 = image[3] - image[0];
    // a point given as fractions of the image width and height
    let part = |u: f64, v: f64| image[0] + across * u as f32 + down * v as f32;
    let (w, h) = (f64::from(p.w.max(1)), f64::from(p.h.max(1)));
    let (l, r) = (f64::from(p.crop.l) / w, 1.0 - f64::from(p.crop.r) / w);
    let (t, b) = (f64::from(p.crop.t) / h, 1.0 - f64::from(p.crop.b) / h);
    // a mesh has no soft edges, so the four strips meet without seams
    let mut dim = Mesh::default();
    let colour = Color32::from_black_alpha(DIM);
    for (u0, v0, u1, v1) in [(0.0, 0.0, 1.0, t), (0.0, b, 1.0, 1.0), (0.0, t, l, b), (r, t, 1.0, b)] {
        let first = dim.vertices.len() as u32;
        for q in [part(u0, v0), part(u1, v0), part(u1, v1), part(u0, v1)] {
            dim.colored_vertex(q, colour);
        }
        dim.add_triangle(first, first + 1, first + 2);
        dim.add_triangle(first, first + 2, first + 3);
    }
    painter.add(Shape::mesh(dim));

    let frame = vec![part(l, t), part(r, t), part(r, b), part(l, b)];
    painter.add(Shape::closed_line(frame, Stroke::new(2.0, theme::ACCENT_TEXT)));

    // square handles, turned with the piece
    let ax = across.normalized() * (HANDLE / 2.0);
    let ay = down.normalized() * (HANDLE / 2.0);
    let (mu, mv) = ((l + r) / 2.0, (t + b) / 2.0);
    for (u, v) in [(l, t), (mu, t), (r, t), (l, mv), (r, mv), (l, b), (mu, b), (r, b)] {
        let c = part(u, v);
        let square = vec![c - ax - ay, c + ax - ay, c + ax + ay, c - ax + ay];
        painter.add(Shape::convex_polygon(square, theme::ACCENT_TEXT, Stroke::NONE));
    }
}
