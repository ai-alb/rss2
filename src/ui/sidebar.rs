//! The left column: one collapsible card per step. Only the Scans card has content so far.

use eframe::egui::{self, pos2, vec2, Align2, CursorIcon, Rect, Sense, Shape, Stroke};

use super::{glyph, theme};

const WIDTH: f32 = 360.0;
const PADDING: i8 = 12;
const HEADER: f32 = 38.0;
const RADIUS: u8 = 12;

struct Card {
    title: &'static str,
    icon: glyph::Glyph,
    open: bool,
}

pub struct Sidebar {
    cards: [Card; 3],
}

impl Sidebar {
    pub fn new() -> Self {
        let card = |title, icon| Card { title, icon, open: true };
        Self {
            cards: [
                card("Scans", glyph::Glyph::Layers),
                card("Align", glyph::Glyph::Target),
                card("Export", glyph::Glyph::Download),
            ],
        }
    }

    /// Returns true when "Add scans" was pressed.
    pub fn show(&mut self, ui: &mut egui::Ui, status: &str, count: usize) -> bool {
        let mut add = false;
        let frame = egui::Frame::new().fill(theme::SURF).inner_margin(PADDING);
        egui::Panel::left("sidebar").exact_size(WIDTH).resizable(false).frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                for (i, card) in self.cards.iter_mut().enumerate() {
                    show_card(ui, card, |ui| {
                        if i == 0 {
                            scans_body(ui, status, count, &mut add);
                        }
                    });
                }
            });
        });
        add
    }
}

fn show_card(ui: &mut egui::Ui, card: &mut Card, body: impl FnOnce(&mut egui::Ui)) {
    let frame = egui::Frame::new().stroke(Stroke::new(1.0, theme::LINE)).corner_radius(RADIUS);
    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER), Sense::click());
        if response.clone().on_hover_cursor(CursorIcon::PointingHand).hovered() {
            ui.painter().rect_filled(row, RADIUS, theme::SURF2);
        }
        let painter = ui.painter();
        let icon = Rect::from_center_size(pos2(row.left() + 20.0, row.center().y), vec2(14.0, 14.0));
        glyph::draw(painter, icon, card.icon, theme::ACCENT_TEXT);
        let text_at = pos2(icon.right() + 9.0, row.center().y);
        painter.text(text_at, Align2::LEFT_CENTER, card.title, theme::semibold(12.6), theme::TEXT);

        // chevron: points down when closed, up when open
        let c = pos2(row.right() - 19.0, row.center().y);
        let dy = if card.open { -1.6 } else { 1.6 };
        let points = vec![pos2(c.x - 3.2, c.y - dy), pos2(c.x, c.y + dy), pos2(c.x + 3.2, c.y - dy)];
        painter.add(Shape::line(points, Stroke::new(1.5, theme::MUTED)));

        if response.clicked() {
            card.open = !card.open;
        }
        if card.open {
            egui::Frame::new().inner_margin(PADDING).show(ui, body);
        }
    });
}

fn scans_body(ui: &mut egui::Ui, status: &str, count: usize, add: &mut bool) {
    ui.spacing_mut().item_spacing.y = 8.0;
    if ui.button("Add scans").clicked() {
        *add = true;
    }
    if count > 0 {
        ui.label(format!("{count} scan(s) on the sheet."));
    }
    if !status.is_empty() {
        ui.label(status);
    }
}
