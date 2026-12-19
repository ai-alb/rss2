//! Lossless join of JPEG scans for the Side by side mode (design D57). The scans' DCT blocks are copied into
//! one JPEG as they are: no decode, no re-encode, the size is about the sum of the files. A join can only cut
//! between two MCUs (8 or 16 px). Where the cut falls inside one, the scans from there on are encoded again
//! with the tables and sampling of the source (one more save of those pixels), the rest stays exact.
//! Scans of unequal size (design D64) are lined up on their top edges (row) or left edges (column); the shorter
//! ones get white blocks after their last row or column. Where such a scan ends inside an MCU, that one MCU
//! row (or column) is saved again.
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
/// A row: all top edges level. A column: all left edges level. Sizes may differ (design D64).
pub fn line_up(rects: &[Rect]) -> Result<(Axis, Vec<usize>), String> {
    let Some(first) = rects.first() else {
        return Err("There is nothing to join.".to_string());
    };
    let top = |r: &Rect| r.y - f64::from(r.h) / 2.0;
    let left = |r: &Rect| r.x - f64::from(r.w) / 2.0;
    let row = rects.iter().all(|r| (top(r) - top(first)).abs() <= TOUCH);
    let column = rects.iter().all(|r| (left(r) - left(first)).abs() <= TOUCH);
    let axis = if row {
        Axis::Row
    } else if column {
        Axis::Column
    } else {
        return Err("The scans are not in one line. The lossless join needs one row or one column: drag the scans into a line.".to_string());
    };
    let start = |r: &Rect| match axis {
        Axis::Row => left(r),
        Axis::Column => top(r),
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
    /// Indexes (in join order) of the scans that were encoded again from the cut on; empty = no such cut.
    pub redone: Vec<usize>,
    /// Indexes of the scans shorter (or narrower) than the longest: white blocks follow their last row or column.
    pub padded: Vec<usize>,
    /// Indexes of the padded scans whose last MCU row (or column) was saved again.
    pub strips: Vec<usize>,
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

/// Size of the scan across the join: its height in a row, its width in a column.
fn across(p: &Part, axis: Axis) -> u32 {
    match axis {
        Axis::Row => p.h,
        Axis::Column => p.w,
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

/// MCU (along, across) as an MCU position (x, y).
fn mcu_xy(axis: Axis, along: usize, across: usize) -> (usize, usize) {
    match axis {
        Axis::Row => (along, across),
        Axis::Column => (across, along),
    }
}

/// Copies a rectangle of MCUs (`n_a` along, `n_c` across) from `src` (at MCU `s_a`, `s_c`) into `out` (at `d_a`, `d_c`).
fn put(out: &mut [[i16; 64]], out_bx: usize, src: &ComponentCoefficients, axis: Axis, s: (usize, usize), d: (usize, usize), n: (usize, usize)) -> Result<(), String> {
    if n.0 == 0 || n.1 == 0 {
        return Ok(());
    }
    let (fx, fy) = (usize::from(src.h_sampling), usize::from(src.v_sampling));
    let (sx, sy) = mcu_xy(axis, s.0, s.1);
    let (dx, dy) = mcu_xy(axis, d.0, d.1);
    let (nx, ny) = mcu_xy(axis, n.0, n.1);
    let (sx, sy, dx, dy, w, h) = (sx * fx, sy * fy, dx * fx, dy * fy, nx * fx, ny * fy);
    if sx + w > src.blocks_x || sy + h > src.blocks_y || dx + w > out_bx || (dy + h) * out_bx > out.len() {
        return Err("A JPEG file has fewer blocks than its size says.".to_string());
    }
    for r in 0..h {
        let from = (sy + r) * src.blocks_x + sx;
        let to = (dy + r) * out_bx + dx;
        out[to..to + w].copy_from_slice(&src.blocks[from..from + w]);
    }
    Ok(())
}

/// Sets a rectangle of MCUs of the luma component to white (DC only); chroma blocks stay zero = neutral.
fn white(out: &mut [[i16; 64]], out_bx: usize, sampling: (usize, usize), axis: Axis, d: (usize, usize), n: (usize, usize), dc: i16) -> Result<(), String> {
    if n.0 == 0 || n.1 == 0 {
        return Ok(());
    }
    let (fx, fy) = sampling;
    let (dx, dy) = mcu_xy(axis, d.0, d.1);
    let (nx, ny) = mcu_xy(axis, n.0, n.1);
    let (dx, dy, w, h) = (dx * fx, dy * fy, nx * fx, ny * fy);
    if dx + w > out_bx || (dy + h) * out_bx > out.len() {
        return Err("The white blocks do not fit the picture.".to_string());
    }
    for r in 0..h {
        for b in &mut out[(dy + r) * out_bx + dx..(dy + r) * out_bx + dx + w] {
            b[0] = dc;
        }
    }
    Ok(())
}

fn subsampling(c: &JpegCoefficients) -> Result<Subsampling, String> {
    let first = &c.components[0];
    match (first.h_sampling, first.v_sampling, c.components.len()) {
        (_, _, 1) | (1, 1, _) => Ok(Subsampling::S444),
        (2, 1, _) => Ok(Subsampling::S422),
        (2, 2, _) => Ok(Subsampling::S420),
        (1, 2, _) => Ok(Subsampling::S440),
        _ => Err("This colour sampling is not supported for a join that has to save a part again.".to_string()),
    }
}

/// The table layout every JPEG encoder writes (luma table 0, chroma table 1, YCbCr ids): the only one the join can
/// fill with white blocks or save a part of again.
fn layout_ok(a: &JpegCoefficients, what: &str) -> Result<(), String> {
    let colour = a.components.len() == 3;
    let indexes: Vec<u8> = a.components.iter().map(|c| c.quant_table_index).collect();
    let ids: Vec<u8> = a.components.iter().map(|c| c.component_id).collect();
    let wanted: &[u8] = if colour { &[0, 1, 1] } else { &[0] };
    if indexes != wanted || a.quant_tables.len() != wanted.iter().max().map_or(1, |m| usize::from(*m) + 1) || (colour && ids == *b"RGB") || a.adobe_transform == Some(0) {
        return Err(format!("This JPEG uses an unusual table layout: {what}."));
    }
    Ok(())
}

/// Pixels from the join position `from` to the end, across the whole `cross` size, as one picture: copied out of the
/// decoded scans, white where a scan is shorter.
fn tail_pixels(parts: &[Part], axis: Axis, offsets: &[u32], from: u32, total: u32, cross: u32) -> Vec<u8> {
    let ch = parts[0].channels;
    let cross = cross as usize;
    let span = (total - from) as usize;
    let mut out = vec![255u8; span * cross * ch];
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
                for y in 0..p.h as usize {
                    let s = (y * w + a_in) * ch;
                    let d = (y * span + at) * ch;
                    out[d..d + n * ch].copy_from_slice(&p.pixels[s..s + n * ch]);
                }
            }
            Axis::Column => {
                let w = p.w as usize;
                for y in 0..n {
                    let s = (a_in + y) * w * ch;
                    let d = (at + y) * cross * ch;
                    out[d..d + w * ch].copy_from_slice(&p.pixels[s..s + w * ch]);
                }
            }
        }
    }
    out
}

/// Whether `join` of parts of these sizes (width, height) will read the pixels of the parts: a cut inside a tile, or a
/// scan that ends inside a tile across the join. A little more often than needed is fine, less is not (review R41).
pub fn needs_pixels(sizes: &[(u32, u32)], a: &JpegCoefficients, axis: Axis) -> bool {
    let max = |f: fn(&ComponentCoefficients) -> u8| a.components.iter().map(f).max().unwrap_or(1);
    let (tile, tile_cross) = match axis {
        Axis::Row => (8 * u32::from(max(|c| c.h_sampling)), 8 * u32::from(max(|c| c.v_sampling))),
        Axis::Column => (8 * u32::from(max(|c| c.v_sampling)), 8 * u32::from(max(|c| c.h_sampling))),
    };
    let along = |s: &(u32, u32)| if axis == Axis::Row { s.0 } else { s.1 };
    let cross_of = |s: &(u32, u32)| if axis == Axis::Row { s.1 } else { s.0 };
    let cross = sizes.iter().map(cross_of).max().unwrap_or(0);
    let mut at = 0u32;
    for (i, s) in sizes.iter().enumerate() {
        if (i > 0 && at % tile != 0) || (cross_of(s) < cross && cross_of(s) % tile_cross != 0) {
            return true;
        }
        at += along(s);
    }
    false
}

/// Joins the scans (already in order along `axis`, touching, level on the first edge) into one JPEG file.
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
        if p.channels != first.channels || p.channels != a.components.len() {
            return Err("The scans do not have the same colour mode.".to_string());
        }
    }
    let max = |f: fn(&ComponentCoefficients) -> u8| a.components.iter().map(f).max().unwrap_or(1);
    let (tile, tile_cross) = match axis {
        Axis::Row => (8 * u32::from(max(|c| c.h_sampling)), 8 * u32::from(max(|c| c.v_sampling))),
        Axis::Column => (8 * u32::from(max(|c| c.v_sampling)), 8 * u32::from(max(|c| c.h_sampling))),
    };
    let offsets: Vec<u32> = parts
        .iter()
        .scan(0u32, |at, p| {
            let o = *at;
            *at += length(p, axis);
            Some(o)
        })
        .collect();
    let total: u32 = parts.iter().map(|p| length(p, axis)).sum();
    let cross = parts.iter().map(|p| across(p, axis)).max().unwrap_or(0);
    if total > MAX_SIDE {
        return Err(format!("The joined picture would be {total} px: a JPEG side is limited to {MAX_SIDE} px."));
    }
    let (w, h) = match axis {
        Axis::Row => (total, cross),
        Axis::Column => (cross, total),
    };
    let padded: Vec<usize> = (0..parts.len()).filter(|&i| across(&parts[i], axis) < cross).collect();
    let mut dc = 0i16;
    if !padded.is_empty() {
        layout_ok(a, "scans of different size can not be padded with white")?;
        let q = a.quant_tables.first().map_or(0, |t| u32::from(t[0]));
        if q == 0 {
            return Err("The luma quantisation table is empty: the scans can not be padded with white.".to_string());
        }
        // white luma 255 = level 127; the DC of a flat block is 8 x level, quantised
        dc = ((1016 + q / 2) / q).min(2047) as i16;
    }
    let off_grid = (1..parts.len()).find(|&i| offsets[i] % tile != 0);
    let mcus = total.div_ceil(tile) as usize;
    let cross_mcus = cross.div_ceil(tile_cross) as usize;
    // MCUs taken from the files as they are: all of them, or those left of the first cut inside an MCU
    let exact = off_grid.map_or(mcus, |k| (offsets[k] / tile) as usize);

    let mut out = JpegCoefficients { width: w as u16, height: h as u16, restart_interval: 0, ..a.clone() };
    for comp in out.components.iter_mut() {
        let f = per_mcu(comp, axis);
        let g = usize::from(match axis {
            Axis::Row => comp.v_sampling,
            Axis::Column => comp.h_sampling,
        });
        let (bx, by) = match axis {
            Axis::Row => (mcus * f, cross_mcus * g),
            Axis::Column => (cross_mcus * g, mcus * f),
        };
        comp.blocks = vec![[0i16; 64]; bx * by];
        comp.blocks_x = bx;
        comp.blocks_y = by;
    }
    let mut strips = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        if off_grid.is_some_and(|k| i >= k) {
            break;
        }
        let first_mcu = (offsets[i] / tile) as usize;
        let own = length(p, axis).div_ceil(tile) as usize;
        let take = own.min(exact - first_mcu);
        let own_cross = across(p, axis);
        let partial = own_cross < cross && own_cross % tile_cross != 0;
        let full = (own_cross / tile_cross) as usize;
        let copy_c = if partial { full } else { own_cross.div_ceil(tile_cross) as usize };
        let strip = if partial {
            strips.push(i);
            Some(encode_pixels(a, &strip_pixels(p, axis, own_cross - own_cross % tile_cross, tile_cross), strip_size(p, axis, tile_cross))?)
        } else {
            None
        };
        for (ci, comp) in out.components.iter_mut().enumerate() {
            let bx = comp.blocks_x;
            let src = &p.coeffs.components[ci];
            put(&mut comp.blocks, bx, src, axis, (0, 0), (first_mcu, 0), (take, copy_c))?;
            if let Some(s) = &strip {
                // the redone strip must have the sampling of the scan, or `put` would place blocks wrongly (review R83)
                let t = &s.components[ci];
                if (t.h_sampling, t.v_sampling) != (comp.h_sampling, comp.v_sampling) {
                    return Err("The re-encoded part has other JPEG settings than the scan: not supported.".to_string());
                }
                put(&mut comp.blocks, bx, &s.components[ci], axis, (0, 0), (first_mcu, full), (take, 1))?;
            }
            if ci == 0 && own_cross < cross {
                let pad_from = copy_c + usize::from(partial);
                let sampling = (usize::from(comp.h_sampling), usize::from(comp.v_sampling));
                white(&mut comp.blocks, bx, sampling, axis, (first_mcu, pad_from), (take, cross_mcus - pad_from), dc)?;
            }
        }
    }

    let mut redone = Vec::new();
    if let Some(k) = off_grid {
        let from = (exact as u32) * tile;
        redone = (k..parts.len()).collect();
        let tail = encode_tail(parts, axis, &offsets, from, total, cross)?;
        for (ci, comp) in out.components.iter_mut().enumerate() {
            let bx = comp.blocks_x;
            let tail_mcus = mcus - exact;
            let t = &tail.components[ci];
            let g = usize::from(match axis {
                Axis::Row => t.v_sampling,
                Axis::Column => t.h_sampling,
            });
            let f = per_mcu(t, axis);
            let ok = match axis {
                Axis::Row => t.blocks_y == cross_mcus * g && t.blocks_x == tail_mcus * f,
                Axis::Column => t.blocks_x == cross_mcus * g && t.blocks_y == tail_mcus * f,
            };
            if !ok || (t.h_sampling, t.v_sampling) != (comp.h_sampling, comp.v_sampling) {
                return Err("The re-encoded part does not fit: the JPEG settings of the scan are not supported.".to_string());
            }
            put(&mut comp.blocks, bx, t, axis, (0, 0), (exact, 0), (tail_mcus, cross_mcus))?;
        }
    }
    let data = write_coefficients_optimized(&out).map_err(|e| format!("The joined JPEG could not be written: {e}"))?;
    Ok((data, Report { redone, padded, strips, tile, w, h }))
}

