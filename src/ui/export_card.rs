//! The Export card (html 298-332) and the foot of the sidebar with the size line and the Download buttons (html 334-339).
//! Size, colour, format, name, paper levelling, clean scan noise, seam, DPI, max size.

use eframe::egui::{self, vec2, Align2, CursorIcon, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder};

use super::piece::{button, columns, labelled, number, number_with, Wheel};
use super::sidebar::{self, Action};
use super::{glyph, theme};
use crate::export::estimate::Row;
use crate::export::plan::{Format, Plan, Seam, Settings, BOOSTS, COLOURS, SCALES};
use crate::model::sheet::Sheet;

const CONTROL: f32 = 34.0;

/// What the Estimate sizes button and the lines under it show (design D34).
pub struct EstimateView {
    /// The button can be pressed.
    pub enabled: bool,
    /// An estimate is running: the button stops it.
    pub running: bool,
    /// Why the button is off, empty when it is on.
    pub hint: String,
    /// The last estimate: one row per format.
    pub rows: Vec<Row>,
    /// Extra remarks under the rows.
    pub notes: Vec<String>,
    /// The layout or a setting changed since the rows were made.
    pub outdated: bool,
    /// Side by side (design D69): per image Download would write, (file, size words, can not be joined).
    pub images: Vec<(String, String, bool)>,
    /// Side by side: the line under the images (all together), empty when none.
    pub together: String,
}

pub fn body(ui: &mut egui::Ui, s: &mut Settings, est: &EstimateView, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 8.0;
    if !s.butt {
        let top = labelled(ui, &["Output size", "Colour"]);
        choose(ui, top[0], "export-size", &mut s.scale, &SCALES);
        choose(ui, top[1], "export-colour", &mut s.gray, &[(false, "Colour"), (true, "Grayscale (smaller)")]);
        let format = labelled(ui, &["Format"]);
        let formats = [(Format::Auto, "Auto: PNG, or JPEG if over max size"), (Format::Png, "PNG (lossless)"), (Format::Jpeg, "JPEG (lossy)")];
        choose(ui, format[0], "export-format", &mut s.format, &formats);
    }
    let name = labelled(ui, &["File name"]);
    text_field(ui, name[0], &mut s.name);

    if s.butt {
        // side by side (design D56, D57): the scans go out as they are, in the format they came in
        ui.label(RichText::new("Side by side: JPEG in, JPEG out. PNG in, PNG out. The scans are joined as they are: no re-encode, no levelling, no clean palette, no blending.").size(10.36).color(theme::MUTED));
        let tip = "Off: each continuation pair (found by Reorder, framed in teal) is saved as its own image, a scan without a pair as its own file. On: all scans in one image.";
        super::check::checkbox(ui, &mut s.one_image, "One image of all scans").on_hover_text(tip);
    }
    let tip = "Even out the paper tone between pieces so the white matches across seams.";
    if !s.butt {
        super::check::checkbox(ui, &mut s.level, "Level paper tone (match white across pieces)").on_hover_text(tip);
    }
    if s.level && !s.butt {
        // html `#lvlAmt`: 0 to 100 in steps of 5
        ui.label(RichText::new(format!("Level strength: {:.0} %", s.level_pct)).size(10.36).color(theme::MUTED));
        let tip = "How far the paper is pulled towards white. 100 % = fully levelled, 0 % = untouched.";
        super::check::slider(ui, &mut s.level_pct, 0.0, 100.0, 5.0).on_hover_text(tip);
    }
    // html `syncExportUI`: only for PNG in colour
    if s.clean_applies() {
        let tip = "Turn paper white and reduce the image to a limited palette. Much smaller PNG (PNG only).";
        super::check::checkbox(ui, &mut s.clean, "Clean scan noise (keeps colour, much smaller PNG)").on_hover_text(tip);
    }

    // the join writes the scans' own data: its size is the sum of the files, listed per image, nothing to press
    if s.butt {
        images_block(ui, est);
    } else {
        estimate_block(ui, est, action);
    }

    sidebar::more(ui, "export more", |ui| {
        if s.butt {
            // no seam, no blur check, no blend: only the metadata
            let one = labelled(ui, &["Scan DPI (metadata)"]);
            if let Some(v) = number(ui, one[0], s.dpi, 0, 1.0) {
                type_dpi(s, v);
            }
        } else {
            let seam = labelled(ui, &["Seam"]);
            let seams = [(Seam::Blend, "Blend in the middle of the overlap"), (Seam::Top, "Top piece wins (hard cut)")];
            choose(ui, seam[0], "export-seam", &mut s.seam, &seams);
            if s.seam == Seam::Blend {
                let tip = "Where one scan is clearly sharper than the other in an overlap, the seam moves toward the sharper scan, so a blurry part is replaced by the sharp copy. Equal sharpness changes nothing.";
                super::check::checkbox(ui, &mut s.blur, "Use the sharper scan in overlaps").on_hover_text(tip);
                let two = labelled(ui, &["Blend width (px)", "Scan DPI (metadata)"]);
                if let Some(v) = number_with(ui, two[0], s.blend_px, 0, 1.0, Wheel::Step(5.0)) {
                    s.blend_px = v.clamp(0.0, 400.0);
                }
                if let Some(v) = number(ui, two[1], s.dpi, 0, 1.0) {
                    type_dpi(s, v);
                }
            } else {
                let one = labelled(ui, &["Scan DPI (metadata)"]);
                if let Some(v) = number(ui, one[0], s.dpi, 0, 1.0) {
                    type_dpi(s, v);
                }
            }
        }
        if s.clean_applies() && s.clean {
            let two = labelled(ui, &["Colours kept", "Colour boost"]);
            choose(ui, two[0], "export-colours", &mut s.clean_colours, &COLOURS);
            choose(ui, two[1], "export-boost", &mut s.clean_boost, &BOOSTS);
        }
        // PNG has no size limit (html `syncExportUI`)
        if s.format != Format::Png && !s.butt {
            let max = labelled(ui, &["Max size (MB)"]);
            if let Some(v) = number(ui, max[0], s.max_mb, 0, 1.0) {
                s.max_mb = v.clamp(1.0, 100_000.0);
            }
        }
    });
}

