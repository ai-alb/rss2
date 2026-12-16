//! The canvas area. With no scans loaded it shows the drop card; the canvas itself is not ported yet.

use eframe::egui::{self, pos2, vec2, Align2, CursorIcon, Pos2, Rect, Sense, Shape, Stroke};

use super::{glyph, theme};

const CARD: egui::Vec2 = vec2(440.0, 200.0);
const RADIUS: f32 = 16.0;

/// Shows the drop card while the sheet is empty. Returns true when the card was clicked.
pub fn show(ui: &mut egui::Ui, empty: bool) -> bool {
    let mut clicked = false;
    let frame = egui::Frame::new().fill(theme::STAGE);
    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        if !empty {
            return;
        }
        let area = ui.max_rect();
        let card = Rect::from_center_size(area.center(), CARD.min(area.size() - vec2(40.0, 40.0)));
        drop_card(ui.painter(), card);
        let response = ui.interact(card, ui.make_persistent_id("drop card"), Sense::click());
        clicked = response.on_hover_cursor(CursorIcon::PointingHand).clicked();
    });
    clicked
}

fn drop_card(painter: &egui::Painter, card: Rect) {
    painter.rect_filled(card, RADIUS, theme::SURF);
    let outline = rounded_outline(card.shrink(1.0), RADIUS - 1.0);
    painter.extend(Shape::dashed_line(&outline, Stroke::new(2.0, theme::LINE2), 6.0, 4.0));

    let x = card.center().x;
    let icon = Rect::from_center_size(pos2(x, card.top() + 72.0), vec2(44.0, 44.0));
    glyph::draw(painter, icon, glyph::Glyph::Upload, theme::ACCENT_TEXT);
    let line = |y: f32, text: &str, font, color| {
        painter.text(pos2(x, card.top() + y), Align2::CENTER_CENTER, text, font, color);
    };
    line(113.0, "Drop your scans here", theme::semibold(15.4), theme::TEXT);
    line(141.0, "or click to add scans · any order, any rotation", theme::regular(12.0), theme::MUTED);
}

/// Closed path round a rounded rectangle, for the dashed border.
pub(super) fn rounded_outline(r: Rect, radius: f32) -> Vec<Pos2> {
    const STEPS: u8 = 8;
    // corner centres clockwise from the top right, each with the angle its arc starts at
    let corners = [
        (pos2(r.right() - radius, r.top() + radius), -90.0_f32),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
        (pos2(r.left() + radius, r.top() + radius), 180.0),
    ];
    let mut path = Vec::new();
    for (centre, start) in corners {
        for i in 0..=STEPS {
            let a = (start + 90.0 * f32::from(i) / f32::from(STEPS)).to_radians();
            path.push(centre + radius * vec2(a.cos(), a.sin()));
        }
    }
    if let Some(&first) = path.first() {
        path.push(first);
    }
    path
}
