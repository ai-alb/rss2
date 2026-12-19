//! Paper tone levelling (html `sbPaperGrid` 1773, `sbApplyGrid` 1807, `sbPieceData` 1884-1890):
//! how far the paper is from white, smoothly across one piece, and a gain that pulls it towards white.

use std::thread;

use super::pixels::{self, byte, PieceData};

/// Block size of the paper estimate in pixels.
const BLOCK: usize = 8;
/// Longest side of the picture the estimate is made on (html 1884).
const WORK_SIDE: usize = 400;
/// The gain only brightens, never above this.
const MAX_GAIN: f64 = 1.35;

/// Gain per channel at the centre of each block.
struct Grid {
    nx: usize,
    ny: usize,
    g: Vec<f32>,
}

fn grey(r: f64, g: f64, b: f64) -> f64 {
    (r * 77.0 + g * 150.0 + b * 29.0) / 256.0
}

/// Estimates the paper colour per block of 8 px. None when under a fifth of the blocks look like paper.
fn paper_grid(d: &[u8], w: usize, h: usize) -> Option<Grid> {
    let (nx, ny) = ((w / BLOCK).max(1), (h / BLOCK).max(1));
    let n = nx * ny;
    let mut est = vec![0f32; n * 3];
    let mut ok = vec![false; n];
    let mut ls: Vec<u32> = Vec::new();
    for by in 0..ny {
        for bx in 0..nx {
            let xa = bx * BLOCK;
            let xb = if bx == nx - 1 { w } else { xa + BLOCK };
            let ya = by * BLOCK;
            let yb = if by == ny - 1 { h } else { ya + BLOCK };
            ls.clear();
            for y in ya..yb {
                for x in xa..xb {
                    let i = (y * w + x) * 3;
                    ls.push((u32::from(d[i]) * 77 + u32::from(d[i + 1]) * 150 + u32::from(d[i + 2]) * 29) >> 8);
                }
            }
            let mut sorted = ls.clone();
            sorted.sort_unstable();
            // paper = the lightest fifth of the block: ink and thin lines do not count
            let thr = sorted[(sorted.len() * 4) / 5];
            let (mut r, mut g, mut b, mut c) = (0f64, 0f64, 0f64, 0f64);
            let mut k = 0;
            for y in ya..yb {
                for x in xa..xb {
                    let i = (y * w + x) * 3;
                    if ls[k] >= thr {
                        r += f64::from(d[i]);
                        g += f64::from(d[i + 1]);
                        b += f64::from(d[i + 2]);
                        c += 1.0;
                    }
                    k += 1;
                }
            }
            (r, g, b) = (r / c, g / c, b / c);
            // only plain, light, colourless blocks count as paper: coloured fills stay coloured
            if grey(r, g, b) >= 185.0 && r.max(g).max(b) - r.min(g).min(b) <= 24.0 {
                let j = by * nx + bx;
                ok[j] = true;
                est[j * 3] = r as f32;
                est[j * 3 + 1] = g as f32;
                est[j * 3 + 2] = b as f32;
            }
        }
    }
    let mut have = ok.iter().filter(|&&v| v).count();
    if (have as f64) < n as f64 * 0.2 {
        return None;
    }
    // blocks without paper take the average of the neighbours that have it
    let mut round = 0;
    while round < nx + ny && have < n {
        let mut add: Vec<(usize, [f32; 3])> = Vec::new();
        for y in 0..ny {
            for x in 0..nx {
                let k = y * nx + x;
                if ok[k] {
                    continue;
                }
                let (mut s, mut c) = ([0f32; 3], 0f32);
                for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                    let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                    if xx < 0 || yy < 0 || xx >= nx as i64 || yy >= ny as i64 {
                        continue;
                    }
                    let j = yy as usize * nx + xx as usize;
                    if ok[j] {
                        for (i, v) in s.iter_mut().enumerate() {
                            *v += est[j * 3 + i];
                        }
                        c += 1.0;
                    }
                }
                if c > 0.0 {
                    add.push((k, [s[0] / c, s[1] / c, s[2] / c]));
                }
            }
        }
        if add.is_empty() {
            break;
        }
        for (k, v) in add {
            est[k * 3..k * 3 + 3].copy_from_slice(&v);
            ok[k] = true;
            have += 1;
        }
        round += 1;
    }
    // two passes of a 3 x 3 mean
    let mut cur = est;
    for _ in 0..2 {
        let mut next = vec![0f32; n * 3];
        for y in 0..ny {
            for x in 0..nx {
                for c in 0..3 {
                    let (mut s, mut m) = (0f32, 0f32);
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                            if xx < 0 || yy < 0 || xx >= nx as i64 || yy >= ny as i64 {
                                continue;
                            }
                            s += cur[(yy as usize * nx + xx as usize) * 3 + c];
                            m += 1.0;
                        }
                    }
                    next[(y * nx + x) * 3 + c] = s / m;
                }
            }
        }
        cur = next;
    }
    let g = cur.iter().map(|&v| (255.0 / f64::from(v).max(1.0)).clamp(1.0, MAX_GAIN) as f32).collect();
    Some(Grid { nx, ny, g })
}