/// Size (width, height) of the one MCU row (or column) strip picture of `p`.
fn strip_size(p: &Part, axis: Axis, tile_cross: u32) -> (usize, usize) {
    match axis {
        Axis::Row => (p.w as usize, tile_cross as usize),
        Axis::Column => (tile_cross as usize, p.h as usize),
    }
}

/// The picture of the scan's last, partly filled MCU row (column): its pixels from `start` across, white after.
fn strip_pixels(p: &Part, axis: Axis, start: u32, tile_cross: u32) -> Vec<u8> {
    let ch = p.channels;
    let (w, h) = strip_size(p, axis, tile_cross);
    let mut out = vec![255u8; w * h * ch];
    let start = start as usize;
    match axis {
        Axis::Row => {
            let rows = p.h as usize - start;
            out[..rows * w * ch].copy_from_slice(&p.pixels[start * w * ch..p.h as usize * w * ch]);
        }
        Axis::Column => {
            let cols = p.w as usize - start;
            for y in 0..h {
                let s = (y * p.w as usize + start) * ch;
                out[y * w * ch..(y * w + cols) * ch].copy_from_slice(&p.pixels[s..s + cols * ch]);
            }
        }
    }
    out
}

/// Saves the pixels with the source's tables and sampling, then reads them back as blocks.
fn encode_pixels(a: &JpegCoefficients, pixels: &[u8], size: (usize, usize)) -> Result<JpegCoefficients, String> {
    layout_ok(a, "the part where a scan ends inside a tile can not be saved again")?;
    let colour = a.components.len() == 3;
    let sampling = subsampling(a)?;
    let format = if colour { PixelFormat::Rgb } else { PixelFormat::Grayscale };
    let mut enc = Encoder::new(pixels, size.0, size.1, format).subsampling(sampling);
    for (i, t) in a.quant_tables.iter().enumerate() {
        enc = enc.quant_table(i, *t);
    }
    let bytes = enc.encode().map_err(|e| format!("The part where a scan ends inside a tile could not be saved again: {e}"))?;
    read(&bytes)
}

