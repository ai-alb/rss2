//! The Selected piece card (html 220-258).

use eframe::egui::{self, pos2, vec2, Align2, CursorIcon, Rect, Sense, Stroke, StrokeKind, UiBuilder};

use super::sidebar::{self, Action};
use super::{glyph, theme, wheel};
use crate::model::crop::Side;
use crate::model::sheet::Sheet;
use crate::model::unit;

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
    /// Start or end cropping with the mouse.
    CropMode,
    CropReset,
    /// Copy this piece's crop to all others.
    CropAll,
    /// Pick another image for this piece.
    Replace,
    /// Turn this piece the way it fits the others, and crop it.
    AutoFix,
    /// Turn every visible piece 180 degrees about the middle of the layout.
    TurnLayout,
    /// Side by side (design D70): split the pair this piece is in.
    Ungroup,
    /// Side by side (design D70): pair this piece with its neighbour on the row.
    Regroup,
}

/// The most rows or columns the Row and Column lists offer (Auto-Fix reads up to 12 as well).
const MAX_PICK: usize = 12;

pub fn body(ui: &mut egui::Ui, sheet: &mut Sheet, id: u32, cropping: bool, butt: bool, action: &mut Option<Action>) {
    // widgets are per piece, so half typed text never carries over to another one
    ui.push_id(id, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let Some(p) = sheet.selected() else {
            return;
        };
        let (row, col, x, y, rot, visible) = (p.row, p.col, p.x, p.y, p.rot, p.visible);
        let crop = p.crop;

        // always in view: what is used most and what is finicky (design D49)
        let cut = columns(ui, 1);
        let (icon, text) = if cropping {
            (glyph::Glyph::Check, "Done cropping")
        } else {
            (glyph::Glyph::Scissors, "Crop with mouse")
        };
        let tip = "Drag the crop edges on the canvas (shortcut: C). Click again to finish.";
        if button(ui, cut[0], Some(icon), text, cropping, tip) {
            *action = Some(Action::Piece(PieceAction::CropMode));
        }
        let turn = columns(ui, 1);
        let tip = "Turn every visible piece 180\u{b0} around the middle of the layout. Use it when the whole result comes out upside down.";
        if turn_button(ui, turn[0], "Turn layout 180\u{b0}", tip) {
            *action = Some(Action::Piece(PieceAction::TurnLayout));
        }

        // two equal columns: Visible in a box like a button, and Remove
        let line = columns(ui, 2);
        let mut shown = visible;
        if visible_box(ui, line[0], &mut shown) {
            *action = Some(Action::Piece(PieceAction::Visible(shown)));
        }
        if sidebar::delete_button(ui, line[1], Some(glyph::Glyph::Trash), "Remove", true, "Remove this piece.") {
            *action = Some(Action::Piece(PieceAction::Remove));
        }
        // side by side (design D70): a pair found by Reorder can be split, a missed one joined by hand
        if butt {
            let line = columns(ui, 1);
            if unit::partner(&sheet.pieces, id).is_some() {
                let tip = "Split the pair this scan is in: both scans are single again and are saved as their own images.";
                if button(ui, line[0], None, "Un-group", false, tip) {
                    *action = Some(Action::Piece(PieceAction::Ungroup));
                }
            } else {
                let tip = "Make this scan and the one next to it on its row (right first, else left) one image. A scan in another pair is taken out of it.";
                if button(ui, line[0], None, "Group with neighbour", false, tip) {
                    *action = Some(Action::Piece(PieceAction::Regroup));
                }
            }
        }

        sidebar::more(ui, "piece more", |ui| {
            let auto = columns(ui, 1);
            let tip = "Rotate this piece upright and crop the page edge.";
            if sidebar::tint_button(ui, auto[0], glyph::Glyph::Zap, "Auto-Fix Selected", tip) {
                *action = Some(Action::Piece(PieceAction::AutoFix));
            }
            let cells = labelled(ui, &["Row", "Column"]);
            // one more than the grid has, so a piece can be sent to a new row or column (design D62)
            let new_row = pick(ui, cells[0], "row", row, (sheet.rows + 1).min(MAX_PICK));
            let new_col = pick(ui, cells[1], "col", col, (sheet.cols + 1).min(MAX_PICK));
            if (new_row, new_col) != (row, col) {
                *action = Some(Action::Piece(PieceAction::Cell(new_row, new_col)));
            }

            let fields = labelled(ui, &["X (px)", "Y (px)", "Rotation (\u{b0})"]);
            // side by side (design D61): the pieces attach to the grid, X and Y are off
            ui.scope_builder(UiBuilder::new().max_rect(fields[0].union(fields[1])), |ui| {
                if butt {
                    ui.disable();
                }
                if let Some(v) = number(ui, fields[0], x, 2, 1.0) {
                    edit(sheet, id, "px", |p| p.x = v);
                }
                if let Some(v) = number(ui, fields[1], y, 2, 1.0) {
                    edit(sheet, id, "py", |p| p.y = v);
                }
            });
            if let Some(v) = number(ui, fields[2], rot, 3, 0.05) {
                edit(sheet, id, "pr", |p| p.rot = v);
            }

            let turns = columns(ui, 4);
            if button(ui, turns[0], Some(glyph::Glyph::RotL), "90\u{b0}", false, "Rotate this piece 90\u{b0} anticlockwise.") {
                *action = Some(Action::Piece(PieceAction::Turn(-90.0)));
            }
            if button(ui, turns[1], Some(glyph::Glyph::RotR), "90\u{b0}", false, "Rotate this piece 90\u{b0} clockwise.") {
                *action = Some(Action::Piece(PieceAction::Turn(90.0)));
            }
            let tip = "Bring this piece to the front: where pieces overlap, the top piece wins.";
            if button(ui, turns[2], Some(glyph::Glyph::Front), "Front", false, tip) {
                *action = Some(Action::Piece(PieceAction::Stack(true)));
            }
            if button(ui, turns[3], Some(glyph::Glyph::Back), "Back", false, "Send this piece to the back.") {
                *action = Some(Action::Piece(PieceAction::Stack(false)));
            }

            let sides = [
                (["Crop left", "Crop top"], [(Side::Left, crop.l), (Side::Top, crop.t)]),
                (["Crop right", "Crop bottom"], [(Side::Right, crop.r), (Side::Bottom, crop.b)]),
            ];
            for (labels, values) in sides {
                let fields = labelled(ui, &labels);
                for (rect, (side, value)) in fields.into_iter().zip(values) {
                    if let Some(v) = number_with(ui, rect, f64::from(value), 0, 1.0, Wheel::Fast) {
                        sheet.set_crop(id, side, v);
                    }
                }
            }
            let reset = columns(ui, 1);
            if sidebar::delete_button(ui, reset[0], None, "Reset crop", true, "Remove the crop from this piece.") {
                *action = Some(Action::Piece(PieceAction::CropReset));
            }
            let all = columns(ui, 1);
            let tip = "Copy this piece\u{2019}s crop to every other piece.";
            if button(ui, all[0], None, "Apply crop to all pieces", false, tip) {
                *action = Some(Action::Piece(PieceAction::CropAll));
            }
            let swap = columns(ui, 1);
            let tip = "Swap this piece\u{2019}s image for another file, keeping its place.";
            if button(ui, swap[0], Some(glyph::Glyph::Image), "Replace image\u{2026}", false, tip) {
                *action = Some(Action::Piece(PieceAction::Replace));
            }
            // html `p.hint` (91, 256)
            ui.label(egui::RichText::new("Alt + scroll over a field to change it.").size(10.64).color(theme::MUTED));
        });
    });
}

