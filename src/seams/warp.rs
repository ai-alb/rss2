//! Redraws a scan with a correction field applied (html `pxBand` 4020-4042, `pxWarp` 4406): bicubic
//! Catmull-Rom, so lines stay sharp. Always from the original scan, never from an earlier reshape.
//! On the graphics card when there is one (`warp_gpu.rs`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;

use super::block::{cubic, Grey};
use super::field::{Field, G};
use super::gpu::Matcher;
use super::simd::{self, Taps};
use super::warp_gpu;
use super::Stop;
use crate::io::decode::Scan;

/// The pixels of `s` bent by `f`, same size and channels. Rows the field does not touch are copied.
pub fn warp(s: &Scan, f: &Field, card: Option<&Matcher>, cancel: &AtomicBool) -> Result<Vec<u8>, Stop> {
    if let Some(card) = card.filter(|c| c.usable() && !c.warp_slow.get()) {
        match card.warp(s, f, cancel) {
            Ok(out) => return Ok(out),
            Err(warp_gpu::Stop::Cancelled) => return Err(Stop),
            Err(warp_gpu::Stop::TooBig | warp_gpu::Stop::Slower) => {}
            Err(warp_gpu::Stop::Failed(why)) => *card.failed.borrow_mut() = Some(why),
        }
    }
    let (w, h, ch) = (s.w as usize, s.h as usize, usize::from(s.channels));
    let mut out = vec![0u8; w * h * ch];
    if w == 0 || h == 0 || ch == 0 || s.data.len() < w * h * ch {
        return Ok(out);
    }
    let threads = threads();
    let bh = 64.max(h.div_ceil(threads * 4));
    {
        let bands: Mutex<Vec<(usize, &mut [u8])>> =
            Mutex::new(out.chunks_mut(bh * w * ch).enumerate().map(|(i, c)| (i * bh, c)).rev().collect());
        thread::scope(|sc| {
            for _ in 0..threads {
                sc.spawn(|| loop {
                    let job = bands.lock().ok().and_then(|mut b| b.pop());
                    let Some((y0, rows)) = job else { break };
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    band(s, f, y0, rows);
                });
            }
        });
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop);
    }
    Ok(out)
}

/// The grey plane of the bent scan, for the pixels in `spans` only (one `x0..x1` per row), 0 elsewhere:
/// for trial rounds, which only read the blocks of the seam. Made on the processor. `spare`: the plane of
/// an earlier trial with the same `spans`: every pixel of a span is written again and no other pixel is
/// ever written, so it is as good as a new zeroed plane and saves the fresh memory pages.
pub fn grey_spans(s: &Scan, f: &Field, spans: &[(usize, usize)], spare: Option<Vec<f32>>, cancel: &AtomicBool) -> Result<Grey, Stop> {
    let (w, h, ch) = (s.w as usize, s.h as usize, usize::from(s.channels));
    let mut out = match spare {
        Some(old) if old.len() == w * h => old,
        _ => vec![0.0f32; w * h],
    };
    if w == 0 || h == 0 || ch == 0 || s.data.len() < w * h * ch {
        return Ok(Grey::plane(w, h, out));
    }
    {
        // single rows from a shared queue: the spans are not equally wide
        let rows = Mutex::new(out.chunks_exact_mut(w).zip(spans).enumerate());
        thread::scope(|sc| {
            for _ in 0..threads() {
                sc.spawn(|| {
                    let mut scratch = vec![0u8; w * ch];
                    loop {
                        let job = rows.lock().ok().and_then(|mut r| r.next());
                        let Some((y, (row, &(x0, x1)))) = job else { break };
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let x1 = x1.min(w);
                        if x0 >= x1 {
                            continue;
                        }
                        line(s, f, y, x0, x1, &mut scratch);
                        for (o, p) in row[x0..x1].iter_mut().zip(scratch[x0 * ch..x1 * ch].chunks_exact(ch)) {
                            *o = Grey::of(p);
                        }
                    }
                });
            }
        });
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop);
    }
    Ok(Grey::plane(w, h, out))
}

/// Threads the reshape runs on: all cores but one, at most 12.
pub(super) fn threads() -> usize {
    thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1)).clamp(1, 12)
}

/// Rows `y0..` of the result, as many as `out` holds.
pub(super) fn band(s: &Scan, f: &Field, y0: usize, out: &mut [u8]) {
    let w = s.w as usize;
    for (r, row) in out.chunks_exact_mut(w * usize::from(s.channels)).enumerate() {
        line(s, f, y0 + r, 0, w, row);
    }
}

