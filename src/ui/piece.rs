//! The Selected piece card (html 220-258). Crop fields and Replace come with the next part.

use eframe::egui::{self, pos2, vec2, Align2, CursorIcon, Rect, Sense, Stroke, StrokeKind, UiBuilder};

use super::sidebar::{self, Action};
use super::{glyph, theme};
use crate::model::sheet::Sheet;

const CONTROL: f32 = 34.0;
const LABEL: f32 = 15.0;
const GAP: f32 = 8.0;

/// What the card asks for; all of it applies to the selected piece.
pub enum PieceAction {
    /// Move to the cell (row, column).
    Cell(usize, usize),
    /// Turn by this many degrees.
    Turn(f64),
    /// To the front (true) or the back.
    Stack(bool),
    Visible(bool),
    Remove,
}

pub fn body(ui: &mut egui::Ui, sheet: &mut Sheet, id: u32, action: &mut Option<Action>) {
    // widgets are per piece, so half typed text never carries over to another one
    ui.push_id(id, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let Some(p) = sheet.selected() else {
            return;
        };
        let (row, col, x, y, rot, visible) = (p.row, p.col, p.x, p.y, p.rot, p.visible);

        let cells = labelled(ui, &["Row", "Column"]);
        let new_row = pick(ui, cells[0], "row", row, sheet.rows);
        let new_col = pick(ui, cells[1], "col", col, sheet.cols);
        if (new_row, new_col) != (row, col) {
            *action = Some(Action::Piece(PieceAction::Cell(new_row, new_col)));
        }

        let fields = labelled(ui, &["X (px)", "Y (px)", "Rotation (\u{b0})"]);
        if let Some(v) = number(ui, fields[0], x, 2, 1.0) {
            edit(sheet, id, "px", |p| p.x = v);
        }
        if let Some(v) = number(ui, fields[1], y, 2, 1.0) {
            edit(sheet, id, "py", |p| p.y = v);
        }
        if let Some(v) = number(ui, fields[2], rot, 3, 0.05) {
            edit(sheet, id, "pr", |p| p.rot = v);
        }

        let turns = columns(ui, 4);
        if button(ui, turns[0], glyph::Glyph::RotL, "90\u{b0}", "Rotate this piece 90\u{b0} anticlockwise.") {
            *action = Some(Action::Piece(PieceAction::Turn(-90.0)));
        }
        if button(ui, turns[1], glyph::Glyph::RotR, "90\u{b0}", "Rotate this piece 90\u{b0} clockwise.") {
            *action = Some(Action::Piece(PieceAction::Turn(90.0)));
        }
        let tip = "Bring this piece to the front: where pieces overlap, the top piece wins.";
        if button(ui, turns[2], glyph::Glyph::Front, "Front", tip) {
            *action = Some(Action::Piece(PieceAction::Stack(true)));
        }
        if button(ui, turns[3], glyph::Glyph::Back, "Back", "Send this piece to the back.") {
            *action = Some(Action::Piece(PieceAction::Stack(false)));
        }

        let last = columns(ui, 2);
        let mut shown = visible;
        let check = ui.put(last[0], egui::Checkbox::new(&mut shown, "Visible"));
        if check.on_hover_text("Untick to hide this piece from the canvas and the export.").changed() {
            *action = Some(Action::Piece(PieceAction::Visible(shown)));
        }
        if sidebar::delete_button(ui, last[1], "Remove", true, "Remove this piece.") {
            *action = Some(Action::Piece(PieceAction::Remove));
        }
    });
}

/// A typed or dragged change of the pose; changes close together share one undo step.
fn edit(sheet: &mut Sheet, id: u32, kind: &'static str, set: impl FnOnce(&mut crate::model::piece::Piece)) {
    sheet.remember_once(id, kind, "edit");
    if let Some(p) = sheet.piece_mut(id) {
        set(p);
        p.warn = false;
    }
}

/// Equal columns, `CONTROL` high.
fn columns(ui: &mut egui::Ui, n: usize) -> Vec<Rect> {
    let width = ui.available_width();
    let each = (width - GAP * (n - 1) as f32) / n as f32;
    let (row, _) = ui.allocate_exact_size(vec2(width, CONTROL), Sense::hover());
    (0..n).map(|i| Rect::from_min_size(pos2(row.left() + i as f32 * (each + GAP), row.top()), vec2(each, CONTROL))).collect()
}

/// Equal columns with a small label over each (html `.g2`, `.g3`). Returns the control rects.
fn labelled(ui: &mut egui::Ui, labels: &[&str]) -> Vec<Rect> {
    let width = ui.available_width();
    let each = (width - GAP * (labels.len() - 1) as f32) / labels.len() as f32;
    let (row, _) = ui.allocate_exact_size(vec2(width, LABEL + 4.0 + CONTROL), Sense::hover());
    let mut fields = Vec::with_capacity(labels.len());
    for (i, label) in labels.iter().enumerate() {
        let left = row.left() + i as f32 * (each + GAP);
        let at = pos2(left, row.top() + LABEL / 2.0);
        ui.painter().text(at, Align2::LEFT_CENTER, label, theme::regular(10.36), theme::MUTED);
        fields.push(Rect::from_min_size(pos2(left, row.top() + LABEL + 4.0), vec2(each, CONTROL)));
    }
    fields
}

/// Drop-down of 1..=`count`; returns the chosen index.
fn pick(ui: &mut egui::Ui, rect: Rect, id: &str, current: usize, count: usize) -> usize {
    let mut chosen = current;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        sidebar::field_style(ui);
        ui.spacing_mut().interact_size.y = CONTROL;
        egui::ComboBox::from_id_salt(id).width(rect.width()).selected_text((current + 1).to_string()).show_ui(ui, |ui| {
            for i in 0..count {
                ui.selectable_value(&mut chosen, i, (i + 1).to_string());
            }
        });
    });
    chosen
}

/// A number field. Returns the new value only when it was really changed: leaving the field after
/// typing mode gives back the rounded text, which must not count.
fn number(ui: &mut egui::Ui, rect: Rect, value: f64, decimals: usize, speed: f64) -> Option<f64> {
    let mut v = value;
    // a child at `rect`, so the row's height is not added a second time
    let changed = ui
        .scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            sidebar::field_style(ui);
            ui.put(rect, egui::DragValue::new(&mut v).max_decimals(decimals).speed(speed)).changed()
        })
        .inner;
    let scale = 10f64.powi(decimals as i32);
    let shown = (value * scale).round() / scale;
    (changed && v.is_finite() && (v - shown).abs() > 0.1 / scale).then_some(v)
}

/// A plain button with an icon left of its text.
fn button(ui: &mut egui::Ui, rect: Rect, icon: glyph::Glyph, text: &str, tip: &str) -> bool {
    const ICON: f32 = 13.85;
    const SPACE: f32 = 5.0;
    let response = ui.interact(rect, ui.make_persistent_id(tip), Sense::click());
    let fill = if response.hovered() { theme::SURF3 } else { theme::SURF2 };
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.0, theme::LINE2), StrokeKind::Inside);
    let at = pos2(rect.center().x + (ICON + SPACE) / 2.0, rect.center().y);
    let shown = painter.text(at, Align2::CENTER_CENTER, text, theme::regular(12.04), theme::TEXT);
    let place = Rect::from_center_size(pos2(shown.left() - SPACE - ICON / 2.0, rect.center().y), vec2(ICON, ICON));
    glyph::draw(painter, place, icon, theme::TEXT);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}
