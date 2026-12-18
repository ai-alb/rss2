//! Lossless join of JPEG scans for the Side by side mode (design D57). The scans' DCT blocks are copied into
//! one JPEG as they are: no decode, no re-encode, the size is about the sum of the files. A join can only cut
//! between two MCUs (8 or 16 px). Where the cut falls inside one, the scans from there on are encoded again
//! with the tables and sampling of the source (one more save of those pixels), the rest stays exact.
//! Pure code: no UI types, so it can be tested alone.

use libjpeg_turbo_rs::{read_coefficients, write_coefficients_optimized, ComponentCoefficients, Encoder, JpegCoefficients, PixelFormat, Subsampling};

/// Two scans closer than this to touching count as touching (sheet pixels).
const TOUCH: f64 = 0.01;
/// JPEG sides are 16 bit.
const MAX_SIDE: u32 = 65535;

/// Which way the scans follow each other.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    /// Side by side: the join runs along x, all scans have the same height.
    Row,
    /// One above the other: the join runs along y, all scans have the same width.
    Column,
}

/// A scan on the sheet: centre and size in pixels.
#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: u32,
    pub h: u32,
}

/// The axis and the order of the scans along it, or why they are not one row or one column that touches.
pub fn line_up(rects: &[Rect]) -> Result<(Axis, Vec<usize>), String> {
    let Some(first) = rects.first() else {
        return Err("There is nothing to join.".to_string());
    };
    let row = rects.iter().all(|r| r.h == first.h && (r.y - first.y).abs() <= TOUCH);
    let column = rects.iter().all(|r| r.w == first.w && (r.x - first.x).abs() <= TOUCH);
    let axis = if row {
        Axis::Row
    } else if column {
        Axis::Column
    } else {
        return Err("The lossless join needs the scans in one row of equal height or one column of equal width.".to_string());
    };
    let start = |r: &Rect| match axis {
        Axis::Row => r.x - f64::from(r.w) / 2.0,
        Axis::Column => r.y - f64::from(r.h) / 2.0,
    };
    let len = |r: &Rect| match axis {
        Axis::Row => r.w,
        Axis::Column => r.h,
    };
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|&a, &b| start(&rects[a]).total_cmp(&start(&rects[b])));
    for pair in order.windows(2) {
        let gap = start(&rects[pair[1]]) - (start(&rects[pair[0]]) + f64::from(len(&rects[pair[0]])));
        if gap.abs() > TOUCH {
            let what = if gap > 0.0 { "gap" } else { "overlap" };
            return Err(format!("The scans do not touch: {:.1} px {what}. The lossless join needs them edge to edge. Press Reorder.", gap.abs()));
        }
    }
    Ok((axis, order))
}

/// One scan to join: its file's coefficients and its decoded pixels (used only where it is encoded again).
pub struct Part<'a> {
    pub coeffs: JpegCoefficients,
    pub w: u32,
    pub h: u32,
    /// Interleaved 8 bit, 1 or 3 channels, rows top to bottom.
    pub pixels: &'a [u8],
    pub channels: usize,
}

/// What the join did.
pub struct Report {
    /// Indexes (in join order) of the scans that were encoded again; empty = every block copied.
    pub redone: Vec<usize>,
    /// Size of one MCU along the join, in pixels.
    pub tile: u32,
    pub w: u32,
    pub h: u32,
}

/// Reads the coefficients of a JPEG file.
pub fn read(bytes: &[u8]) -> Result<JpegCoefficients, String> {
    read_coefficients(bytes).map_err(|e| format!("The file could not be read as JPEG blocks: {e}"))
}

fn length(p: &Part, axis: Axis) -> u32 {
    match axis {
        Axis::Row => p.w,
        Axis::Column => p.h,
    }
}

/// Blocks per MCU along the join, for this component.
fn per_mcu(c: &ComponentCoefficients, axis: Axis) -> usize {
    usize::from(match axis {
        Axis::Row => c.h_sampling,
        Axis::Column => c.v_sampling,
    })
}

/// The scans must agree on everything a JPEG stores once: sampling, tables, components.
fn compatible(a: &JpegCoefficients, b: &JpegCoefficients) -> Result<(), String> {
    let same = a.components.len() == b.components.len()
        && a.quant_tables == b.quant_tables
        && a.effective_precision() == b.effective_precision()
        && a.components.iter().zip(&b.components).all(|(x, y)| {
            x.h_sampling == y.h_sampling && x.v_sampling == y.v_sampling && x.quant_table_index == y.quant_table_index && x.component_id == y.component_id
        });
    if same {
        Ok(())
    } else {
        Err("The scans were saved with different JPEG settings (quantisation tables or colour sampling). A lossless join needs the same settings.".to_string())
    }
}

