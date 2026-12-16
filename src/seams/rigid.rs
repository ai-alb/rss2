//! Moving and turning the later scan from the measured offsets (html `pxRigid` 4313, `seamRigid` 4328,
//! `pxApplyRigid` 4337).

use super::affine::matrix;
use super::measure::{median, Hit};
use crate::model::piece::Piece;

/// Shift (tx, ty) and turn `th` (radians) about the point (mx, my), in image pixels of the later scan.
pub struct Rigid {
    pub mx: f64,
    pub my: f64,
    pub tx: f64,
    pub ty: f64,
    pub th: f64,
}

/// Best turn + shift for the measured offsets: robust least squares, 6 rounds.
fn fit(ms: &[Hit]) -> Rigid {
    let mut w: Vec<f64> = ms.iter().map(|m| m.w).collect();
    let mut f = Rigid { mx: 0.0, my: 0.0, tx: 0.0, ty: 0.0, th: 0.0 };
    for _ in 0..6 {
        let (mut s, mut mx, mut my, mut tx, mut ty) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (m, wi) in ms.iter().zip(&w) {
            s += wi;
            mx += wi * m.x;
            my += wi * m.y;
            tx += wi * m.dx;
            ty += wi * m.dy;
        }
        (mx, my, tx, ty) = (mx / s, my / s, tx / s, ty / s);
        let (mut num, mut den) = (0.0, 0.0);
        for (m, wi) in ms.iter().zip(&w) {
            let (x, y) = (m.x - mx, m.y - my);
            num += wi * (x * (m.dy - ty) - y * (m.dx - tx));
            den += wi * (x * x + y * y);
        }
        let th = if den > 0.0 { num / den } else { 0.0 };
        f = Rigid { mx, my, tx, ty, th };
        w = ms
            .iter()
            .map(|m| {
                let ex = m.dx - (tx - th * (m.y - my));
                let ey = m.dy - (ty + th * (m.x - mx));
                m.w / (1.0 + (ex * ex + ey * ey))
            })
            .collect();
    }
    f
}

/// Always the shift the seam shows. A turn only where it cannot swing the far side of the scan by more
/// than half a pixel: a narrow overlap cannot tell a real tilt from stretched paper.
pub fn seam_rigid(b: &Piece, ms: &[Hit]) -> Rigid {
    let f = fit(ms);
    let (x1, y1) = (f64::from(b.w.saturating_sub(b.crop.r)), f64::from(b.h.saturating_sub(b.crop.b)));
    let (x0, y0) = (f64::from(b.crop.l), f64::from(b.crop.t));
    let mut reach = 0.0f64;
    for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let d = ms.iter().fold(1e18f64, |d, m| d.min((m.x - cx).hypot(m.y - cy)));
        reach = reach.max(d);
    }
    if f.th.abs() * reach <= 0.5 {
        return f;
    }
    let dx: Vec<f64> = ms.iter().map(|m| m.dx).collect();
    let dy: Vec<f64> = ms.iter().map(|m| m.dy).collect();
    Rigid { mx: f.mx, my: f.my, tx: median(&dx), ty: median(&dy), th: 0.0 }
}

/// Moves the crop centre of `b` by the map and turns it.
pub fn apply(b: &mut Piece, f: &Rigid) {
    let (w, h) = b.cropped();
    let (c, s) = (f.th.cos(), f.th.sin());
    let (cx, cy) = (f64::from(b.crop.l) + f64::from(w) / 2.0, f64::from(b.crop.t) + f64::from(h) / 2.0);
    let (u, v) = (cx - f.mx, cy - f.my);
    let (gx, gy) = (f.mx + f.tx + c * u - s * v, f.my + f.ty + s * u + c * v);
    let (x, y) = matrix(b).apply(gx, gy);
    b.x = x;
    b.y = y;
    b.rot += f.th * 180.0 / std::f64::consts::PI;
}
