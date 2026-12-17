//! The smooth correction field of a seam (html `pxField` 4344-4394, `pxCompose` 4395-4405). A coarse mesh
//! of displacements, bilinear in between, that bends the later scan where moving and turning is not enough.

use std::sync::Mutex;
use std::thread;

use super::measure::Hit;
use super::warp::threads;
use super::PX;

/// Mesh spacing, px.
pub const G: usize = 48;

/// Displacement at each mesh node, row by row (`nx` per row). Stored as f32, as the html.
#[derive(Clone)]
pub struct Field {
    pub nx: usize,
    pub ny: usize,
    pub fx: Vec<f32>,
    pub fy: Vec<f32>,
}

impl Field {
    /// Every displacement times `g`.
    pub fn scaled(&self, g: f64) -> Field {
        let by = |a: &[f32]| a.iter().map(|&v| (f64::from(v) * g) as f32).collect();
        Field { nx: self.nx, ny: self.ny, fx: by(&self.fx), fy: by(&self.fy) }
    }
}

/// Solves a 3 x 3 system, Gauss-Jordan with pivoting; None when singular.
fn solve(m: &[[f64; 3]; 3], r: [f64; 3]) -> Option<[f64; 3]> {
    let mut a: [[f64; 4]; 3] = std::array::from_fn(|i| [m[i][0], m[i][1], m[i][2], r[i]]);
    for c in 0..3 {
        let mut p = c;
        for q in c + 1..3 {
            if a[q][c].abs() > a[p][c].abs() {
                p = q;
            }
        }
        a.swap(c, p);
        if a[c][c].abs() < 1e-12 {
            return None;
        }
        let row = a[c];
        for (q, other) in a.iter_mut().enumerate() {
            if q != c {
                let f = other[c] / row[c];
                for (o, v) in other[c..].iter_mut().zip(&row[c..]) {
                    *o -= f * v;
                }
            }
        }
    }
    Some([a[0][3] / a[0][0], a[1][3] / a[1][1], a[2][3] / a[2][2]])
}