/// Copies `count` MCUs along the join from `src` (starting at MCU `from`) into `out` (starting at MCU `to`).
fn place(out: &mut [[i16; 64]], out_x: usize, src: &ComponentCoefficients, f: usize, axis: Axis, from: usize, to: usize, count: usize) {
    match axis {
        Axis::Row => {
            for row in 0..src.blocks_y {
                let s = row * src.blocks_x + from * f;
                let d = row * out_x + to * f;
                out[d..d + count * f].copy_from_slice(&src.blocks[s..s + count * f]);
            }
        }
        Axis::Column => {
            for row in 0..count * f {
                let s = (from * f + row) * src.blocks_x;
                let d = (to * f + row) * out_x;
                out[d..d + src.blocks_x].copy_from_slice(&src.blocks[s..s + src.blocks_x]);
            }
        }
    }
}

fn subsampling(c: &JpegCoefficients) -> Result<Subsampling, String> {
    let first = &c.components[0];
    match (first.h_sampling, first.v_sampling, c.components.len()) {
        (_, _, 1) | (1, 1, _) => Ok(Subsampling::S444),
        (2, 1, _) => Ok(Subsampling::S422),
        (2, 2, _) => Ok(Subsampling::S420),
        (1, 2, _) => Ok(Subsampling::S440),
        _ => Err("This colour sampling is not supported for a join that has to cut inside a tile.".to_string()),
    }
}

/// Pixels from the join position `from` to the end, as one picture: copied out of the decoded scans.
fn tail_pixels(parts: &[Part], axis: Axis, offsets: &[u32], from: u32, total: u32) -> Vec<u8> {
    let ch = parts[0].channels;
    let cross = match axis {
        Axis::Row => parts[0].h,
        Axis::Column => parts[0].w,
    } as usize;
    let span = (total - from) as usize;
    let mut out = vec![0u8; span * cross * ch];
    for (p, &o) in parts.iter().zip(offsets) {
        let len = length(p, axis);
        let (a, b) = (o.max(from), (o + len).min(total));
        if a >= b {
            continue;
        }
        let (a_in, n) = ((a - o) as usize, (b - a) as usize);
        let at = (a - from) as usize;
        match axis {
            Axis::Row => {
                let w = p.w as usize;
                for y in 0..cross {
                    let s = (y * w + a_in) * ch;
                    let d = (y * span + at) * ch;
                    out[d..d + n * ch].copy_from_slice(&p.pixels[s..s + n * ch]);
                }
            }
            Axis::Column => {
                let row = cross * ch;
                out[at * row..(at + n) * row].copy_from_slice(&p.pixels[a_in * row..(a_in + n) * row]);
            }
        }
    }
    out
}