/// Block index pair and fraction for position `pos` of `len` pixels over `n` block centres.
fn axis(n: usize, len: usize, pos: usize) -> (usize, usize, f32) {
    let v = ((pos as f64 + 0.5) * n as f64 / len as f64 - 0.5).clamp(0.0, (n - 1) as f64);
    let mut i = v.floor() as usize;
    if i + 1 >= n {
        i = n.saturating_sub(2);
    }
    let t = if n > 1 { (v - i as f64) as f32 } else { 0.0 };
    (i, (i + 1).min(n - 1), t)
}

/// Multiplies every pixel by the gain, interpolated between the block centres.
/// No row depends on another: one band of rows per core (html did this on the card for big pieces).
fn apply_grid(d: &mut [u8], w: usize, h: usize, grid: &Grid) {
    let (nx, ny, g) = (grid.nx, grid.ny, &grid.g);
    let xs: Vec<(usize, usize, f32)> = (0..w).map(|x| axis(nx, w, x)).collect();
    let ys: Vec<(usize, usize, f32)> = (0..h).map(|y| axis(ny, h, y)).collect();
    let band = h.div_ceil(thread::available_parallelism().map_or(2, usize::from)).max(1);
    thread::scope(|scope| {
        for (part, rows) in d[..w * h * 3].chunks_mut(band * w * 3).zip(ys.chunks(band)) {
            let xs = &xs;
            scope.spawn(move || {
                for (row, &(j0, j1, ty)) in part.chunks_exact_mut(w * 3).zip(rows) {
                    for (x, &(x0, x1, tx)) in xs.iter().enumerate() {
                        let (a, b) = ((j0 * nx + x0) * 3, (j0 * nx + x1) * 3);
                        let (c, e) = ((j1 * nx + x0) * 3, (j1 * nx + x1) * 3);
                        for k in 0..3 {
                            let top = g[a + k] + (g[b + k] - g[a + k]) * tx;
                            let bottom = g[c + k] + (g[e + k] - g[c + k]) * tx;
                            row[x * 3 + k] = byte(f32::from(row[x * 3 + k]) * (top + (bottom - top) * ty));
                        }
                    }
                }
            });
        }
    });
}

/// `src` (RGB, sw x sh) scaled to dw x dh by area averaging. Output rows do not depend on each other: one band of
/// rows per core (review R82), the same numbers as one pass.
fn shrink(src: &[u8], (sw, sh): (usize, usize), (dw, dh): (usize, usize)) -> Vec<u8> {
    let cols = pixels::spans(sw, dw);
    let rows = pixels::spans(sh, dh);
    let mut out = vec![0u8; dw * dh * 3];
    let band = dh.div_ceil(thread::available_parallelism().map_or(2, usize::from)).max(1);
    thread::scope(|scope| {
        for (part, rws) in out.chunks_mut(band * dw * 3).zip(rows.chunks(band)) {
            let cols = &cols;
            scope.spawn(move || {
                let mut line = vec![0f32; sw * 3];
                for (y, (first, weights)) in rws.iter().enumerate() {
                    line.fill(0.0);
                    for (j, &wj) in weights.iter().enumerate() {
                        let at = (first + j) * sw * 3;
                        for (acc, &v) in line.iter_mut().zip(&src[at..at + sw * 3]) {
                            *acc += wj * f32::from(v);
                        }
                    }
                    for (x, (start, ws)) in cols.iter().enumerate() {
                        let mut sum = [0f32; 3];
                        for (i, &wi) in ws.iter().enumerate() {
                            let at = (start + i) * 3;
                            sum[0] += wi * line[at];
                            sum[1] += wi * line[at + 1];
                            sum[2] += wi * line[at + 2];
                        }
                        let o = (y * dw + x) * 3;
                        part[o] = byte(sum[0]);
                        part[o + 1] = byte(sum[1]);
                        part[o + 2] = byte(sum[2]);
                    }
                }
            });
        }
    });
    out
}

/// Pulls the paper of this piece towards white. `percent` is the strength: 100 = fully levelled, 0 = untouched.
/// The estimate is made on a copy with the long side at 400 px, the gain is applied to the full picture.
pub fn level(data: &mut PieceData, percent: f64) {
    let amount = (percent / 100.0).clamp(0.0, 1.0);
    if amount <= 0.0 || data.w == 0 || data.h == 0 {
        return;
    }
    let long = data.w.max(data.h);
    let grid = if long <= WORK_SIDE {
        paper_grid(&data.d, data.w, data.h)
    } else {
        let k = WORK_SIDE as f64 / long as f64;
        let (sw, sh) = (((data.w as f64 * k).round() as usize).max(1), ((data.h as f64 * k).round() as usize).max(1));
        let small = shrink(&data.d, (data.w, data.h), (sw, sh));
        paper_grid(&small, sw, sh)
    };
    if let Some(mut grid) = grid {
        if amount < 1.0 {
            for v in grid.g.iter_mut() {
                *v = 1.0 + (*v - 1.0) * amount as f32;
            }
        }
        apply_grid(&mut data.d, data.w, data.h, &grid);
    }
}
