//! Title bar inside the window: logo, name, one line about privacy.

use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect};

use super::{glyph, theme};

/// 10 px padding around the 34 px logo, plus the 1 px line under it.
const HEIGHT: f32 = 55.0;

pub fn show(ui: &mut egui::Ui) {
    let frame = egui::Frame::new().fill(theme::SURF);
    egui::Panel::top("header").exact_size(HEIGHT).frame(frame).show(ui, |ui| {
        let area = ui.max_rect();
        let painter = ui.painter();
        let logo = Rect::from_min_size(pos2(area.left() + 18.0, area.top() + 10.0), vec2(34.0, 34.0));
        painter.rect_filled(logo, 10.0, theme::ACCENT);
        glyph::draw(painter, Rect::from_center_size(logo.center(), vec2(19.0, 19.0)), glyph::Glyph::Layers, Color32::WHITE);
        let x = logo.right() + 12.0;
        painter.text(pos2(x, logo.top() + 9.0), Align2::LEFT_CENTER, "Scan Stitcher", theme::semibold(16.0), theme::TEXT);
        painter.text(pos2(x, logo.top() + 26.0), Align2::LEFT_CENTER, "Nothing is uploaded.", theme::regular(11.0), theme::MUTED);
    });
}
