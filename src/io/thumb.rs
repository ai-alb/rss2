//! Small pictures of a scan: the grid map thumbnail and the canvas preview.

/// Longest side of a grid map thumbnail in pixels, as the html's 140.
const THUMB_LONG: usize = 140;
/// Longest side of the canvas preview in pixels, as the html's 2048 (`ps`).
pub const PREVIEW_LONG: usize = 2048;
/// Scans of at least this many pixels are averaged down on all cores.
const PARALLEL_FROM: usize = 4_000_000;

#[derive(Clone)]
pub struct Thumb {
    pub w: u32,
    pub h: u32,
    /// RGBA, rows top to bottom.
    pub rgba: Vec<u8>,
}

/// The grid map thumbnail of a scan.
pub fn make(w: u32, h: u32, channels: u8, data: &[u8]) -> Thumb {
    scaled(w, h, channels, data, THUMB_LONG)
}

/// The canvas preview of a scan: shown while the zoom is small enough that it looks the same as the scan.
pub fn preview(w: u32, h: u32, channels: u8, data: &[u8]) -> Thumb {
    scaled(w, h, channels, data, PREVIEW_LONG)
}

/// Averages the scan down to `limit` pixels on the long side (never enlarged). `data` has `channels`
/// bytes per pixel, rows top to bottom. A picture with too little data gives a white picture.
fn scaled(w: u32, h: u32, channels: u8, data: &[u8], limit: usize) -> Thumb {
    let (sw, sh, ch) = (w as usize, h as usize, usize::from(channels));
    let long = sw.max(sh).max(1);
    let side = limit.min(long);
    let tw = (sw * side / long).max(1);
    let th = (sh * side / long).max(1);
    let mut rgba = vec![255u8; tw * th * 4];
    if ch == 0 || sw == 0 || sh == 0 || data.len() < sw * sh * ch {
        return Thumb { w: tw as u32, h: th as u32, rgba };
    }
    // one output row at a time; a big scan is shared out over the cores by bands of rows
    let row = |ty: usize, out: &mut [u8]| {
        let y0 = ty * sh / th;
        let y1 = ((ty + 1) * sh / th).clamp(y0 + 1, sh);
        for tx in 0..tw {
            let x0 = tx * sw / tw;
            let x1 = ((tx + 1) * sw / tw).clamp(x0 + 1, sw);
            let mut sum = [0u64; 3];
            for y in y0..y1 {
                for px in data[(y * sw + x0) * ch..(y * sw + x1) * ch].chunks_exact(ch) {
                    if ch >= 3 {
                        sum[0] += u64::from(px[0]);
                        sum[1] += u64::from(px[1]);
                        sum[2] += u64::from(px[2]);
                    } else {
                        let g = u64::from(px[0]);
                        sum = [sum[0] + g, sum[1] + g, sum[2] + g];
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            for (k, s) in sum.iter().enumerate() {
                out[tx * 4 + k] = ((s + n / 2) / n) as u8;
            }
        }
    };
    if sw * sh < PARALLEL_FROM {
        for (ty, out) in rgba.chunks_exact_mut(tw * 4).enumerate() {
            row(ty, out);
        }
    } else {
        let per = th.div_ceil(std::thread::available_parallelism().map_or(2, |n| n.get())).max(1);
        std::thread::scope(|sc| {
            for (n, part) in rgba.chunks_mut(per * tw * 4).enumerate() {
                let row = &row;
                sc.spawn(move || {
                    for (k, out) in part.chunks_exact_mut(tw * 4).enumerate() {
                        row(n * per + k, out);
                    }
                });
            }
        });
    }
    Thumb { w: tw as u32, h: th as u32, rgba }
}
