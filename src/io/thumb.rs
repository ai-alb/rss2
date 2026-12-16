//! Small preview of a scan for the grid map.

/// Longest side of a thumbnail in pixels, as the html's 140.
const LONG: usize = 140;

pub struct Thumb {
    pub w: u32,
    pub h: u32,
    /// RGBA, rows top to bottom.
    pub rgba: Vec<u8>,
}

/// Averages the scan down to `LONG` pixels on the long side (never enlarged). `data` has `channels`
/// bytes per pixel, rows top to bottom. A picture with too little data gives a white thumbnail.
pub fn make(w: u32, h: u32, channels: u8, data: &[u8]) -> Thumb {
    let (sw, sh, ch) = (w as usize, h as usize, usize::from(channels));
    let long = sw.max(sh).max(1);
    let side = LONG.min(long);
    let tw = (sw * side / long).max(1);
    let th = (sh * side / long).max(1);
    let mut rgba = vec![255u8; tw * th * 4];
    if ch == 0 || sw == 0 || sh == 0 || data.len() < sw * sh * ch {
        return Thumb { w: tw as u32, h: th as u32, rgba };
    }
    for ty in 0..th {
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
            let at = (ty * tw + tx) * 4;
            for (k, s) in sum.iter().enumerate() {
                rgba[at + k] = ((s + n / 2) / n) as u8;
            }
        }
    }
    Thumb { w: tw as u32, h: th as u32, rgba }
}