/// The Estimate sizes button with its result (design D34): the file sizes of PNG and JPEG for the stitched image.
fn estimate_block(ui: &mut egui::Ui, est: &EstimateView, action: &mut Option<Action>) {
    ui.add_enabled_ui(est.enabled || est.running, |ui| {
        let (text, tip, ask) = if est.running {
            ("Stop estimate", "Stop the size estimate (Esc).", Action::CancelEstimate)
        } else {
            let again = est.outdated && !est.rows.is_empty();
            let text = if again { "Estimate sizes again" } else { "Estimate sizes" };
            (text, "Draw a few strips of the stitched image and guess the PNG and JPEG file sizes. Run it after the scans are stitched.", Action::EstimateSizes)
        };
        if big_button(ui, text, tip) {
            *action = Some(ask);
        }
    });
    if !est.hint.is_empty() && !est.running {
        ui.label(RichText::new(&est.hint).size(11.5).color(theme::MUTED));
    }
    if est.rows.is_empty() {
        return;
    }
    let edge = if est.outdated { theme::WARN } else { theme::LINE2 };
    egui::Frame::new().fill(theme::SURF2).stroke(Stroke::new(1.0, edge)).corner_radius(8).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        if est.outdated {
            ui.label(RichText::new("Outdated: the layout or a setting changed.").font(theme::semibold(11.5)).color(theme::WARN));
            ui.add_space(2.0);
        }
        for (i, r) in est.rows.iter().enumerate() {
            if i > 0 {
                ui.add_space(6.0);
            }
            let size = if est.outdated { theme::MUTED } else if r.smaller { theme::OK } else { theme::TEXT };
            ui.horizontal(|ui| {
                ui.label(RichText::new(&r.name).font(theme::semibold(12.6)).color(theme::TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&r.size).font(theme::semibold(17.0)).color(size));
                });
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(&r.range).size(11.5).color(theme::MUTED));
                if r.smaller && !est.outdated {
                    ui.label(RichText::new("smaller file").font(theme::semibold(11.5)).color(theme::OK));
                }
            });
        }
        for note in &est.notes {
            ui.add_space(4.0);
            ui.label(RichText::new(note).size(11.5).color(theme::WARN));
        }
    });
}

