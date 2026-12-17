//! Turn the whole image by dragging on the canvas (design D18): the pieces follow the pointer round the
//! middle of the layout.

use crate::model::frame::Held;
use crate::model::sheet::Sheet;

/// Closer to the middle than this (points on screen) the angle jumps about, so nothing turns.
const DEAD: f64 = 8.0;

/// One drag.
pub struct Turn {
    /// Middle of the box round the pieces when the drag began, sheet pixels. It stays for the drag.
    centre: (f64, f64),
    held: Vec<Held>,
    /// Direction of the pointer from the middle at the last step, degrees.
    last: Option<f64>,
    /// Turned so far, clockwise degrees.
    pub total: f64,
}

impl Turn {
    /// A drag that began at the sheet point, at `scale` screen points per sheet pixel. None without pieces.
    pub fn new(sheet: &Sheet, x: f64, y: f64, scale: f64) -> Option<Self> {
        let b = sheet.bounds()?;
        let mut turn = Self { centre: ((b.min_x + b.max_x) / 2.0, (b.min_y + b.max_y) / 2.0), held: sheet.held(), last: None, total: 0.0 };
        turn.last = turn.direction(x, y, scale);
        Some(turn)
    }

    fn direction(&self, x: f64, y: f64, scale: f64) -> Option<f64> {
        let (dx, dy) = (x - self.centre.0, y - self.centre.1);
        // sheet y runs down, so a growing angle is clockwise, as `rot`
        (dx.hypot(dy) * scale >= DEAD).then(|| dy.atan2(dx).to_degrees())
    }

    /// The pointer moved to the sheet point. The new total when the angle changed.
    pub fn step(&mut self, x: f64, y: f64, scale: f64) -> Option<f64> {
        let now = self.direction(x, y, scale);
        let before = std::mem::replace(&mut self.last, now);
        // the short way round
        let delta = (now? - before? + 180.0).rem_euclid(360.0) - 180.0;
        if delta == 0.0 {
            return None;
        }
        self.total += delta;
        Some(self.total)
    }

    /// Puts the pieces at the total angle.
    pub fn apply(&self, sheet: &mut Sheet) {
        sheet.turn_held(&self.held, self.centre, self.total);
    }
}
