//! Lossless join of JPEG scans laid out as a grid (design D66 b, D67). Each row is joined as a row (`join.rs`), then the
//! joined rows are joined as a column: shorter scans and narrower rows get white blocks after their end, the blocks of
//! the scans are copied as they are. Pure code: no UI types.

use libjpeg_turbo_rs::JpegCoefficients;

use super::join::{self, Axis, Part, Rect};

/// Two edges closer than this count as level / touching (sheet pixels).
const TOUCH: f64 = 0.01;

/// How the scans lie: in one line, or in rows that follow each other.
pub enum Layout {
    /// One row or one column: the order along it.
    Line(Axis, Vec<usize>),
    /// Rows from the top; the scans of a row from the left.
    Grid(Vec<Vec<usize>>),
}

/// One line when all top edges (or all left edges) are level, else a grid; or why they can not be joined.
pub fn layout(rects: &[Rect]) -> Result<Layout, String> {
    let Some(first) = rects.first() else {
        return Err("There is nothing to join.".to_string());
    };
    let top = |r: &Rect| r.y - f64::from(r.h) / 2.0;
    let left = |r: &Rect| r.x - f64::from(r.w) / 2.0;
    let level = rects.iter().all(|r| (top(r) - top(first)).abs() <= TOUCH) || rects.iter().all(|r| (left(r) - left(first)).abs() <= TOUCH);
    if level {
        let (axis, order) = join::line_up(rects)?;
        return Ok(Layout::Line(axis, order));
    }
    grid_up(rects).map(Layout::Grid)
}

fn what(gap: f64) -> &'static str {
    if gap > 0.0 {
        "gap"
    } else {
        "overlap"
    }
}

/// The rows of a grid: scans with the same top edge are one row, sorted from the left. Every row starts at the left
/// edge, its scans touch, and the rows touch (a row is as high as its highest scan).
pub fn grid_up(rects: &[Rect]) -> Result<Vec<Vec<usize>>, String> {
    let top = |i: usize| rects[i].y - f64::from(rects[i].h) / 2.0;
    let left = |i: usize| rects[i].x - f64::from(rects[i].w) / 2.0;
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|&a, &b| top(a).total_cmp(&top(b)).then(left(a).total_cmp(&left(b))));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in order {
        match rows.last_mut() {
            Some(row) if (top(row[0]) - top(i)).abs() <= TOUCH => row.push(i),
            _ => rows.push(vec![i]),
        }
    }
    for row in &mut rows {
        row.sort_by(|&a, &b| left(a).total_cmp(&left(b)));
    }
    let start = left(rows[0][0]);
    for (k, row) in rows.iter().enumerate() {
        if (left(row[0]) - start).abs() > TOUCH {
            return Err(format!("Row {} does not start at the left edge of the first row. The lossless join needs rows that start level. Press Reorder.", k + 1));
        }
        for pair in row.windows(2) {
            let gap = left(pair[1]) - (left(pair[0]) + f64::from(rects[pair[0]].w));
            if gap.abs() > TOUCH {
                return Err(format!("The scans of row {} do not touch: {:.1} px {}. The lossless join needs them edge to edge. Press Reorder.", k + 1, gap.abs(), what(gap)));
            }
        }
        if let Some(next) = rows.get(k + 1) {
            let high = row.iter().map(|&i| f64::from(rects[i].h)).fold(0.0_f64, f64::max);
            let gap = top(next[0]) - (top(row[0]) + high);
            if gap.abs() > TOUCH {
                return Err(format!("Rows {} and {} do not touch: {:.1} px {}. The lossless join needs them edge to edge. Press Reorder.", k + 1, k + 2, gap.abs(), what(gap)));
            }
        }
    }
    Ok(rows)
}

/// What the grid join did.
pub struct GridReport {
    pub w: u32,
    pub h: u32,
    pub rows: usize,
    /// A cut was inside a tile somewhere: that part was saved again.
    pub redone: bool,
    /// Shorter scans or narrower rows got white blocks.
    pub padded: bool,
}

/// The pixels of a joined row: the scans side by side from the left, white below the shorter ones.
fn row_pixels(row: &[Part], w: u32, h: u32) -> Vec<u8> {
    let ch = row.first().map_or(3, |p| p.channels);
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![255u8; w * h * ch];
    let mut x = 0usize;
    for p in row {
        let pw = p.w as usize;
        for y in 0..p.h as usize {
            let (s, d) = (y * pw * ch, (y * w + x) * ch);
            out[d..d + pw * ch].copy_from_slice(&p.pixels[s..s + pw * ch]);
        }
        x += pw;
    }
    out
}

/// Joins the rows (each in order from the left, level on the top edge) into one JPEG file.
pub fn join_grid(rows: &[Vec<Part>]) -> Result<(Vec<u8>, GridReport), String> {
    let mut joined: Vec<(JpegCoefficients, u32, u32)> = Vec::with_capacity(rows.len());
    let (mut redone, mut padded) = (false, false);
    for row in rows {
        let (bytes, report) = join::join(row, Axis::Row)?;
        redone |= !report.redone.is_empty() || !report.strips.is_empty();
        padded |= !report.padded.is_empty();
        joined.push((join::read(&bytes)?, report.w, report.h));
    }
    let channels = rows[0][0].channels;
    // the pictures of the joined rows are made only when the column join saves a part again (review R41)
    let sizes: Vec<(u32, u32)> = joined.iter().map(|j| (j.1, j.2)).collect();
    let pixels: Vec<Vec<u8>> = if join::needs_pixels(&sizes, &joined[0].0, Axis::Column) {
        rows.iter().zip(&joined).map(|(row, j)| row_pixels(row, j.1, j.2)).collect()
    } else {
        Vec::new()
    };
    let parts: Vec<Part> = joined
        .into_iter()
        .enumerate()
        .map(|(i, (coeffs, w, h))| Part { coeffs, w, h, pixels: pixels.get(i).map_or(&[][..], |v| v.as_slice()), channels })
        .collect();
    let (data, report) = join::join(&parts, Axis::Column)?;
    redone |= !report.redone.is_empty() || !report.strips.is_empty();
    padded |= !report.padded.is_empty();
    Ok((data, GridReport { w: report.w, h: report.h, rows: rows.len(), redone, padded }))
}

/// The sentence for the status line.
pub fn sentence(r: &GridReport) -> String {
    let mut text = format!("Joined as a grid, {} \u{d7} {} px: {} rows joined, then stacked. The blocks of the scans are copied as they are", r.w, r.h, r.rows);
    if r.redone {
        text.push_str(", except where a cut is not on a tile edge: those parts were saved again at the same JPEG settings (one more save)");
    }
    text.push('.');
    if r.padded {
        text.push_str(" Shorter scans and rows got white after their end.");
    }
    text
}