/// Side by side (design D69): the files Download writes, each with its size, and the total.
fn images_block(ui: &mut egui::Ui, est: &EstimateView) {
    if est.images.is_empty() {
        return;
    }
    egui::Frame::new().fill(theme::SURF2).stroke(Stroke::new(1.0, theme::LINE2)).corner_radius(8).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        for (file, size, bad) in &est.images {
            ui.horizontal(|ui| {
                ui.label(RichText::new(file).size(12.0).color(theme::TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(size).font(theme::semibold(12.6)).color(if *bad { theme::WARN } else { theme::TEXT }));
                });
            });
        }
        if !est.together.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(&est.together).font(theme::semibold(12.6)).color(theme::TEXT));
        }
    });
}

/// A tall accent-tinted button over the full width: the one action of the card that needs to be seen.
fn big_button(ui: &mut egui::Ui, text: &str, tip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let on = ui.is_enabled();
    let (fill, line, colour) = if !on {
        (theme::SURF2, theme::LINE, theme::MUTED)
    } else if response.is_pointer_button_down_on() {
        (theme::mix(theme::ACCENT, theme::SURF2, 0.55), theme::ACCENT_TEXT, egui::Color32::WHITE)
    } else if response.hovered() {
        (theme::mix(theme::ACCENT, theme::SURF2, 0.42), theme::ACCENT_TEXT, egui::Color32::WHITE)
    } else {
        (theme::mix(theme::ACCENT, theme::SURF2, 0.28), theme::ACCENT, theme::ACCENT_TEXT)
    };
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.5, line), StrokeKind::Inside);
    painter.text(rect.center(), Align2::CENTER_CENTER, text, theme::semibold(13.5), colour);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

/// A value typed into the DPI field stays, whatever the next scans state.
fn type_dpi(s: &mut Settings, v: f64) {
    let v = v.clamp(30.0, 2400.0);
    s.dpi_typed |= v != s.dpi;
    s.dpi = v;
}

/// The fixed foot of the sidebar (html `#sideFoot` 334-339): size line, Download, Download as PDF.
pub fn footer(ui: &mut egui::Ui, s: &Settings, sheet: &Sheet, action: &mut Option<Action>) {
    let weak = sheet.pieces.iter().any(|p| p.visible && p.warn);
    let (info, bad) = match sheet.canvas() {
        Some(b) => {
            let plan = Plan::new(b, s.scale);
            (plan.info(s.dpi, weak), plan.too_large())
        }
        None => ("\u{2013}".to_string(), false),
    };
    ui.label(RichText::new(info).size(10.64).color(if bad { theme::ERR } else { theme::MUTED }));
    let row = columns(ui, 1);
    if button(ui, row[0], Some(glyph::Glyph::Download), "Download", true, "Stitch the pieces and save the image (format as chosen above).") {
        *action = Some(Action::Export);
    }
    let pdf = columns(ui, 1);
    if button(ui, pdf[0], None, "Download as PDF", false, "Same image, same encoding, wrapped in a one-page PDF (not re-compressed).") {
        *action = Some(Action::ExportPdf);
    }
}

/// A drop-down in `rect` that sets `current` to one of the options.
pub(super) fn choose<T: Copy + PartialEq>(ui: &mut egui::Ui, rect: Rect, id: &str, current: &mut T, options: &[(T, &str)]) {
    let at = options.iter().position(|(v, _)| *v == *current);
    if let Some(i) = at.and_then(|at| super::wheel::cycle(ui, rect, ui.scope_id().with(("cycle", id)), at, options.len())) {
        *current = options[i].0;
    }
    let shown = options.iter().find(|(v, _)| *v == *current).map_or("", |(_, name)| *name);
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        sidebar::field_style(ui);
        ui.spacing_mut().interact_size.y = CONTROL;
        egui::ComboBox::from_id_salt(id).width(rect.width()).selected_text(shown).show_ui(ui, |ui| {
            for &(value, name) in options {
                ui.selectable_value(current, value, name);
            }
        });
    });
}

/// A one line text field in `rect`.
fn text_field(ui: &mut egui::Ui, rect: Rect, text: &mut String) {
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        sidebar::field_style(ui);
        let edit = egui::TextEdit::singleline(text).hint_text("stitched-plan").desired_width(rect.width()).align(egui::Align2::LEFT_CENTER);
        ui.put(rect, edit);
    });
}