/// The pixels from `from` to the end, saved with the source's tables and sampling, then read back as blocks.
fn encode_tail(parts: &[Part], axis: Axis, offsets: &[u32], from: u32, total: u32, cross: u32) -> Result<JpegCoefficients, String> {
    let pixels = tail_pixels(parts, axis, offsets, from, total, cross);
    let size = match axis {
        Axis::Row => ((total - from) as usize, cross as usize),
        Axis::Column => (cross as usize, (total - from) as usize),
    };
    encode_pixels(&parts[0].coeffs, &pixels, size)
}

/// The sentence for the status line.
pub fn sentence(r: &Report, names: &[String]) -> String {
    let list = |ix: &[usize]| ix.iter().map(|&i| names[i].as_str()).collect::<Vec<_>>().join(", ");
    let mut text = if r.redone.is_empty() && r.strips.is_empty() {
        format!("Joined as they are: {} \u{d7} {} px, no re-encode, no quality change.", r.w, r.h)
    } else if r.redone.is_empty() {
        format!("Joined {} \u{d7} {} px. The blocks of the scans are copied as they are.", r.w, r.h)
    } else {
        format!(
            "Joined {} \u{d7} {} px. The cut is not on a {} px tile edge, so {} {} saved again at the same JPEG settings (one more save). The rest is as it was.",
            r.w,
            r.h,
            r.tile,
            list(&r.redone),
            if r.redone.len() == 1 { "was" } else { "were" }
        )
    };
    if !r.padded.is_empty() {
        text.push_str(&format!(" Shorter scans got white after their end: {}.", list(&r.padded)));
    }
    if !r.strips.is_empty() {
        text.push_str(&format!(" Where {} ends inside a tile, that last tile was saved again.", list(&r.strips)));
    }
    text
}
