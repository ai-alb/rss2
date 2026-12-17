//! The frame round the stitched image (design D16): margins that grow the output canvas or cut it, and
//! the whole-image turn (design D18). No html twin, the html has neither.

use super::crop::Side;
use super::piece::Bounds;
use super::sheet::Sheet;

/// Fewest pixels the canvas keeps along each axis.
pub const MIN_CANVAS: f64 = 50.0;
/// Largest margin either way, a guard against typing mistakes.
const LIMIT: f64 = 100_000.0;

/// Margins in sheet pixels round the box of the visible pieces. Plus grows the canvas, minus cuts it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Frame {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Frame {
    /// No margin on any side: the canvas is the box of the pieces.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The margin of one side.
    pub fn get(&self, side: Side) -> i32 {
        match side {
            Side::Left => self.l,
            Side::Top => self.t,
            Side::Right => self.r,
            Side::Bottom => self.b,
        }
    }

    /// These margins with one side at `value` (whole pixels), for the box `b` round the pieces. The
    /// canvas keeps at least `MIN_CANVAS` pixels.
    pub fn with(mut self, side: Side, value: f64, b: Bounds) -> Self {
        if !value.is_finite() {
            return self;
        }
        let (other, span) = match side {
            Side::Left => (self.r, b.w()),
            Side::Right => (self.l, b.w()),
            Side::Top => (self.b, b.h()),
            Side::Bottom => (self.t, b.h()),
        };
        let least = (MIN_CANVAS - span - f64::from(other)).ceil().clamp(-LIMIT, LIMIT);
        self.set(side, value.round().clamp(-LIMIT, LIMIT).max(least) as i32);
        self
    }

    fn set(&mut self, side: Side, v: i32) {
        match side {
            Side::Left => self.l = v,
            Side::Top => self.t = v,
            Side::Right => self.r = v,
            Side::Bottom => self.b = v,
        }
    }

    /// The margins after the picture turned by `k` quarter turns clockwise: the top one goes to the
    /// right, the right one to the bottom, and so on.
    pub fn quarter(self, k: i32) -> Self {
        match k.rem_euclid(4) {
            1 => Self { l: self.b, t: self.l, r: self.t, b: self.r },
            2 => Self { l: self.r, t: self.b, r: self.l, b: self.t },
            3 => Self { l: self.t, t: self.r, r: self.b, b: self.l },
            _ => self,
        }
    }

    /// The box `b` with the margins put on. Each side keeps at least `MIN_CANVAS` pixels.
    pub fn apply(&self, b: Bounds) -> Bounds {
        let mut c = Bounds { min_x: b.min_x - f64::from(self.l), min_y: b.min_y - f64::from(self.t), max_x: b.max_x + f64::from(self.r), max_y: b.max_y + f64::from(self.b) };
        if c.max_x - c.min_x < MIN_CANVAS {
            c.max_x = c.min_x + MIN_CANVAS;
        }
        if c.max_y - c.min_y < MIN_CANVAS {
            c.max_y = c.min_y + MIN_CANVAS;
        }
        c
    }
}

/// Where a piece lay when a turn with the mouse began.
#[derive(Clone, Copy)]
pub struct Held {
    id: u32,
    x: f64,
    y: f64,
    rot: f64,
}

impl Sheet {
    /// The poses of the visible pieces.
    pub fn held(&self) -> Vec<Held> {
        self.pieces.iter().filter(|p| p.visible).map(|p| Held { id: p.id, x: p.x, y: p.y, rot: p.rot }).collect()
    }

    /// Puts the held pieces `degrees` (clockwise) from where they lay, about `centre`. Always counted
    /// from the held poses, so a long drag adds up no error. The caller takes the undo step.
    pub fn turn_held(&mut self, held: &[Held], centre: (f64, f64), degrees: f64) {
        let ((cx, cy), (s, c)) = (centre, degrees.to_radians().sin_cos());
        for h in held {
            if let Some(p) = self.piece_mut(h.id) {
                let (dx, dy) = (h.x - cx, h.y - cy);
                p.x = cx + c * dx - s * dy;
                p.y = cy + s * dx + c * dy;
                p.rot = h.rot + degrees;
                p.warn = false;
            }
        }
    }

