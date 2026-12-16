//! The left column: one collapsible card per step. Only the Scans card has content so far.

use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, Rect, RichText, Sense, Shape, Stroke, StrokeKind};

use super::gridmap::GridMap;
use super::{glyph, theme};
use crate::model::sheet::Sheet;

const WIDTH: f32 = 360.0;
const PADDING: i8 = 12;
const HEADER: f32 = 38.0;
const RADIUS: u8 = 12;

struct Card {
    title: &'static str,
    icon: glyph::Glyph,
    open: bool,
}

/// How the line of text under the Scans card is coloured (html `#msg`, `.ok`, `.bad`).
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    Ok,
    Bad,
}

pub struct Status {
    pub text: String,
    pub tone: Tone,
}

pub struct Sidebar {
    cards: [Card; 3],
    map: GridMap,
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
            map: GridMap::new(),
        }
    }

    /// Returns true when "Add scans" was pressed.
    pub fn show(&mut self, ui: &mut egui::Ui, sheet: &mut Sheet, status: &Status) -> bool {
        let mut add = false;
        let frame = egui::Frame::new().fill(theme::SURF).inner_margin(PADDING);
        egui::Panel::left("sidebar").exact_size(WIDTH).resizable(false).frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                for (i, card) in self.cards.iter_mut().enumerate() {
                    show_card(ui, card, |ui| {
                        if i == 0 {
                            scans_body(ui, &mut self.map, sheet, status, &mut add);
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
            // html `details.step > .body`: padding 2px 12px 12px
            let margin = egui::Margin { left: PADDING, right: PADDING, top: 2, bottom: PADDING };
            egui::Frame::new().inner_margin(margin).show(ui, body);
        }
    });
}

/// Html lines 203-218. Reset layout and Remove all come with their features.
fn scans_body(ui: &mut egui::Ui, map: &mut GridMap, sheet: &mut Sheet, status: &Status, add: &mut bool) {
    ui.spacing_mut().item_spacing.y = 8.0;
    add_row(ui, sheet, add);
    if let Some(id) = map.show(ui, sheet) {
        sheet.sel = Some(id);
    }
    flow(ui);
    ui.label(RichText::new("Drop scans anywhere, in any order.").size(10.64).color(theme::MUTED));
    if !status.text.is_empty() {
        let colour = match status.tone {
            Tone::Plain => theme::MUTED,
            Tone::Ok => theme::OK,
            Tone::Bad => theme::ERR,
        };
        ui.label(RichText::new(&status.text).size(11.2).color(colour));
    }
}

/// "Add scans…" and the rough overlap field: two equal columns, bottoms level, 34 px controls.
fn add_row(ui: &mut egui::Ui, sheet: &mut Sheet, add: &mut bool) {
    const CONTROL: f32 = 34.0;
    const LABEL: f32 = 15.0;
    const GAP: f32 = 8.0;
    let width = ui.available_width();
    let half = (width - GAP) / 2.0;
    let (row, _) = ui.allocate_exact_size(vec2(width, LABEL + 4.0 + CONTROL), Sense::hover());
    let top = row.top() + LABEL + 4.0;
    let button = Rect::from_min_size(pos2(row.left(), top), vec2(half, CONTROL));
    if tint_button(ui, button, "Add scans\u{2026}") {
        *add = true;
    }
    let left = row.left() + half + GAP;
    ui.painter().text(pos2(left, row.top() + LABEL / 2.0), Align2::LEFT_CENTER, "Rough overlap %", theme::regular(10.36), theme::MUTED);
    let field = Rect::from_min_size(pos2(left, top), vec2(half, CONTROL));
    ui.scope(|ui| {
        let radius = egui::CornerRadius::same(8);
        let widgets = &mut ui.style_mut().visuals.widgets;
        for w in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
            w.weak_bg_fill = theme::SURF2;
            w.bg_fill = theme::SURF2;
            w.bg_stroke = Stroke::new(1.0, theme::LINE2);
            w.corner_radius = radius;
        }
        ui.put(field, egui::DragValue::new(&mut sheet.overlap).range(0.0..=60.0).fixed_decimals(0).speed(0.2));
    });
}

/// Html `button.tint`: accent tinted, upload icon left of the text. Returns true when clicked.
fn tint_button(ui: &mut egui::Ui, rect: Rect, text: &str) -> bool {
    const ICON: f32 = 13.85;
    const GAP: f32 = 7.0;
    let response = ui.interact(rect, ui.make_persistent_id(text), Sense::click());
    let fill = theme::mix(theme::ACCENT, theme::SURF2, if response.hovered() { 0.26 } else { 0.16 });
    let line = theme::mix(theme::ACCENT, theme::LINE2, 0.5);
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    // the text sits centred in what is left of the group (icon + gap + text)
    let at = pos2(rect.center().x + (ICON + GAP) / 2.0, rect.center().y);
    let shown = painter.text(at, Align2::CENTER_CENTER, text, theme::regular(12.04), theme::ACCENT_TEXT);
    let icon = Rect::from_center_size(pos2(shown.left() - GAP - ICON / 2.0, rect.center().y), vec2(ICON, ICON));
    glyph::draw(painter, icon, glyph::Glyph::Upload, theme::ACCENT_TEXT);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Choose the scan images. Any order, any rotation; you can also drop files anywhere on the window.")
        .clicked()
}

/// Html `.flow`: the order of work as pills that wrap.
fn flow(ui: &mut egui::Ui) {
    const GAP: f32 = 6.0;
    const HEIGHT: f32 = 21.4;
    let font = theme::semibold(10.64);
    let galleys: Vec<_> = ["1 Add scans", "2 Auto-Fix All", "3 Download"]
        .into_iter()
        .map(|t| ui.painter().layout_no_wrap(t.to_string(), font.clone(), theme::ACCENT_TEXT))
        .collect();
    let width = ui.available_width();
    let mut spots = Vec::new();
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    for g in &galleys {
        let w = g.rect.width() + 22.0;
        if x > 0.0 && x + w > width {
            x = 0.0;
            y += HEIGHT + GAP;
        }
        spots.push(vec2(x, y));
        x += w + GAP;
    }
    let (area, _) = ui.allocate_exact_size(vec2(width, y + HEIGHT), Sense::hover());
    let fill = theme::mix(theme::ACCENT, theme::SURF2, 0.16);
    let line = theme::mix(theme::ACCENT, theme::LINE2, 0.4);
    let painter = ui.painter();
    for (g, spot) in galleys.into_iter().zip(spots) {
        let pill = Rect::from_min_size(area.min + spot, vec2(g.rect.width() + 22.0, HEIGHT));
        painter.rect(pill, HEIGHT / 2.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
        painter.galley(pill.min + vec2(11.0, (HEIGHT - g.rect.height()) / 2.0), g, Color32::WHITE);
    }
}
