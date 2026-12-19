//! Side by side export, one image per continuation pair (design D69): the pairs Reorder found (design D68) are
//! saved each as its own image, a scan without a pair as its own file. One folder, files `<name>-1`, `<name>-2`, ...

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::compose::Stop;
use super::job::{mb, render, save};
use super::pdf;
use super::plan::{self, Format, Plan, Settings};
use crate::io::decode::Scan;
use crate::model::piece::{Bounds, Piece};
use crate::model::unit;

/// The images to save: a pair (left half first) or a single scan, as places in `pieces`, in reading order.
pub(super) fn groups(pieces: &[(Piece, Arc<Scan>)]) -> Vec<Vec<usize>> {
    let flat: Vec<Piece> = pieces.iter().map(|(p, _)| p.clone()).collect();
    let mut found = unit::units(&flat);
    found.sort_by_key(|g| (flat[g[0]].row, flat[g[0]].col));
    found
}

/// The box round some pieces, in sheet pixels.
fn bounds(pieces: &[(Piece, Arc<Scan>)]) -> Bounds {
    let mut b = Bounds { min_x: f64::MAX, min_y: f64::MAX, max_x: f64::MIN, max_y: f64::MIN };
    for (p, _) in pieces {
        for (x, y) in p.corners() {
            (b.min_x, b.min_y, b.max_x, b.max_y) = (b.min_x.min(x), b.min_y.min(y), b.max_x.max(x), b.max_y.max(y));
        }
    }
    b
}

/// One image of one unit, encoded, with its file name and the sentence for the status line.
struct Image {
    file: String,
    data: Vec<u8>,
    w: u32,
    h: u32,
    /// What the export tells about it when something is wrong.
    problem: Option<String>,
}

/// Asks for a folder, makes every image, then writes them. Nothing is written when one image fails or a file of
/// the same name is already in the folder. Returns the line to show (text, bad).
pub(super) fn export_units(
    say: &dyn Fn(String),
    cancel: &AtomicBool,
    pieces: &[(Piece, Arc<Scan>)],
    groups: &[Vec<usize>],
    s: &Settings,
    folder: Option<&Path>,
    as_pdf: bool,
) -> Result<(String, bool), Stop> {
    say("Choose the folder for the images.".to_string());
    let mut dialog = rfd::FileDialog::new().set_title("Save the images in a folder");
    if let Some(dir) = folder {
        dialog = dialog.set_directory(dir);
    }
    let dir = dialog.pick_folder().ok_or(Stop::Cancelled)?;
    // the window stays usable behind the dialog: Cancel or Esc pressed there still counts
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop::Cancelled);
    }
    let base = plan::safe_filename(&s.name);
    let total = groups.len();
    // names that are taken are known now: say so before minutes of rendering (the check after the render stays for the exact names).
    // A run writes one extension per image: PDF = pdf, PNG = png, JPEG = jpg. Auto and Side by side can end on either, so
    // there the name is refused early only when both exist (review R101).
    let exts: &[&str] = match (as_pdf, s.format, s.butt) {
        (true, _, _) => &["pdf"],
        (false, Format::Png, _) => &["png"],
        (false, Format::Jpeg, false) => &["jpg"],
        _ => &["jpg", "png"],
    };
    let mut early: Vec<String> = Vec::new();
    for k in 1..=total {
        let files: Vec<String> = exts.iter().map(|ext| format!("{base}-{k}.{ext}")).collect();
        if files.iter().all(|f| dir.join(f).exists()) {
            early.extend(files);
        }
    }
    if !early.is_empty() {
        return Err(Stop::Failed(format!(
            "{} already in the folder. Nothing was saved. Change the File name in the Export card, or choose another folder.",
            early.join(", ")
        )));
    }
    let mut images: Vec<Image> = Vec::with_capacity(total);
    for (k, group) in groups.iter().enumerate() {
        say(format!("Image {} of {total}\u{2026}", k + 1));
        let sub: Vec<(Piece, Arc<Scan>)> = group.iter().map(|&i| pieces[i].clone()).collect();
        let plan = Plan::new(bounds(&sub), s.scale);
        let made = render(say, cancel, &sub, &plan, s, None)?;
        let (data, ext) = if as_pdf {
            say(format!("Building PDF {} of {total}\u{2026}", k + 1));
            let dpi = s.dpi * made.plan.sc;
            (pdf::wrap(&made.data, made.ext == "png", made.plan.w, made.plan.h, dpi).map_err(Stop::Failed)?, "pdf")
        } else {
            (made.data, made.ext)
        };
        let problem = made.notes.bad.then(|| made.notes.msg.trim().to_string());
        images.push(Image { file: format!("{base}-{}.{ext}", k + 1), data, w: made.plan.w, h: made.plan.h, problem });
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
    }
    let taken: Vec<&str> = images.iter().map(|i| i.file.as_str()).filter(|f| dir.join(f).exists()).collect();
    if !taken.is_empty() {
        return Err(Stop::Failed(format!(
            "{} already in the folder. Nothing was saved. Change the File name in the Export card, or choose another folder.",
            taken.join(", ")
        )));
    }
    say("Saving the images\u{2026}".to_string());
    let mut written: Vec<PathBuf> = Vec::new();
    for image in &images {
        let path = dir.join(&image.file);
        if let Err(e) = save(&path, &image.data) {
            // the files of this run did not exist before (checked above): take them away again, so no half set stays
            let stuck: Vec<String> = written.iter().filter(|done| std::fs::remove_file(done).is_err()).map(|done| done.display().to_string()).collect();
            let note = if written.is_empty() {
                String::new()
            } else if stuck.is_empty() {
                format!(" The {} image(s) written before it were removed again: nothing was saved.", written.len())
            } else {
                format!(" {} of the {} image(s) written before it could not be removed again: {}.", stuck.len(), written.len(), stuck.join(", "))
            };
            return Err(Stop::Failed(format!("Can't save \"{}\". {e}{note}", path.display())));
        }
        written.push(path);
    }
    let list: Vec<String> = images.iter().map(|i| format!("{} ({} MB, {} \u{d7} {} px)", i.file, mb(i.data.len()), i.w, i.h)).collect();
    let mut text = format!("Saved {total} image{} in {}: {}.", if total == 1 { "" } else { "s" }, dir.display(), list.join(", "));
    let mut bad = false;
    for problem in images.iter().filter_map(|i| i.problem.as_ref()) {
        bad = true;
        text.push(' ');
        text.push_str(problem);
    }
    Ok((text, bad))
}
