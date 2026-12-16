//! Where the sheet sits on the stage and how large it is shown (html `state.view`, `fit`, `zoomAt`).
//!
//! Positions are in points from the top left of the stage. The zoom limits are in screen pixels per
//! sheet pixel (html .005 and 8), so `s` is in points per sheet pixel and is scaled by the display scale.

use crate::model::piece::Bounds;

const MIN_ZOOM: f64 = 0.005;
const MAX_ZOOM: f64 = 8.0;
/// Free space round the sheet after `fit`, in points (html 30).
const FIT_PAD: f64 = 30.0;

#[derive(Clone, Copy)]
pub struct View {
    /// Where the sheet origin lies, from the top left of the stage.
    pub x: f64,
    pub y: f64,
    /// Points per sheet pixel.
    pub s: f64,
}

impl Default for View {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, s: 0.1 }
    }
}

impl View {
    fn limited(s: f64, ppp: f64) -> f64 {
        s.clamp(MIN_ZOOM / ppp, MAX_ZOOM / ppp)
    }

    /// Stage position of a sheet point.
    pub fn to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.s + self.x, y * self.s + self.y)
    }

    /// Sheet point under a stage position.
    pub fn to_sheet(&self, sx: f64, sy: f64) -> (f64, f64) {
        ((sx - self.x) / self.s, (sy - self.y) / self.s)
    }

    /// Screen pixels per sheet pixel.
    pub fn pixels(&self, ppp: f64) -> f64 {
        self.s * ppp
    }

    /// The zoom as shown to the user: percent of screen pixels per sheet pixel.
    pub fn percent(&self, ppp: f64) -> f64 {
        self.pixels(ppp) * 100.0
    }

    /// Shows all of `b` in a stage of `w` x `h` points, centred.
    pub fn fit(&mut self, b: &Bounds, w: f64, h: f64, ppp: f64) {
        let aw = (w - FIT_PAD * 2.0).max(20.0);
        let ah = (h - FIT_PAD * 2.0).max(20.0);
        let s = Self::limited((aw / b.w().max(1.0)).min(ah / b.h().max(1.0)), ppp);
        self.s = s;
        self.x = (w - b.w() * s) / 2.0 - b.min_x * s;
        self.y = (h - b.h() * s) / 2.0 - b.min_y * s;
    }

    /// Zooms by `factor`, keeping the sheet point under (sx, sy) where it is.
    pub fn zoom_at(&mut self, sx: f64, sy: f64, factor: f64, ppp: f64) {
        if !factor.is_finite() || factor == 1.0 {
            return;
        }
        let next = Self::limited(self.s * factor, ppp);
        let k = next / self.s;
        self.x = sx - (sx - self.x) * k;
        self.y = sy - (sy - self.y) * k;
        self.s = next;
    }

    /// One sheet pixel per screen pixel, about (cx, cy).
    pub fn actual(&mut self, cx: f64, cy: f64, ppp: f64) {
        let k = 1.0 / ppp / self.s;
        self.x = cx - (cx - self.x) * k;
        self.y = cy - (cy - self.y) * k;
        self.s = 1.0 / ppp;
    }
}
