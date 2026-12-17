//! The busy overlay on the stage while an alignment, Auto-Fix or export runs (html `#busy`, CSS
//! 138-140, markup 356, `setBusy` 1085): dimmed stage, what the job is doing, and the Cancel button.

use eframe::egui::{self, vec2, Align2, Color32, Rect, Sense};

use super::{piece, theme};

const BUTTON: egui::Vec2 = vec2(80.0, 34.0);
/// Html `#busy` gap.
const GAP: f32 = 12.0;
const TEXT: f32 = 15.0;
const LINE: f32 = 18.0;

/// Covers `stage`, toolbar included, and takes its mouse input. Returns true when Cancel was clicked.
pub fn show(ctx: &egui::Context, stage: Rect, text: &str) -> bool {
    let area = egui::Area::new(egui::Id::unique("busy overlay"))
        .order(egui::Order::Foreground)
        .fixed_pos(stage.min)
        .show(ctx, |ui| {
            let (all, _) = ui.allocate_exact_size(stage.size(), Sense::click_and_drag());
            // html: rgba(10, 12, 16, .72)
            ui.painter().rect_filled(all, 0.0, Color32::from_rgba_unmultiplied(10, 12, 16, 184));
            let top = all.center().y - (LINE + GAP + BUTTON.y) / 2.0;
            let at = egui::pos2(all.center().x, top + LINE / 2.0);
            ui.painter().text(at, Align2::CENTER_CENTER, text, theme::regular(TEXT), theme::TEXT);
            let place = Rect::from_min_size(egui::pos2(all.center().x - BUTTON.x / 2.0, top + LINE + GAP), BUTTON);
            piece::button(ui, place, None, "Cancel", false, "Stop the current job (Esc).")
        });
    // above the toolbar and the Help button, which share the order
    ctx.move_to_top(area.response.layer_id);
    area.inner
}
