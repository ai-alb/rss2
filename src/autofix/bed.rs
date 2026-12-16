//! Scanner bed, paper colour and the page box, read from a small copy of the scan
//! (html `afBed`, `afPaper`, `afBBox`, `afBox`, 2900-2955).

use crate::io::thumb::Thumb;

/// An RGB copy of a preview at a fixed width.
pub struct Shot {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Shot {
    /// The preview averaged to `width` pixels, the height in proportion (html `afRead`).
    pub fn new(pic: &Thumb, width: usize) -> Self {
        let (sw, sh) = (pic.w as usize, pic.h as usize);
        let (w, h) = (width.max(1), ((width as f64 * sh as f64 / sw.max(1) as f64).round() as usize).max(1));
        let mut rgb = vec![255u8; w * h * 3];
        if sw == 0 || sh == 0 || pic.rgba.len() < sw * sh * 4 {
            return Self { w, h, rgb };
        }
        for ty in 0..h {
            let y0 = ty * sh / h;
            let y1 = ((ty + 1) * sh / h).clamp(y0 + 1, sh);
            for tx in 0..w {
                let x0 = tx * sw / w;
                let x1 = ((tx + 1) * sw / w).clamp(x0 + 1, sw);
                let mut sum = [0u64; 3];
                for y in y0..y1 {
                    for p in pic.rgba[(y * sw + x0) * 4..(y * sw + x1) * 4].chunks_exact(4) {
                        for k in 0..3 {
                            sum[k] += u64::from(p[k]);
                        }
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u64;
                for k in 0..3 {
                    rgb[(ty * w + tx) * 3 + k] = ((sum[k] + n / 2) / n) as u8;
                }
            }
        }
        Self { w, h, rgb }
    }

    pub fn luma(&self) -> Vec<u8> {
        self.rgb.chunks_exact(3).map(|p| ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8) as u8).collect()
    }

    fn at(&self, x: usize, y: usize) -> [f64; 3] {
        let i = (y * self.w + x) * 3;
        [f64::from(self.rgb[i]), f64::from(self.rgb[i + 1]), f64::from(self.rgb[i + 2])]
    }
}

fn distance2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum()
}

/// Colour of the scanner bed: 8 border patches, a uniform dark cluster or else the largest one.
fn bed(s: &Shot) -> [f64; 3] {
    let (w, h) = (s.w, s.h);
    let side = ((w.min(h) as f64 * 0.03).round() as usize).max(2).min(w.min(h));
    let (mx, my) = ((w - side) / 2, (h - side) / 2);
    let spots = [(0, 0), (w - side, 0), (0, h - side), (w - side, h - side), (mx, 0), (mx, h - side), (0, my), (w - side, my)];
    let n = (side * side) as f64;
    // mean colour and spread of each patch
    let patches: Vec<([f64; 3], f64)> = spots
        .iter()
        .map(|&(x0, y0)| {
            let pixels = || (y0..y0 + side).flat_map(move |y| (x0..x0 + side).map(move |x| s.at(x, y)));
            let mut mean = [0.0; 3];
            for p in pixels() {
                for k in 0..3 {
                    mean[k] += p[k] / n;
                }
            }
            let spread: f64 = pixels().map(|p| (0..3).map(|k| (p[k] - mean[k]).abs()).sum::<f64>()).sum();
            (mean, spread / (3.0 * n))
        })
        .collect();
    let lum = |c: [f64; 3]| c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
    type Cluster<'a> = ([f64; 3], Vec<&'a ([f64; 3], f64)>);
    let beats = |c: [f64; 3], size: usize, old: &Option<Cluster>| match old {
        None => true,
        Some((oc, group)) => size > group.len() || size == group.len() && lum(c) < lum(*oc),
    };
    let (mut dark, mut any): (Option<Cluster>, Option<Cluster>) = (None, None);
    for &(c, _) in &patches {
        let group: Vec<_> = patches.iter().filter(|o| distance2(o.0, c) <= 400.0).collect();
        let even = group.iter().filter(|o| o.1 < 25.0).count();
        if group.len() >= 2 && lum(c) < 140.0 && even >= 2 && beats(c, group.len(), &dark) {
            dark = Some((c, group.clone()));
        }
        if beats(c, group.len(), &any) {
            any = Some((c, group));
        }
    }
    let Some((_, group)) = dark.or(any) else {
        return [255.0; 3];
    };
    let mut out = [0.0; 3];
    for o in &group {
        for k in 0..3 {
            out[k] += o.0[k] / group.len() as f64;
        }
    }
    out
}

