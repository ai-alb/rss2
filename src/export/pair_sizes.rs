//! Side by side: the size of each image Download would write (design D69, size estimate). Nothing is encoded and
//! there is no button. A JPEG image is the sum of the files of its scans (the lossless join adds nothing, see
//! `join.rs`), a PNG image is only known when it is saved.

use std::sync::Arc;

use super::job::mb;
use super::join::Rect;
use super::join_grid;
use super::units;
use super::plan::{safe_filename, Settings};
use crate::io::decode::Scan;
use crate::model::piece::{Crop, Piece};
use crate::model::sheet::Sheet;

/// What is known about the size of one image.
pub enum Size {
    /// The sum of the files of its scans, in bytes.
    Bytes(usize),
    /// PNG: the size is known when the image is saved.
    WhenSaved,
    /// The export would refuse to join these scans as they are.
    Refused,
}

/// One file Download would write.
pub struct Line {
    pub file: String,
    pub size: Size,
}

/// The size of the image made of these scans, by the same rules as `join_run::run`.
fn image_size(parts: &[(Piece, Arc<Scan>)]) -> Size {
    if parts.iter().any(|(_, s)| s.source.is_none()) {
        return Size::Refused;
    }
    let jpeg = parts.iter().filter(|(_, s)| s.source.as_ref().is_some_and(|f| f.jpeg)).count();
    if jpeg == 0 {
        return Size::WhenSaved;
    }
    if jpeg != parts.len() {
        return Size::Refused;
    }
    if parts.len() > 1 {
        let rects: Vec<Rect> = parts.iter().map(|(p, s)| Rect { x: p.x, y: p.y, w: s.w, h: s.h }).collect();
        if join_grid::layout(&rects).is_err() {
            return Size::Refused;
        }
    }
    let mut total = 0usize;
    for (p, scan) in parts {
        let Some(file) = scan.source.as_ref() else {
            return Size::Refused;
        };
        if p.rot.abs() > 1e-6 || p.crop != Crop::default() || !file.upright || scan.w != p.w || scan.h != p.h {
            return Size::Refused;
        }
        total += file.bytes.len();
    }
    Size::Bytes(total)
}

/// `jpg` when the first scan is a JPEG file, else `png`.
fn extension(parts: &[(Piece, Arc<Scan>)]) -> &'static str {
    if parts.first().and_then(|(_, s)| s.source.as_ref()).is_some_and(|f| f.jpeg) {
        "jpg"
    } else {
        "png"
    }
}

/// The files Download writes for the visible scans: one per pair and one per single scan (numbered, reading order)
/// as `export::units` does, or one file for all scans when `One image of all scans` is on or no pair was found.
pub fn lines(sheet: &Sheet, s: &Settings) -> Vec<Line> {
    let pieces: Vec<(Piece, Arc<Scan>)> =
        sheet.pieces.iter().filter(|p| p.visible).filter_map(|p| Some((p.clone(), Arc::clone(sheet.images.get(&p.id)?)))).collect();
    if pieces.is_empty() {
        return Vec::new();
    }
    let base = safe_filename(&s.name);
    let units = units::groups(&pieces);
    if s.one_image || units.iter().all(|g| g.len() == 1) {
        return vec![Line { file: format!("{base}.{}", extension(&pieces)), size: image_size(&pieces) }];
    }
    let mut out = Vec::with_capacity(units.len());
    for (k, unit) in units.iter().enumerate() {
        let parts: Vec<(Piece, Arc<Scan>)> = unit.iter().map(|&i| pieces[i].clone()).collect();
        out.push(Line { file: format!("{base}-{}.{}", k + 1, extension(&parts)), size: image_size(&parts) });
    }
    out
}

/// The words for one size.
pub fn text(size: &Size) -> String {
    match size {
        Size::Bytes(n) => format!("about {} MB", mb(*n)),
        Size::WhenSaved => "size known when saved".to_string(),
        Size::Refused => "can't be joined as it is".to_string(),
    }
}

/// The line under the list: all images together, `at least` while a PNG size is not known. Empty with one image
/// or when no size is known.
pub fn together(lines: &[Line]) -> String {
    let known: usize = lines.iter().map(|l| if let Size::Bytes(n) = l.size { n } else { 0 }).sum();
    let all = lines.iter().all(|l| matches!(l.size, Size::Bytes(_)));
    if lines.len() < 2 || known == 0 {
        return String::new();
    }
    format!("Together {} {} MB", if all { "about" } else { "at least" }, mb(known))
}

/// What the Export card shows in Side by side: (file, size words, can not be joined) per image, and the total line.
pub fn view(sheet: &Sheet, s: &Settings) -> (Vec<(String, String, bool)>, String) {
    let found = lines(sheet, s);
    let total = together(&found);
    (found.iter().map(|l| (l.file.clone(), text(&l.size), matches!(l.size, Size::Refused))).collect(), total)
}
