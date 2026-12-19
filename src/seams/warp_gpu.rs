//! The reshape on the graphics card (html `pxGpu.warp` 4165): the same redraw as `warp.rs`, band by
//! band, so no buffer and no submit gets large.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use eframe::wgpu;

use super::field::{Field, G};
use super::gpu::Matcher;
use super::warp::{band, threads};
use crate::align::gpu::checked;
use crate::io::decode::Scan;

/// Pixels per submit (html: about 4 megapixels).
const PIXELS: usize = 4_000_000;

pub enum Stop {
    Cancelled,
    /// This scan does not fit the card: the processor does it.
    TooBig,
    /// The processor is faster at this than the card.
    Slower,
    Failed(String),
}

impl Matcher {
    /// The pixels of `s` bent by `f`, same size and channels.
    pub fn warp(&self, s: &Scan, f: &Field, cancel: &AtomicBool) -> Result<Vec<u8>, Stop> {
        let (w, h, ch) = (s.w as usize, s.h as usize, usize::from(s.channels));
        if w == 0 || h == 0 || (ch != 1 && ch != 3) || s.data.len() < w * h * ch || f.fx.len() < f.nx * f.ny {
            return Err(Stop::TooBig);
        }
        // how far a pixel reads from its own row
        let reach = f.fy.iter().fold(0.0f32, |m, v| m.max(v.abs())).ceil() as usize + 3;
        let rows = (PIXELS / w).clamp(16, h.max(16));
        let limits = self.device.limits();
        let most = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
        if ((rows + 2 * reach) * w) as u64 * 4 > most || w.div_ceil(8) > limits.max_compute_workgroups_per_dimension as usize {
            return Err(Stop::TooBig);
        }
        let (out, error) = checked(&self.device, || self.bands(s, f, rows, reach, cancel));
        match error {
            Some(why) => Err(Stop::Failed(why)),
            None => out,
        }
    }

    fn bands(&self, s: &Scan, f: &Field, rows: usize, reach: usize, cancel: &AtomicBool) -> Result<Vec<u8>, Stop> {
        let (w, h, ch) = (s.w as usize, s.h as usize, usize::from(s.channels));
        let mut out = vec![0u8; w * h * ch];
        let field: Vec<u8> = f.fx.iter().zip(&f.fy).flat_map(|(x, y)| [x.to_le_bytes(), y.to_le_bytes()]).flatten().collect();
        let field = self.upload(&field);
        // the field does nothing in row y when both node rows round it are zero
        let still = |y: usize| {
            let start = y / G * f.nx;
            (start..f.fx.len().min(start + 2 * f.nx)).all(|k| f.fx[k] == 0.0 && f.fy[k] == 0.0)
        };
        for y0 in (0..h).step_by(rows) {
            if cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            let n = rows.min(h - y0);
            let target = &mut out[y0 * w * ch..(y0 + n) * w * ch];
            let Some(moved) = (y0..y0 + n).find(|&y| !still(y)) else {
                target.copy_from_slice(&s.data[y0 * w * ch..(y0 + n) * w * ch]);
                continue;
            };
            self.one_band(s, &field, f.nx, (y0, n), reach, target)?;
            if !self.warp_trusted.get() {
                // timed on a second submit of the same band: first-use set-up on the card must not count (review R78)
                let mut again = vec![0u8; target.len()];
                let began = Instant::now();
                self.one_band(s, &field, f.nx, (y0, n), reach, &mut again)?;
                let card_row = began.elapsed().as_secs_f64() / n as f64;
                // the first rows the field moves, on the processor too (html self-test)
                let m = (y0 + n - moved).min(64);
                let mut own = vec![0u8; m * w * ch];
                let began = Instant::now();
                band(s, f, moved, &mut own);
                // one thread did these rows; count on only half of the threads to share the rest well
                let cpu_row = began.elapsed().as_secs_f64() / m as f64 / (threads() / 2).max(1) as f64;
                let got = &target[(moved - y0) * w * ch..(moved - y0 + m) * w * ch];
                let off = own.iter().zip(got).filter(|(a, b)| a.abs_diff(**b) > 2).count();
                if off > own.len() / 1000 {
                    return Err(Stop::Failed("its reshaped pixels differ from the processor's".to_string()));
                }
                self.warp_trusted.set(true);
                let slower = cpu_row < card_row;
                crate::diag::note(format!(
                    "Reshape, per 1000 rows: card {:.0} ms, processor about {:.0} ms, using the {}",
                    card_row * 1e6,
                    cpu_row * 1e6,
                    if slower { "processor" } else { "card" }
                ));
                if slower {
                    self.warp_slow.set(true);
                    return Err(Stop::Slower);
                }
            }
        }
        self.batches.set(self.batches.get() + 1);
        Ok(out)
    }

    fn one_band(&self, s: &Scan, field: &wgpu::Buffer, nx: usize, (y0, n): (usize, usize), reach: usize, out: &mut [u8]) -> Result<(), Stop> {
        let (w, h, ch) = (s.w as usize, s.h as usize, usize::from(s.channels));
        let (top, bottom) = (y0.saturating_sub(reach), h.min(y0 + n + reach));
        let mut src = vec![0u8; (bottom - top) * w * 4];
        convert(&mut src, 4, &s.data[top * w * ch..bottom * w * ch], ch, |to, from| to[..ch].copy_from_slice(from));
        let params: Vec<u8> =
            [w as i32, h as i32, G as i32, nx as i32, y0 as i32, n as i32, top as i32, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let (params, src) = (self.upload(&params), self.upload(&src));
        let groups = (w.div_ceil(8) as u32, n.div_ceil(8) as u32);
        let result = self.compute(&self.warp_pipe, &[&params, field, &src], (w * n * 4) as u64, groups).map_err(Stop::Failed)?;
        convert(out, ch, &result, 4, |to, from| to.copy_from_slice(&from[..ch]));
        Ok(())
    }
}

/// `copy(to, from)` for each pixel pair: `dst` has `dn` bytes per pixel, `src` has `sn`. Runs of pixels are
/// shared out over the cores (a band is millions of pixels).
fn convert(dst: &mut [u8], dn: usize, src: &[u8], sn: usize, copy: impl Fn(&mut [u8], &[u8]) + Sync) {
    let count = (dst.len() / dn).min(src.len() / sn);
    let per = count.div_ceil(threads()).max(1);
    thread::scope(|scope| {
        for (to, from) in dst.chunks_mut(per * dn).zip(src.chunks(per * sn)) {
            let copy = &copy;
            scope.spawn(move || {
                for (t, f) in to.chunks_exact_mut(dn).zip(from.chunks_exact(sn)) {
                    copy(t, f);
                }
            });
        }
    });
}