/// Paper colour: 85th percentile per channel of the middle of the scan.
pub fn paper(s: &Shot) -> [f64; 3] {
    let at = |len: usize, share: f64| (len as f64 * share).round() as usize;
    let mut channels = [Vec::new(), Vec::new(), Vec::new()];
    for y in (at(s.h, 0.3)..at(s.h, 0.7)).step_by(2) {
        for x in (at(s.w, 0.3)..at(s.w, 0.7)).step_by(2) {
            for (k, c) in channels.iter_mut().enumerate() {
                c.push(s.rgb[(y * s.w + x) * 3 + k]);
            }
        }
    }
    channels.map(|mut c| {
        c.sort_unstable();
        match c.get(c.len() * 85 / 100) {
            Some(&v) if v > 0 => f64::from(v),
            _ => 255.0,
        }
    })
}

/// First and last column and row that hold enough marked pixels: (x0, x1, y0, y1), inclusive.
pub fn extent(columns: &[usize], rows: &[usize], need_column: usize, need_row: usize) -> (usize, usize, usize, usize) {
    let span = |counts: &[usize], need: usize| {
        let (mut a, mut b) = (0, counts.len().saturating_sub(1));
        while a + 1 < counts.len() && counts[a] < need {
            a += 1;
        }
        while b > a && counts[b] < need {
            b -= 1;
        }
        (a, b)
    };
    let ((x0, x1), (y0, y1)) = (span(columns, need_column), span(rows, need_row));
    (x0, x1, y0, y1)
}

/// How many pixels per column and per row differ from `from` by more than `beyond` (squared RGB distance).
pub fn marks(s: &Shot, from: [f64; 3], beyond: f64) -> (Vec<usize>, Vec<usize>) {
    let (mut columns, mut rows) = (vec![0; s.w], vec![0; s.h]);
    for y in 0..s.h {
        for x in 0..s.w {
            if distance2(s.at(x, y), from) > beyond {
                columns[x] += 1;
                rows[y] += 1;
            }
        }
    }
    (columns, rows)
}

/// The page inside the scan, as shares of its width and height. `found` false: the whole image.
#[derive(Clone, Copy)]
pub struct PageBox {
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
    pub found: bool,
}

impl PageBox {
    pub const WHOLE: Self = Self { l: 0.0, t: 0.0, r: 1.0, b: 1.0, found: false };
}

/// The box round everything that is not bed-coloured.
pub fn page_box(s: &Shot) -> PageBox {
    let bed = bed(s);
    // bed as light as the paper (white lid, white sheet): there is no page edge to find
    if distance2(paper(s), bed) < 35.0 * 35.0 {
        return PageBox::WHOLE;
    }
    let dark = (bed[0] * 77.0 + bed[1] * 150.0 + bed[2] * 29.0) / 256.0 < 140.0;
    let (columns, rows) = marks(s, bed, 400.0);
    let share = if dark { 0.15 } else { 0.004 };
    let need = |len: usize| ((share * len as f64).round() as usize).max(2);
    let (mut x0, mut x1, mut y0, mut y1) = extent(&columns, &rows, need(s.h), need(s.w));
    let (w, h) = (s.w as f64, s.h as f64);
    if ((x1 - x0) as f64) < w * 0.2 || ((y1 - y0) as f64) < h * 0.2 {
        return PageBox::WHOLE;
    }
    // a side close to the image edge: the paper carries on past the scan
    let near = |len: f64| ((0.012 * len).round() as usize).max(2);
    let (tx, ty) = (near(w), near(h));
    if x0 <= tx {
        x0 = 0;
    }
    if x1 + 1 + tx >= s.w {
        x1 = s.w - 1;
    }
    if y0 <= ty {
        y0 = 0;
    }
    if y1 + 1 + ty >= s.h {
        y1 = s.h - 1;
    }
    PageBox { l: x0 as f64 / w, t: y0 as f64 / h, r: (x1 + 1) as f64 / w, b: (y1 + 1) as f64 / h, found: true }
}
