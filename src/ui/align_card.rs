//! The Align card (html 260-296): Auto-Fix All, undo, status lines; the rest under More (design D49).
//! While a job runs the sidebar is locked and the stage shows progress and Cancel (`busy`).

use eframe::egui::{self, RichText};

use super::export_card::choose;
use super::piece::{button, columns, labelled, number_with, Wheel};
use super::sidebar::{more, primary_button, redo_button, undo_button, Action};
use super::{glyph, theme};
use crate::align::Params;
use crate::keys::{self, Act, KeyMap};
use crate::model::sheet::Sheet;

/// Html `#range`.
pub const RANGES: [(f64, &str); 3] = [(0.1, "Narrow (\u{b1}10 %)"), (0.2, "Normal (\u{b1}20 %)"), (0.35, "Wide (\u{b1}35 %)")];

pub fn body(ui: &mut egui::Ui, params: &mut Params, sheet: &Sheet, keys: &KeyMap, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 8.0;
    // always in view: the one action, the undo net and the result (design D49)
    let row = columns(ui, 1);
    let (label, tip) = if params.butt {
        ("Reorder", "Put the scans side by side or one above the other, left to right in page order. Nothing is moved or changed in them.")
    } else {
        ("Auto-Fix All & Align", "Rotate every piece upright, align all pieces, then straighten the result.")
    };
    if primary_button(ui, row[0], glyph::Glyph::Zap, label, tip) {
        *action = Some(Action::AutoAll);
    }
    let row = columns(ui, 2);
    let undo_key = format!("Ctrl+{}", keys::label(keys.get(Act::Undo)));
    let redo_key = format!("Ctrl+{}", keys::label(keys.get(Act::Redo)));
    if undo_button(ui, row[0], &undo_key, sheet.undo_label()) {
        *action = Some(Action::Undo);
    }
    if redo_button(ui, row[1], &redo_key, sheet.redo_label()) {
        *action = Some(Action::Redo);
    }
    status(ui, sheet, params.butt);

    if params.butt {
        // a wrong Reorder is one click from a clean start (design D70)
        if sheet.pieces.iter().any(|p| p.group.is_some()) {
            let row = columns(ui, 1);
            let tip = "Split every pair into single scans. Then drag a scan beside the one it continues and press Group with neighbour.";
            if button(ui, row[0], None, "Un-group all", false, tip) {
                *action = Some(Action::UngroupAll);
            }
        }
        return;
    }
    more(ui, "align more", |ui| {
        let row = columns(ui, 2);
        let tip = "Align the selected piece to its neighbours. Drag it near the right spot first if it landed wrong.";
        if button(ui, row[0], None, "Align selected", false, tip) {
            *action = Some(Action::AlignSelected);
        }
        let tip = "Align every piece, row by row, keeping the top-left piece fixed.";
        if button(ui, row[1], None, "Align all", false, tip) {
            *action = Some(Action::AlignAll);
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
        let two = labelled(ui, &["Search range", "Max tilt (\u{b0})"]);
        choose(ui, two[0], "align-range", &mut params.range, &RANGES);
        if let Some(v) = number_with(ui, two[1], params.max_tilt, 1, 0.1, Wheel::Step(0.5)) {
            params.max_tilt = v.clamp(0.0, 10.0);
        }
        let tip = "After adding scans, automatically arrange, rotate and align them.";
        super::check::checkbox(ui, &mut params.auto_load, "Arrange, rotate and align automatically after loading scans").on_hover_text(tip);
    });
}

/// Html `.st` (CSS 105-108, markup 278): a full-width box with a dot in the text colour and the text beside it.
fn boxed(ui: &mut egui::Ui, text: &str, colour: egui::Color32) -> egui::Response {
    egui::Frame::new()
        .fill(theme::SURF2)
        .stroke(egui::Stroke::new(1.0, theme::LINE))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, colour);
                ui.label(RichText::new(text).font(theme::semibold(12.32)).color(colour));
            });
        })
        .response
}

/// Html `updateStatus`: the weakest match and what happened to the rotation.
fn status(ui: &mut egui::Ui, sheet: &Sheet, butt: bool) {
    let visible = || sheet.pieces.iter().filter(|p| p.visible);
    if visible().count() < 2 {
        return;
    }
    ui.spacing_mut().item_spacing.y = 6.0;
    if let Some(secs) = sheet.align_secs {
        let tip = "Total time of the last Auto-Fix & Align, from the click until the result was ready.";
        boxed(ui, &format!("Auto-Fix & Align took {secs:.1} s"), egui::Color32::from_rgb(0xf5, 0xc5, 0x18)).on_hover_text(tip);
    }
    let lowest = visible().filter_map(|p| p.score).reduce(f64::min);
    let warn = visible().any(|p| p.warn);
    let (text, colour) = match lowest {
        Some(score) if warn => (format!("Alignment {:.0} % \u{b7} check by hand", score * 100.0), theme::WARN),
        Some(score) => (format!("Alignment {:.0} %", score * 100.0), theme::OK),
        None => ("Alignment: not run yet".to_string(), theme::MUTED),
    };
    // side by side: nothing is matched, so there is no match to rate
    if !butt {
        boxed(ui, &text, colour);
    }
    let rotated = visible().any(|p| {
        let turned = p.rot.rem_euclid(360.0);
        turned > 0.5 && turned < 359.5
    });
    let (text, colour) = match (rotated, sheet.turned) {
        (true, true) => ("Rotation corrected \u{b7} layout turned 180\u{b0}", theme::OK),
        (true, false) => ("Rotation corrected", theme::OK),
        (false, _) => ("Rotation: no change", theme::MUTED),
    };
    boxed(ui, text, colour);
    ui.spacing_mut().item_spacing.y = 8.0;
}