/// Joins the scans (already in order along `axis`, touching) into one JPEG file.
pub fn join(parts: &[Part], axis: Axis) -> Result<(Vec<u8>, Report), String> {
    let first = parts.first().ok_or("There is nothing to join.")?;
    let a = &first.coeffs;
    if !matches!(a.components.len(), 1 | 3) || a.effective_precision() != 8 {
        return Err("Only 8 bit grey or colour JPEG files can be joined.".to_string());
    }
    for p in parts {
        compatible(a, &p.coeffs)?;
        if u32::from(p.coeffs.width) != p.w || u32::from(p.coeffs.height) != p.h {
            return Err("A JPEG file does not have the size of its scan.".to_string());
        }
        let cross_equal = match axis {
            Axis::Row => p.h == first.h,
            Axis::Column => p.w == first.w,
        };
        if !cross_equal || p.channels != first.channels || p.channels != a.components.len() {
            return Err("The scans do not have the same height or width.".to_string());
        }
    }
    let max = |f: fn(&ComponentCoefficients) -> u8| a.components.iter().map(f).max().unwrap_or(1);
    let tile = 8 * u32::from(match axis {
        Axis::Row => max(|c| c.h_sampling),
        Axis::Column => max(|c| c.v_sampling),
    });
    let offsets: Vec<u32> = parts
        .iter()
        .scan(0u32, |at, p| {
            let o = *at;
            *at += length(p, axis);
            Some(o)
        })
        .collect();
    let total: u32 = parts.iter().map(|p| length(p, axis)).sum();
    if total > MAX_SIDE {
        return Err(format!("The joined picture would be {total} px: a JPEG side is limited to {MAX_SIDE} px."));
    }
    let (w, h) = match axis {
        Axis::Row => (total, first.h),
        Axis::Column => (first.w, total),
    };
    let off_grid = (1..parts.len()).find(|&i| offsets[i] % tile != 0);
    let mcus = total.div_ceil(tile) as usize;
    // MCUs taken from the files as they are: all of them, or those left of the first cut inside an MCU
    let exact = off_grid.map_or(mcus, |k| (offsets[k] / tile) as usize);

    let mut out = JpegCoefficients { width: w as u16, height: h as u16, restart_interval: 0, ..a.clone() };
    for (ci, comp) in out.components.iter_mut().enumerate() {
        let f = per_mcu(comp, axis);
        let cross = match axis {
            Axis::Row => parts[0].coeffs.components[ci].blocks_y,
            Axis::Column => parts[0].coeffs.components[ci].blocks_x,
        };
        let (bx, by) = match axis {
            Axis::Row => (mcus * f, cross),
            Axis::Column => (cross, mcus * f),
        };
        comp.blocks = vec![[0i16; 64]; bx * by];
        comp.blocks_x = bx;
        comp.blocks_y = by;
        for (i, p) in parts.iter().enumerate() {
            if off_grid.is_some_and(|k| i >= k) {
                break;
            }
            let first_mcu = (offsets[i] / tile) as usize;
            let own = length(p, axis).div_ceil(tile) as usize;
            let take = own.min(exact - first_mcu);
            place(&mut comp.blocks, bx, &p.coeffs.components[ci], f, axis, 0, first_mcu, take);
        }
    }

    let mut redone = Vec::new();
    if let Some(k) = off_grid {
        let from = (exact as u32) * tile;
        redone = (k..parts.len()).collect();
        let tail = encode_tail(parts, axis, &offsets, from, total)?;
        for (ci, comp) in out.components.iter_mut().enumerate() {
            let t = &tail.components[ci];
            let (bx, by) = (comp.blocks_x, comp.blocks_y);
            let f = per_mcu(comp, axis);
            let tail_mcus = mcus - exact;
            let ok = match axis {
                Axis::Row => t.blocks_y == by && t.blocks_x == tail_mcus * f,
                Axis::Column => t.blocks_x == bx && t.blocks_y == tail_mcus * f,
            };
            if !ok {
                return Err("The re-encoded part does not fit: the JPEG settings of the scan are not supported.".to_string());
            }
            place(&mut comp.blocks, bx, t, f, axis, 0, exact, tail_mcus);
        }
    }
    let data = write_coefficients_optimized(&out).map_err(|e| format!("The joined JPEG could not be written: {e}"))?;
    Ok((data, Report { redone, tile, w, h }))
}

/// The pixels from `from` to the end, saved with the source's tables and sampling, then read back as blocks.
fn encode_tail(parts: &[Part], axis: Axis, offsets: &[u32], from: u32, total: u32) -> Result<JpegCoefficients, String> {
    let a = &parts[0].coeffs;
    let colour = a.components.len() == 3;
    let indexes: Vec<u8> = a.components.iter().map(|c| c.quant_table_index).collect();
    let ids: Vec<u8> = a.components.iter().map(|c| c.component_id).collect();
    let wanted: &[u8] = if colour { &[0, 1, 1] } else { &[0] };
    if indexes != wanted || a.quant_tables.len() != wanted.iter().max().map_or(1, |m| usize::from(*m) + 1) || (colour && ids == *b"RGB") || a.adobe_transform == Some(0) {
        return Err("This JPEG uses an unusual table layout: the part where the cut falls inside a tile can not be saved again.".to_string());
    }
    let sampling = subsampling(a)?;
    let pixels = tail_pixels(parts, axis, offsets, from, total);
    let (tw, th) = match axis {
        Axis::Row => (total - from, parts[0].h),
        Axis::Column => (parts[0].w, total - from),
    };
    let format = if colour { PixelFormat::Rgb } else { PixelFormat::Grayscale };
    let mut enc = Encoder::new(&pixels, tw as usize, th as usize, format).subsampling(sampling);
    for (i, t) in a.quant_tables.iter().enumerate() {
        enc = enc.quant_table(i, *t);
    }
    let bytes = enc.encode().map_err(|e| format!("The part where the cut falls inside a tile could not be saved again: {e}"))?;
    read(&bytes)
}

/// The sentence for the status line.
pub fn sentence(r: &Report, names: &[String]) -> String {
    if r.redone.is_empty() {
        format!("Joined as they are: {} \u{d7} {} px, no re-encode, no quality change.", r.w, r.h)
    } else {
        let list: Vec<&str> = r.redone.iter().map(|&i| names[i].as_str()).collect();
        format!(
            "Joined {} \u{d7} {} px. The cut is not on a {} px tile edge, so {} {} saved again at the same JPEG settings (one more save). The rest is as it was.",
            r.w,
            r.h,
            r.tile,
            list.join(", "),
            if list.len() == 1 { "was" } else { "were" }
        )
    }
}
