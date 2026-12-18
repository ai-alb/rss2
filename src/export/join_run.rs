//! Side by side export of JPEG scans: the scans are joined as they are (design D57, `join.rs`).

use std::sync::Arc;

use super::compose::Stop;
use super::job::mb;
use super::join::{self, Part, Rect};
use super::join_grid::{self, Layout};
use super::markers::{self, Icc};
use crate::io::decode::Scan;
use crate::model::piece::{Crop, Piece};

/// The blocks of scan `i` (read from its file) for the join, and the size of the file.
fn part(pieces: &[(Piece, Arc<Scan>)], i: usize) -> Result<(Part<'_>, usize), Stop> {
    let scan = &pieces[i].1;
    let bytes = scan.source.as_ref().map_or(&[][..], |f| f.bytes.as_slice());
    let coeffs = join::read(bytes).map_err(Stop::Failed)?;
    Ok((Part { coeffs, w: scan.w, h: scan.h, pixels: &scan.data, channels: usize::from(scan.channels) }, bytes.len()))
}

/// A joined file and the sentence for the status line.
pub struct Joined {
    pub data: Vec<u8>,
    pub text: String,
    pub w: u32,
    pub h: u32,
}

fn name(p: &Piece) -> String {
    format!("R{}C{}", p.row + 1, p.col + 1)
}

/// `Ok(None)`: the scans are PNG (or there are none): the normal export writes them, pixel for pixel.
/// `Err`: the scans cannot be joined as they are; the message says why and no file is written.
pub fn run(pieces: &[(Piece, Arc<Scan>)], say: &dyn Fn(String)) -> Result<Option<Joined>, Stop> {
    if pieces.is_empty() {
        return Ok(None);
    }
    let fail = |text: String| Err(Stop::Failed(text));
    let kinds = pieces.iter().filter_map(|(_, s)| s.source.as_ref()).count();
    if kinds != pieces.len() {
        return fail("A scan was changed by the app (seam fit), so its file can not be joined as it is. Press Reset layout and add the scans again.".to_string());
    }
    let jpeg = pieces.iter().filter(|(_, s)| s.source.as_ref().is_some_and(|f| f.jpeg)).count();
    if jpeg == 0 {
        return Ok(None);
    }
    if jpeg != pieces.len() {
        return fail("The scans are a mix of PNG and JPEG. Side by side keeps each format, so use scans of one format.".to_string());
    }
    for (p, scan) in pieces {
        let file = scan.source.as_ref().map(|f| f.upright);
        if p.rot.abs() > 1e-6 {
            return fail(format!("{} is turned. The lossless join does not turn scans.", name(p)));
        }
        if p.crop != Crop::default() {
            return fail(format!("{} is cropped. The lossless join uses whole scans: press Reset crop.", name(p)));
        }
        if file != Some(true) {
            return fail(format!("{} has an EXIF turn in its file. The lossless join can not turn a scan.", name(p)));
        }
        if scan.w != p.w || scan.h != p.h {
            return fail(format!("{} does not have the size of its file.", name(p)));
        }
    }
    if let [(_, scan)] = pieces {
        let bytes = scan.source.as_ref().map(|f| f.bytes.to_vec()).unwrap_or_default();
        return Ok(Some(Joined { text: "One scan: the file is copied as it is.".to_string(), data: bytes, w: scan.w, h: scan.h }));
    }

    let rects: Vec<Rect> = pieces.iter().map(|(p, s)| Rect { x: p.x, y: p.y, w: s.w, h: s.h }).collect();
    let layout = join_grid::layout(&rects).map_err(Stop::Failed)?;
    say("Joining the JPEG blocks\u{2026}".to_string());
    let mut files = 0usize;
    let (data, sentence, w, h) = match layout {
        Layout::Line(axis, order) => {
            let mut parts = Vec::with_capacity(order.len());
            let mut names = Vec::with_capacity(order.len());
            for &i in &order {
                let (one, len) = part(pieces, i)?;
                files += len;
                parts.push(one);
                names.push(name(&pieces[i].0));
            }
            let (data, report) = join::join(&parts, axis).map_err(Stop::Failed)?;
            (data, join::sentence(&report, &names), report.w, report.h)
        }
        Layout::Grid(rows) => {
            let mut grid = Vec::with_capacity(rows.len());
            for row in &rows {
                let mut parts = Vec::with_capacity(row.len());
                for &i in row {
                    let (one, len) = part(pieces, i)?;
                    files += len;
                    parts.push(one);
                }
                grid.push(parts);
            }
            let (data, report) = join_grid::join_grid(&grid).map_err(Stop::Failed)?;
            (data, join_grid::sentence(&report), report.w, report.h)
        }
    };
    // the blocks are copied, the colour profile of the scans goes with them (design D72)
    let sources: Vec<&[u8]> = pieces.iter().filter_map(|(_, s)| s.source.as_ref().map(|f| f.bytes.as_slice())).collect();
    let (data, profile) = match markers::common(&sources) {
        Icc::Same(segments) => (markers::put(data, &segments), " Colour profile kept."),
        Icc::Differ => (data, " The scans have different colour profiles: none was written."),
        Icc::None => (data, ""),
    };
    let text = format!("{sentence}{profile} Files together {} MB.", mb(files));
    Ok(Some(Joined { data, text, w, h }))
}