/// The Visible checkbox in a box as big as the button beside it; the whole box takes the click.
fn visible_box(ui: &mut egui::Ui, rect: Rect, shown: &mut bool) -> bool {
    const BOX: f32 = 15.0;
    const SPACE: f32 = 8.0;
    let tip = "Untick to hide this piece from the canvas and the export.";
    let response = ui.interact(rect, ui.make_persistent_id("piece visible box"), Sense::click());
    let fill = if response.hovered() { theme::SURF3 } else { theme::SURF2 };
    ui.painter().rect(rect, 8.0, fill, Stroke::new(1.0, theme::LINE2), StrokeKind::Inside);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let word = ui.painter().layout_no_wrap("Visible".to_owned(), font, theme::TEXT);
    // the checkbox sits on top of the box, so a click on it is its own and a click beside it is the box's
    let inner = Rect::from_center_size(rect.center(), vec2(BOX + SPACE + word.size().x, CONTROL));
    let mut changed = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked();
    if changed {
        *shown = !*shown;
    }
    let check = ui.put(inner, |ui: &mut egui::Ui| super::check::checkbox(ui, &mut *shown, "Visible"));
    changed |= check.changed();
    changed
}

/// Html `button.turn` (CSS 55-56): warning colour.
fn turn_button(ui: &mut egui::Ui, rect: Rect, text: &str, tip: &str) -> bool {
    const ICON: f32 = 13.85;
    const SPACE: f32 = 7.0;
    let response = ui.interact(rect, ui.make_persistent_id(text), Sense::click());
    let fill = theme::mix(theme::WARN, theme::SURF2, if response.hovered() { 0.18 } else { 0.10 });
    let line = theme::mix(theme::WARN, theme::LINE2, 0.5);
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let at = pos2(rect.center().x + (ICON + SPACE) / 2.0, rect.center().y);
    let shown = painter.text(at, Align2::CENTER_CENTER, text, theme::semibold(12.04), theme::WARN);
    let icon = Rect::from_center_size(pos2(shown.left() - SPACE - ICON / 2.0, rect.center().y), vec2(ICON, ICON));
    glyph::draw(painter, icon, glyph::Glyph::RotR, theme::WARN);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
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
pub(super) fn columns(ui: &mut egui::Ui, n: usize) -> Vec<Rect> {
    let width = ui.available_width();
    let each = (width - GAP * (n - 1) as f32) / n as f32;
    let (row, _) = ui.allocate_exact_size(vec2(width, CONTROL), Sense::hover());
    (0..n).map(|i| Rect::from_min_size(pos2(row.left() + i as f32 * (each + GAP), row.top()), vec2(each, CONTROL))).collect()
}

/// Equal columns with a small label over each (html `.g2`, `.g3`). Returns the control rects.
pub(super) fn labelled(ui: &mut egui::Ui, labels: &[&str]) -> Vec<Rect> {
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
    if let Some(i) = wheel::cycle(ui, rect, ui.scope_id().with(("cycle", id)), current, count) {
        chosen = i;
    }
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
pub(super) fn number(ui: &mut egui::Ui, rect: Rect, value: f64, decimals: usize, speed: f64) -> Option<f64> {
    number_with(ui, rect, value, decimals, speed, Wheel::Step(speed))
}

/// What Alt + wheel does on a number field (html 901-967).
#[derive(Clone, Copy)]
pub(super) enum Wheel {
    /// `step` per notch, Shift = 10 x.
    Step(f64),
    /// Crop fields: whole steps, bigger when scrolled fast.
    Fast,
}

pub(super) fn number_with(ui: &mut egui::Ui, rect: Rect, value: f64, decimals: usize, speed: f64, wheel: Wheel) -> Option<f64> {
    let scale = 10f64.powi(decimals as i32);
    let id = ui.scope_id().with(("wheel", (rect.min.x * 10.0) as i32, (rect.min.y * 10.0) as i32));
    let stepped = match wheel {
        Wheel::Step(step) => wheel::tick(ui, rect, id).map(|(dir, shift)| value - f64::from(dir) * step * if shift { 10.0 } else { 1.0 }),
        Wheel::Fast => Some(wheel::fast_steps(ui, rect, id)).filter(|n| *n != 0).map(|n| value + n as f64),
    };
    let mut v = value;
    // a child at `rect`, so the row's height is not added a second time
    let changed = ui
        .scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            sidebar::field_style(ui);
            ui.put(rect, egui::DragValue::new(&mut v).max_decimals(decimals).speed(speed)).changed()
        })
        .inner;
    if let Some(s) = stepped {
        return Some((s * scale).round() / scale);
    }
    let shown = (value * scale).round() / scale;
    (changed && v.is_finite() && (v - shown).abs() > 0.1 / scale).then_some(v)
}

/// A button with an optional icon left of its text. `on` = switched on (html `button.on`).
pub(super) fn button(ui: &mut egui::Ui, rect: Rect, icon: Option<glyph::Glyph>, text: &str, on: bool, tip: &str) -> bool {
    const ICON: f32 = 13.85;
    const SPACE: f32 = 5.0;
    let response = ui.interact(rect, ui.make_persistent_id(tip), Sense::click());
    let (fill, line, colour) = if on {
        (theme::ACCENT, theme::ACCENT, egui::Color32::WHITE)
    } else if response.hovered() {
        (theme::SURF3, theme::LINE2, theme::TEXT)
    } else {
        (theme::SURF2, theme::LINE2, theme::TEXT)
    };
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let lead = if icon.is_some() { ICON + SPACE } else { 0.0 };
    let at = pos2(rect.center().x + lead / 2.0, rect.center().y);
    let shown = painter.text(at, Align2::CENTER_CENTER, text, theme::regular(12.04), colour);
    if let Some(icon) = icon {
        let place = Rect::from_center_size(pos2(shown.left() - SPACE - ICON / 2.0, rect.center().y), vec2(ICON, ICON));
        glyph::draw(painter, place, icon, colour);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}
