//! Cropping (html 641-700). The picture stays where it is on the sheet while the crop changes.

use super::piece::{Crop, Piece};

/// Fewest pixels a crop leaves along each axis.
pub const MIN_LEFT: u32 = 50;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Top,
    Right,
    Bottom,
}

impl Piece {
    /// Sheet position of the centre of the whole (uncropped) image.
    pub fn image_centre(&self) -> (f64, f64) {
        let (u, v) = self.centre_shift();
        let (s, c) = self.rot.to_radians().sin_cos();
        (self.x + c * u - s * v, self.y + s * u + c * v)
    }

    /// From the centre of the cropped part to the centre of the image, in image pixels.
    fn centre_shift(&self) -> (f64, f64) {
        let k = self.crop;
        ((f64::from(k.r) - f64::from(k.l)) / 2.0, (f64::from(k.b) - f64::from(k.t)) / 2.0)
    }

    /// Moves the piece so that the centre of its whole image lies at the sheet point.
    pub fn set_image_centre(&mut self, x: f64, y: f64) {
        let (u, v) = self.centre_shift();
        let (s, c) = self.rot.to_radians().sin_cos();
        self.x = x - (c * u - s * v);
        self.y = y - (s * u + c * v);
    }

    /// The image pixel under a sheet point.
    pub fn to_image(&self, x: f64, y: f64) -> (f64, f64) {
        let (cx, cy) = self.image_centre();
        let (s, c) = self.rot.to_radians().sin_cos();
        let (dx, dy) = (x - cx, y - cy);
        (c * dx + s * dy + f64::from(self.w) / 2.0, -s * dx + c * dy + f64::from(self.h) / 2.0)
    }

    /// The four corners of the whole image in sheet pixels, from the top left, clockwise.
    pub fn image_corners(&self) -> [(f64, f64); 4] {
        let (cx, cy) = self.image_centre();
        let (hw, hh) = (f64::from(self.w) / 2.0, f64::from(self.h) / 2.0);
        let (s, c) = self.rot.to_radians().sin_cos();
        [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|(u, v)| (cx + c * u - s * v, cy + s * u + c * v))
    }

    /// Sets the crop and moves the piece's centre so that the picture does not shift.
    pub fn recrop(&mut self, crop: Crop) {
        let (wx, wy) = self.image_centre();
        self.crop = crop;
        self.set_image_centre(wx, wy);
    }

    /// Sets one side of the crop, rounded and limited so that `MIN_LEFT` pixels stay.
    pub fn set_crop_side(&mut self, side: Side, value: f64) {
        let value = if value.is_finite() { value.round().max(0.0) } else { 0.0 };
        let mut next = self.crop;
        let (other, full) = match side {
            Side::Left => (next.r, self.w),
            Side::Right => (next.l, self.w),
            Side::Top => (next.b, self.h),
            Side::Bottom => (next.t, self.h),
        };
        let most = full.saturating_sub(other).saturating_sub(MIN_LEFT);
        let value = value.min(f64::from(most)) as u32;
        match side {
            Side::Left => next.l = value,
            Side::Right => next.r = value,
            Side::Top => next.t = value,
            Side::Bottom => next.b = value,
        }
        self.recrop(next);
    }
}
