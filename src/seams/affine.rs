//! 2 x 3 matrices as the html's `DOMMatrix`: x' = a x + c y + e, y' = b x + d y + f.

use crate::model::piece::Piece;

#[derive(Clone, Copy)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub fn translate(x: f64, y: f64) -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: x, f: y }
    }

    /// Turn by `deg` degrees clockwise (y points down).
    pub fn rotate(deg: f64) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self { a: c, b: s, c: -s, d: c, e: 0.0, f: 0.0 }
    }

    /// `self` after `o`: the point goes through `o` first (`self.multiply(o)` in the html).
    pub fn after(self, o: Self) -> Self {
        Self {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }

    pub fn inverse(self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 {
            return None;
        }
        Some(Self {
            a: self.d / det,
            b: -self.b / det,
            c: -self.c / det,
            d: self.a / det,
            e: (self.c * self.f - self.d * self.e) / det,
            f: (self.b * self.e - self.a * self.f) / det,
        })
    }

    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
}

/// Image pixels to sheet pixels (html `pxMatrix` 3971).
pub fn matrix(p: &Piece) -> Affine {
    let (w, h) = p.cropped();
    let cx = f64::from(p.crop.l) + f64::from(w) / 2.0;
    let cy = f64::from(p.crop.t) + f64::from(h) / 2.0;
    Affine::translate(p.x, p.y).after(Affine::rotate(p.rot)).after(Affine::translate(-cx, -cy))
}
