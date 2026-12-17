//! The question asked before all scans are removed (the html's browser `confirm`).

use eframe::egui::{self, vec2, Align2, CursorIcon, Rect, Sense, Stroke, StrokeKind};

use super::sidebar::delete_button;
use super::theme;

const WIDTH: f32 = 340.0;
const BUTTON: egui::Vec2 = vec2(110.0, 34.0);
const GAP: f32 = 8.0;

/// Shows the question for `count` scans. `Some(true)` = remove, `Some(false)` = keep, `None` = still open.
pub fn remove_all(ctx: &egui::Context, count: usize) -> Option<bool> {
    let frame = egui::Frame::new()
        .fill(theme::SURF2)
        .stroke(Stroke::new(1.0, theme::LINE2))
        .corner_radius(12)
        .inner_margin(18);
    let modal = egui::Modal::new(egui::Id::unique("remove all")).frame(frame).show(ctx, |ui| {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 16.0;
        ui.label(format!("Remove all {count} loaded scan(s)? This cannot be undone."));
        let (row, _) = ui.allocate_exact_size(vec2(WIDTH, BUTTON.y), Sense::hover());
        let remove = Rect::from_min_size(egui::pos2(row.right() - BUTTON.x, row.top()), BUTTON);
        let cancel = remove.translate(vec2(-(BUTTON.x + GAP), 0.0));
        let response = ui.interact(cancel, ui.make_persistent_id("keep"), Sense::click());
        let fill = if response.hovered() { theme::SURF3 } else { theme::SURF2 };
        ui.painter().rect(cancel, 8.0, fill, Stroke::new(1.0, theme::LINE2), StrokeKind::Inside);
        ui.painter().text(cancel.center(), Align2::CENTER_CENTER, "Cancel", theme::regular(12.04), theme::TEXT);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            return Some(false);
        }
        delete_button(ui, remove, None, "Remove all", true, "").then_some(true)
    });
    modal.inner.or_else(|| modal.should_close().then_some(false))
}
