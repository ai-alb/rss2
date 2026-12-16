//! The Export card (html 298-332) with the size line and the Download button (html 334-339).
//! v0.10 has what the export does so far: size, colour, format, name, seam, DPI, max size.

use eframe::egui::{self, Rect, RichText, UiBuilder};

use super::piece::{button, columns, labelled, number};
use super::sidebar::{self, Action};
use super::{glyph, theme};
use crate::export::plan::{Format, Plan, Seam, Settings, SCALES};
use crate::model::sheet::Sheet;

const CONTROL: f32 = 34.0;

pub fn body(ui: &mut egui::Ui, s: &mut Settings, sheet: &Sheet, busy: bool, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 8.0;
    let top = labelled(ui, &["Output size", "Colour"]);
    choose(ui, top[0], "export-size", &mut s.scale, &SCALES);
    choose(ui, top[1], "export-colour", &mut s.gray, &[(false, "Colour"), (true, "Grayscale (smaller)")]);
    let format = labelled(ui, &["Format"]);
    let formats = [(Format::Auto, "Auto: PNG, or JPEG if over max size"), (Format::Png, "PNG (lossless)"), (Format::Jpeg, "JPEG (smaller)")];
    choose(ui, format[0], "export-format", &mut s.format, &formats);
    let name = labelled(ui, &["File name"]);
    text_field(ui, name[0], &mut s.name);

    egui::CollapsingHeader::new("Advanced").default_open(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let seam = labelled(ui, &["Seam"]);
        let seams = [(Seam::Blend, "Blend in the middle of the overlap"), (Seam::Top, "Top piece wins (hard cut)")];
        choose(ui, seam[0], "export-seam", &mut s.seam, &seams);
        if s.seam == Seam::Blend {
            let two = labelled(ui, &["Blend width (px)", "Scan DPI (metadata)"]);
            if let Some(v) = number(ui, two[0], s.blend_px, 0, 1.0) {
                s.blend_px = v.clamp(0.0, 400.0);
            }
            if let Some(v) = number(ui, two[1], s.dpi, 0, 1.0) {
                s.dpi = v.clamp(30.0, 2400.0);
            }
        } else {
            let one = labelled(ui, &["Scan DPI (metadata)"]);
            if let Some(v) = number(ui, one[0], s.dpi, 0, 1.0) {
                s.dpi = v.clamp(30.0, 2400.0);
            }
        }
        // PNG has no size limit (html `syncExportUI`)
        if s.format != Format::Png {
            let max = labelled(ui, &["Max size (MB)"]);
            if let Some(v) = number(ui, max[0], s.max_mb, 0, 1.0) {
                s.max_mb = v.clamp(1.0, 100_000.0);
            }
        }
    });

    let weak = sheet.pieces.iter().any(|p| p.visible && p.warn);
    let (info, bad) = match sheet.bounds() {
        Some(b) => {
            let plan = Plan::new(b, s.scale);
            (plan.info(s.dpi, weak), plan.too_large())
        }
        None => ("\u{2013}".to_string(), false),
    };
    ui.label(RichText::new(info).size(10.64).color(if bad { theme::ERR } else { theme::MUTED }));
    let row = columns(ui, 1);
    if busy {
        if button(ui, row[0], None, "Cancel", false, "Stop the export (Esc).") {
            *action = Some(Action::CancelExport);
        }
    } else if button(ui, row[0], Some(glyph::Glyph::Download), "Download", true, "Stitch the pieces and save the image (format as chosen above).") {
        *action = Some(Action::Export);
    }
}

/// A drop-down in `rect` that sets `current` to one of the options.
fn choose<T: Copy + PartialEq>(ui: &mut egui::Ui, rect: Rect, id: &str, current: &mut T, options: &[(T, &str)]) {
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
        let edit = egui::TextEdit::singleline(text).hint_text("stitched-plan").desired_width(rect.width()).vertical_align(egui::Align::Center);
        ui.put(rect, edit);
    });
}