/// The field for a scan of `w` x `h` px from the measured check points: at each node a weighted plane fit
/// of the offsets nearby, faded to zero away from the measurements. The block size is the default one
/// whatever block size the seam was measured with (html quirk, kept).
pub fn fit(w: u32, h: u32, ms: &[Hit]) -> Field {
    let (nx, ny) = ((w as usize).div_ceil(G) + 1, (h as usize).div_ceil(G) + 1);
    let mut f = Field { nx, ny, fx: vec![0.0; nx * ny], fy: vec![0.0; nx * ny] };
    if ms.is_empty() {
        return f;
    }
    let sig = PX.t as f64;
    let full = 1.5 * sig;
    let fade = 0.15 * f64::from(w.max(h));
    let cut_e = 40.0 * sig * sig;
    let s2 = 2.0 * sig * sig;
    // beyond this distance from the box round all check points a node's weight is under 0.01
    let d_cut = full + fade * 2.1460 + 1.0;
    let (mut bx0, mut bx1, mut by0, mut by1) = (1e18f64, -1e18f64, 1e18f64, -1e18f64);
    for m in ms {
        bx0 = bx0.min(m.x);
        bx1 = bx1.max(m.x);
        by0 = by0.min(m.y);
        by1 = by1.max(m.y);
    }
    // each node stands alone: rows of nodes are shared out over the cores
    let node = |i: usize, j: usize, near: &mut Vec<(usize, f64)>| -> Option<(f32, f32)> {
        let (x, y) = ((i * G) as f64, (j * G) as f64);
        let (ex, ey) = ((bx0 - x).max(0.0).max(x - bx1), (by0 - y).max(0.0).max(y - by1));
        if ex * ex + ey * ey > d_cut * d_cut {
            return None;
        }
        let dmin = ms.iter().fold(1e18f64, |d, m| d.min((m.x - x).powi(2) + (m.y - y).powi(2))).sqrt();
        let k = (-((dmin - full).max(0.0) / fade).powi(2)).exp();
        if k < 0.01 {
            return None;
        }
        let d2 = dmin * dmin;
        let (mut s, mut sx, mut sy, mut gx, mut gy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let (mut gxx, mut gxy, mut gyy, mut txx, mut txy, mut tyx, mut tyy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let mut wmax = 0.0f64;
        near.clear();
        for (q, m) in ms.iter().enumerate() {
            let (u, v) = (m.x - x, m.y - y);
            // weight relative to the nearest check point: below 2e-9 of its weight is left out
            let e = u * u + v * v - d2;
            if e > cut_e {
                continue;
            }
            let w = m.w * (-e / s2).exp();
            near.push((q, w));
            wmax = wmax.max(w);
            s += w;
            sx += w * m.dx;
            sy += w * m.dy;
            gx += w * u;
            gy += w * v;
            gxx += w * u * u;
            gxy += w * u * v;
            gyy += w * v * v;
            txx += w * u * m.dx;
            txy += w * v * m.dx;
            tyx += w * u * m.dy;
            tyy += w * v * m.dy;
        }
        let (mut vx, mut vy) = (sx / s, sy / s);
        let lam = 0.02 * s * sig * sig;
        let mat = [[s, gx, gy], [gx, gxx + lam, gxy], [gy, gxy, gyy + lam]];
        if let (Some(cx), Some(cy)) = (solve(&mat, [sx, txx, txy]), solve(&mat, [sy, tyx, tyy])) {
            // the plane's value at the node, never beyond what the nearby measurements span
            let thr = 0.1 * wmax;
            let (mut lx, mut hx, mut ly, mut hy) = (1e9f64, -1e9f64, 1e9f64, -1e9f64);
            for &(q, w) in near.iter() {
                if w >= thr {
                    lx = lx.min(ms[q].dx);
                    hx = hx.max(ms[q].dx);
                    ly = ly.min(ms[q].dy);
                    hy = hy.max(ms[q].dy);
                }
            }
            vx = hx.min(lx.max(cx[0]));
            vy = hy.min(ly.max(cy[0]));
        }
        Some(((k * vx) as f32, (k * vy) as f32))
    };
    {
        let rows = Mutex::new(f.fx.chunks_mut(nx).zip(f.fy.chunks_mut(nx)).enumerate());
        thread::scope(|sc| {
            for _ in 0..threads() {
                sc.spawn(|| {
                    let mut near: Vec<(usize, f64)> = Vec::new();
                    loop {
                        let job = rows.lock().ok().and_then(|mut r| r.next());
                        let Some((j, (row_x, row_y))) = job else { break };
                        for (i, (fx, fy)) in row_x.iter_mut().zip(row_y.iter_mut()).enumerate() {
                            if let Some(v) = node(i, j, &mut near) {
                                (*fx, *fy) = v;
                            }
                        }
                    }
                });
            }
        });
    }
    f
}

/// One field that has the effect of applying `a` first and then `f`, so the original scan is resampled
/// once. `a` None: `f` as it is.
pub fn compose(a: Option<&Field>, f: Field) -> Field {
    let Some(a) = a else { return f };
    let (nx, ny, g) = (f.nx, f.ny, G as f64);
    let mut out = Field { nx, ny, fx: vec![0.0; nx * ny], fy: vec![0.0; nx * ny] };
    for j in 0..ny {
        for i in 0..nx {
            let k = j * nx + i;
            let u = (i as f64 - f64::from(f.fx[k]) / g).clamp(0.0, nx as f64 - 1.001);
            let v = (j as f64 - f64::from(f.fy[k]) / g).clamp(0.0, ny as f64 - 1.001);
            let (x, y) = (u as usize, v as usize);
            let (tx, ty) = (u - x as f64, v - y as f64);
            let q = y * nx + x;
            let at = |p: &[f32]| {
                (f64::from(p[q]) * (1.0 - tx) + f64::from(p[q + 1]) * tx) * (1.0 - ty)
                    + (f64::from(p[q + nx]) * (1.0 - tx) + f64::from(p[q + nx + 1]) * tx) * ty
            };
            out.fx[k] = (f64::from(f.fx[k]) + at(&a.fx)) as f32;
            out.fy[k] = (f64::from(f.fy[k]) + at(&a.fy)) as f32;
        }
    }
    out
}
