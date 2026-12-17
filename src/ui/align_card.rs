//! The Align card (html 260-296): align buttons, undo, rotation switch, status lines, search settings.
//! While an alignment runs it shows the progress and Cancel instead of the buttons.

use eframe::egui::{self, RichText};

use super::export_card::choose;
use super::piece::{button, columns, labelled, number_with, Wheel};
use super::sidebar::{redo_button, tint_button, undo_button, Action};
use super::{glyph, theme};
use crate::align::Params;
use crate::model::sheet::Sheet;

/// Html `#range`.
const RANGES: [(f64, &str); 3] = [(0.1, "Narrow (\u{b1}10 %)"), (0.2, "Normal (\u{b1}20 %)"), (0.35, "Wide (\u{b1}35 %)")];

pub fn body(ui: &mut egui::Ui, params: &mut Params, sheet: &Sheet, doing: Option<&str>, searched: &str, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 8.0;
    if let Some(doing) = doing {
        ui.label(RichText::new(doing).size(11.2).color(theme::TEXT));
        let row = columns(ui, 1);
        if button(ui, row[0], None, "Cancel", false, "Stop the alignment (Esc). Pieces already placed stay.") {
            *action = Some(Action::CancelAlign);
        }
        return;
    }
    let row = columns(ui, 1);
    let tip = "Rotate every piece upright, align all pieces, then straighten the result.";
    if tint_button(ui, row[0], glyph::Glyph::Zap, "Auto-Fix All & Align", tip) {
        *action = Some(Action::AutoAll);
    }
    let row = columns(ui, 2);
    let tip = "Align the selected piece to its neighbours. Drag it near the right spot first if it landed wrong.";
    if button(ui, row[0], None, "Align selected", false, tip) {
        *action = Some(Action::AlignSelected);
    }
    let tip = "Align every piece, row by row, keeping the top-left piece fixed.";
    if button(ui, row[1], None, "Align all", false, tip) {
        *action = Some(Action::AlignAll);
    }
    let row = columns(ui, 2);
    if undo_button(ui, row[0], sheet.undo_label()) {
        *action = Some(Action::Undo);
    }
    if redo_button(ui, row[1], sheet.redo_label()) {
        *action = Some(Action::Redo);
    }
    let tip = "Let the aligner also correct small tilts (up to Max tilt) while matching.";
    super::check::checkbox(ui, &mut params.rotate, "Also correct rotation").on_hover_text(tip);
    let tip = "After aligning, bend a scan very slightly where moving and turning cannot make the seam match (stretched or uneven paper). Undo restores the original.";
    super::check::checkbox(ui, &mut params.reshape, "Pixel-exact seams (reshape if needed)").on_hover_text(tip);
    let tip = "Auto-Fix & Align only: start each piece's search from the position the matching step already found instead of searching the whole range first. If the result is not clearly confirmed (low score, or near the edge of the narrow window) that piece is searched the full way, so the result should be the same, just quicker. Untick to compare.";
    super::check::checkbox(ui, &mut params.fast_start, "Fast start from the matching step").on_hover_text(tip);
    let tip = "Auto-Fix & Align only, 3 or more pieces: skip the per-piece sub-pixel polish and the refine round; one joint sub-pixel solve over all pieces and all overlaps does that work instead. If the joint solve does not clearly improve the fit, the per-piece polish and refine run as before. Untick to compare.";
    super::check::checkbox(ui, &mut params.global, "Global sub-pixel solve (all pieces at once)").on_hover_text(tip);
    let tip = "Run the position and tilt search and the seam fitting on the graphics card. If it is not available or gives a different answer in a quick self-test, the processor cores are used automatically.";
    super::check::checkbox(ui, &mut params.gpu, "Use the graphics card").on_hover_text(tip);
    let tip = "Auto-Fix & Align only: after aligning, find the tilt from the text and ruled lines of the stitched image and turn it upright. Undo takes it back.";
    super::check::checkbox(ui, &mut params.straighten, "Straighten the image after aligning").on_hover_text(tip);
    let tip = "Auto-Fix & Align only: where two scans overlap, the overlap is often blurry (paper not pressed onto the glass). After aligning, cut a quarter of it off the edge of each scan, so the overlap is half as wide and the seam falls in the middle. Only where the other scan covers the same ground, and the overlap stays wide enough for the seam. Undo takes it back.";
    super::check::checkbox(ui, &mut params.trim, "Trim overlap edges after aligning").on_hover_text(tip);
    status(ui, sheet);
    if !searched.is_empty() {
        ui.label(RichText::new(searched).size(11.2).color(theme::MUTED));
    }

    egui::CollapsingHeader::new("Advanced").id_salt("align advanced").default_open(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let two = labelled(ui, &["Search range", "Max tilt (\u{b0})"]);
        choose(ui, two[0], "align-range", &mut params.range, &RANGES);
        if let Some(v) = number_with(ui, two[1], params.max_tilt, 1, 0.1, Wheel::Step(0.5)) {
            params.max_tilt = v.clamp(0.0, 10.0);
        }
        let one = labelled(ui, &["Trim at most (%)"]);
        if let Some(v) = number_with(ui, one[0], params.trim_max, 0, 1.0, Wheel::Step(1.0)) {
            params.trim_max = v.clamp(1.0, 25.0);
        }
        let tip = "After adding scans, automatically arrange, rotate and align them.";
        super::check::checkbox(ui, &mut params.auto_load, "Arrange, rotate and align automatically after loading scans").on_hover_text(tip);
    });
}

/// Html `updateStatus`: the weakest match and what happened to the rotation.
fn status(ui: &mut egui::Ui, sheet: &Sheet) {
    let visible = || sheet.pieces.iter().filter(|p| p.visible);
    if visible().count() < 2 {
        return;
    }
    if let Some(secs) = sheet.align_secs {
        let tip = "Total time of the last Auto-Fix & Align, from the click until the result was ready.";
        ui.label(RichText::new(format!("Auto-Fix & Align took {secs:.1} s")).size(11.2).color(egui::Color32::from_rgb(0xf5, 0xc5, 0x18))).on_hover_text(tip);
    }
    let lowest = visible().filter_map(|p| p.score).reduce(f64::min);
    let warn = visible().any(|p| p.warn);
    let (text, colour) = match lowest {
        Some(score) if warn => (format!("Alignment {:.0} % \u{b7} check by hand", score * 100.0), theme::WARN),
        Some(score) => (format!("Alignment {:.0} %", score * 100.0), theme::OK),
        None => ("Alignment: not run yet".to_string(), theme::MUTED),
    };
    ui.label(RichText::new(text).size(11.2).color(colour));
    let rotated = visible().any(|p| {
        let turned = p.rot.rem_euclid(360.0);
        turned > 0.5 && turned < 359.5
    });
    let (text, colour) = match (rotated, sheet.turned) {
        (true, true) => ("Rotation corrected \u{b7} layout turned 180\u{b0}", theme::OK),
        (true, false) => ("Rotation corrected", theme::OK),
        (false, _) => ("Rotation: no change", theme::MUTED),
    };
    ui.label(RichText::new(text).size(11.2).color(colour));
}