    /// The output canvas: the box round the visible pieces with the frame on.
    pub fn canvas(&self) -> Option<Bounds> {
        self.bounds().map(|b| self.frame.apply(b))
    }

    /// What the canvas view shows: the pieces and the canvas together.
    pub fn shown(&self) -> Option<Bounds> {
        let b = self.bounds()?;
        let c = self.frame.apply(b);
        Some(Bounds { min_x: b.min_x.min(c.min_x), min_y: b.min_y.min(c.min_y), max_x: b.max_x.max(c.max_x), max_y: b.max_y.max(c.max_y) })
    }

    /// Sets one margin (whole pixels). The canvas keeps at least `MIN_CANVAS` pixels. Changes close
    /// together share one undo step.
    pub fn set_frame_side(&mut self, side: Side, value: f64) {
        let Some(b) = self.bounds() else {
            return;
        };
        let next = self.frame.with(side, value, b);
        if next == self.frame {
            return;
        }
        // piece ids start at 1, so 0 stands for the frame
        self.remember_once(0, "frame", "canvas size");
        self.frame = next;
    }

    /// Makes all four borders a step wider (`way` 1) or narrower (-1). The step is half a percent of
    /// the long side.
    pub fn step_borders(&mut self, way: i32) {
        let Some(b) = self.bounds() else {
            return;
        };
        let step = (b.w().max(b.h()) * 0.005).round().max(2.0) * f64::from(way);
        let mut next = self.frame;
        for side in [Side::Left, Side::Top, Side::Right, Side::Bottom] {
            next = next.with(side, f64::from(next.get(side)) + step, b);
        }
        if next == self.frame {
            return;
        }
        self.remember_once(0, "frame", "canvas size");
        self.frame = next;
    }

    /// Takes all margins away.
    pub fn reset_frame(&mut self) {
        if self.frame.is_empty() {
            return;
        }
        self.remember("reset canvas");
        self.frame = Frame::default();
    }

    /// Turns every visible piece by `degrees` (clockwise) about the middle of the box round them. The
    /// poses change, the scans are not resampled. A multiple of 90 turns the margins too. False when
    /// there is nothing to turn. Turns close together share one undo step, quarter turns get their own.
    pub fn turn_all(&mut self, degrees: f64) -> bool {
        let Some(b) = self.bounds() else {
            return false;
        };
        if !degrees.is_finite() {
            return false;
        }
        let quarters = degrees / 90.0;
        let k = quarters.round();
        let exact = (quarters - k).abs() < 1e-9 && k != 0.0;
        if exact {
            self.remember(if k > 0.0 { "turn image 90\u{b0} right" } else { "turn image 90\u{b0} left" });
        } else {
            self.remember_once(0, "turn all", "turn image");
        }
        let (cx, cy) = ((b.min_x + b.max_x) / 2.0, (b.min_y + b.max_y) / 2.0);
        // right angles use exact sine and cosine, so the pieces stay on whole pixels
        let (s, c) = if exact {
            match (k as i64).rem_euclid(4) {
                0 => (0.0, 1.0),
                1 => (1.0, 0.0),
                2 => (0.0, -1.0),
                _ => (-1.0, 0.0),
            }
        } else {
            degrees.to_radians().sin_cos()
        };
        for p in self.pieces.iter_mut().filter(|p| p.visible) {
            let (dx, dy) = (p.x - cx, p.y - cy);
            p.x = cx + c * dx - s * dy;
            p.y = cy + s * dx + c * dy;
            p.rot += degrees;
            p.warn = false;
        }
        if exact {
            self.frame = self.frame.quarter(k as i32);
        }
        true
    }
}
