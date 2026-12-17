//! Crop the whole stitched image with the mouse (design D22): the edges and corners of the output canvas
//! under the pointer, what a drag does to the margins, and how it is drawn. Also the gridlines.

use eframe::egui::{pos2, vec2, Color32, CursorIcon, Painter, Pos2, Rect, Stroke, StrokeKind};

use super::camera::View;
use crate::model::crop::Side;
use crate::model::frame::Frame;
use crate::model::piece::Bounds;
use crate::ui::theme;

/// How close to an edge the pointer takes hold of it, in points.
const REACH: f32 = 12.0;
/// Side of a square handle in points.
const HANDLE: f32 = 10.0;
/// Over what is cut away while the edges are dragged.
const DIM: u8 = 158;
/// Distance between two gridlines in points.
const GRID: f32 = 48.0;

/// The edges a drag moves: one, or two at a corner.
#[derive(Clone, Copy)]
pub struct Grip {
    l: bool,
    t: bool,
    r: bool,
    b: bool,
}

impl Grip {
    /// The margins with the held edges at the sheet point. `b` is the box round the pieces.
    pub fn drag(self, mut frame: Frame, b: Bounds, x: f64, y: f64) -> Frame {
        if self.l {
            frame = frame.with(Side::Left, b.min_x - x, b);
        }
        if self.r {
            frame = frame.with(Side::Right, x - b.max_x, b);
        }
        if self.t {
            frame = frame.with(Side::Top, b.min_y - y, b);
        }
        if self.b {
            frame = frame.with(Side::Bottom, y - b.max_y, b);
        }
        frame
    }

    pub fn cursor(self) -> CursorIcon {
        match (self.l || self.r, self.t || self.b) {
            (true, true) if (self.l && self.t) || (self.r && self.b) => CursorIcon::ResizeNwSe,
            (true, true) => CursorIcon::ResizeNeSw,
            (true, false) => CursorIcon::ResizeHorizontal,
            _ => CursorIcon::ResizeVertical,
        }
    }
}

/// Where the sheet box `b` lies on the screen.
pub fn on_screen(b: &Bounds, view: View, stage: Rect) -> Rect {
    let at = |x: f64, y: f64| {
        let (sx, sy) = view.to_screen(x, y);
        pos2(stage.min.x + sx as f32, stage.min.y + sy as f32)
    };
    Rect::from_min_max(at(b.min_x, b.min_y), at(b.max_x, b.max_y))
}

/// The edges of the canvas `r` (screen) that the pointer at `p` can take hold of.
pub fn hit(r: Rect, p: Pos2) -> Option<Grip> {
    let in_x = p.x > r.left() - REACH && p.x < r.right() + REACH;
    let in_y = p.y > r.top() - REACH && p.y < r.bottom() + REACH;
    let (dl, dr) = ((p.x - r.left()).abs(), (p.x - r.right()).abs());
    let (dt, db) = ((p.y - r.top()).abs(), (p.y - r.bottom()).abs());
    // when both opposite edges are within reach the nearer one wins
    let g = Grip {
        l: in_y && dl < REACH && dl <= dr,
        r: in_y && dr < REACH && dr < dl,
        t: in_x && dt < REACH && dt <= db,
        b: in_x && db < REACH && db < dt,
    };
    (g.l || g.r || g.t || g.b).then_some(g)
}

/// Covers the stage outside the canvas `r`: dimmed while the edges are dragged, else hidden.
pub fn outside(painter: &Painter, stage: Rect, r: Rect, editing: bool) {
    let colour = if editing { Color32::from_black_alpha(DIM) } else { theme::STAGE };
    let inner = r.intersect(stage);
    if !inner.is_positive() {
        painter.rect_filled(stage, 0.0, colour);
        return;
    }
    let strips = [
        Rect::from_min_max(stage.min, pos2(stage.right(), inner.top())),
        Rect::from_min_max(pos2(stage.left(), inner.bottom()), stage.max),
        Rect::from_min_max(pos2(stage.left(), inner.top()), pos2(inner.left(), inner.bottom())),
        Rect::from_min_max(pos2(inner.right(), inner.top()), pos2(stage.right(), inner.bottom())),
    ];
    for strip in strips {
        if strip.is_positive() {
            painter.rect_filled(strip, 0.0, colour);
        }
    }
}

/// The frame and its eight handles.
pub fn handles(painter: &Painter, r: Rect) {
    painter.rect_stroke(r, 0.0, Stroke::new(2.0, theme::ACCENT_TEXT), StrokeKind::Middle);
    let c = r.center();
    let spots = [
        r.left_top(),
        pos2(c.x, r.top()),
        r.right_top(),
        pos2(r.left(), c.y),
        pos2(r.right(), c.y),
        r.left_bottom(),
        pos2(c.x, r.bottom()),
        r.right_bottom(),
    ];
    for spot in spots {
        painter.rect_filled(Rect::from_center_size(spot, vec2(HANDLE, HANDLE)), 0.0, theme::ACCENT_TEXT);
    }
}

/// Level and plumb lines over the whole stage, one of each through its middle. They stay put on the
/// screen while the image turns under them.
pub fn gridlines(painter: &Painter, stage: Rect) {
    let c = stage.center();
    let line = |offset: i32| {
        let alpha = if offset == 0 { 190 } else { 95 };
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(236, 72, 153, alpha))
    };
    let across = (stage.width() / 2.0 / GRID) as i32;
    for i in -across..=across {
        painter.vline(c.x + i as f32 * GRID, stage.y_range(), line(i));
    }
    let down = (stage.height() / 2.0 / GRID) as i32;
    for i in -down..=down {
        painter.hline(stage.x_range(), c.y + i as f32 * GRID, line(i));
    }
}