/// Pixels `x0..x1` of row `y`. `row` is the whole row.
fn line(s: &Scan, f: &Field, y: usize, x0: usize, x1: usize, row: &mut [u8]) {
    // the channel count as a constant lets the compiler unroll the inner loops
    if s.channels == 1 {
        pixels::<1>(s, f, y, x0, x1, row);
    } else {
        pixels::<3>(s, f, y, x0, x1, row);
    }
}

fn pixels<const CH: usize>(s: &Scan, f: &Field, y: usize, x0: usize, x1: usize, row: &mut [u8]) {
    if x0 >= x1 {
        return;
    }
    let (w, h, ch) = (s.w as usize, s.h as usize, CH);
    let g = G as f64;
    let (gj, ty) = (y / G, y as f64 / g - (y / G) as f64);
    let (start, end) = (gj * f.nx, f.fx.len().min(gj * f.nx + 2 * f.nx));
    if (start..end).all(|k| f.fx[k] == 0.0 && f.fy[k] == 0.0) {
        row[x0 * ch..x1 * ch].copy_from_slice(&s.data[(y * w + x0) * ch..(y * w + x1) * ch]);
        return;
    }
    // where the pixel at `x` comes from: None = the scan's own pixel, copied
    let plan = |x: usize| -> Option<Taps> {
        let (gi, tx) = (x / G, x as f64 / g - (x / G) as f64);
        let k = gj * f.nx + gi;
        let at = |p: &[f32]| {
            (f64::from(p[k]) * (1.0 - tx) + f64::from(p[k + 1]) * tx) * (1.0 - ty)
                + (f64::from(p[k + f.nx]) * (1.0 - tx) + f64::from(p[k + f.nx + 1]) * tx) * ty
        };
        let (dx, dy) = (at(&f.fx), at(&f.fy));
        if dx.abs() < 0.02 && dy.abs() < 0.02 {
            return None;
        }
        let (px, py) = (x as f64 - dx, y as f64 - dy);
        let (fx0, fy0) = (px.floor(), py.floor());
        let (ix, iy) = (fx0 as i64, fy0 as i64);
        // the four source columns and rows, edge clamped once (not once per tap)
        Some(Taps {
            cols: std::array::from_fn(|m| (ix + m as i64 - 1).clamp(0, w as i64 - 1) as usize),
            rows: std::array::from_fn(|n| (iy + n as i64 - 1).clamp(0, h as i64 - 1) as usize),
            wx: cubic(px - fx0),
            wy: cubic(py - fy0),
        })
    };
    let copy = |x: usize, row: &mut [u8]| row[x * ch..(x + 1) * ch].copy_from_slice(&s.data[(y * w + x) * ch..(y * w + x + 1) * ch]);
    if CH == 3 {
        // four pixels at a time: their sums are independent, so the processor runs them side by side
        let mut taps = [Taps::default(); 4];
        let mut x = x0;
        while x < x1 {
            let n = (x1 - x).min(4);
            let one_cell = n == 4 && x / G == (x + 3) / G;
            let fast = if one_cell { simd::plan4(&f.fx, &f.fy, f.nx, gj * f.nx + x / G, x / G, g, ty, x, y, (w, h), &mut taps) } else { None };
            // bit i set: pixel i is copied (the scan's own, or past the end of the row)
            let own = fast.unwrap_or_else(|| {
                let mut own = 0u8;
                for i in 0..4 {
                    match if i < n { plan(x + i) } else { None } {
                        Some(t) => taps[i] = t,
                        None => own |= 1 << i,
                    }
                }
                own
            });
            if own & 15 != 15 {
                let px = simd::sample3(&s.data, w, &taps);
                for i in (0..n).filter(|i| own >> i & 1 == 0) {
                    row[(x + i) * 3..(x + i + 1) * 3].copy_from_slice(&px[i]);
                }
            }
            for i in (0..n).filter(|i| own >> i & 1 == 1) {
                copy(x + i, row);
            }
            x += n;
        }
        return;
    }
    for x in x0..x1 {
        let Some(t) = plan(x) else {
            copy(x, row);
            continue;
        };
        let mut acc = [0.0f64; 3];
        for (wyn, sy) in t.wy.iter().zip(t.rows) {
            for (wxm, sx) in t.wx.iter().zip(t.cols) {
                let v = wxm * wyn;
                let q = (sy * w + sx) * ch;
                for c in 0..ch {
                    acc[c] += v * f64::from(s.data[q + c]);
                }
            }
        }
        for c in 0..ch {
            row[x * ch + c] = (acc[c] + 0.5).floor().clamp(0.0, 255.0) as u8;
        }
    }
}
