//! Checkbox and slider in the html look (`accent-color: var(--accent)`, html line 61): a ticked box
//! and the slider fill are solid blue. egui's own widgets stay grey when on.

use eframe::egui::{pos2, vec2, Color32, CornerRadius, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui};

use super::theme;

const BOX: f32 = 15.0;
/// html `label.inline` gap.
const GAP: f32 = 8.0;
const THUMB: f32 = 8.0;
const RAIL: f32 = 4.0;

fn dim(c: Color32, on: bool) -> Color32 {
    if on {
        c
    } else {
        theme::fade(c, 0.45)
    }
}

/// A checkbox with its text. `changed()` is true on the click that flips it.
pub fn checkbox(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let enabled = ui.is_enabled();
    let font = TextStyle::Body.resolve(ui.style());
    let wrap = (ui.available_width() - BOX - GAP).max(20.0);
    let galley = ui.painter().layout(text.to_owned(), font, dim(theme::TEXT, enabled), wrap);
    let height = galley.size().y.max(ui.spacing().interact_size.y).max(BOX);
    let (rect, mut response) = ui.allocate_exact_size(vec2(BOX + GAP + galley.size().x, height), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let square = Rect::from_min_size(pos2(rect.left(), rect.center().y - BOX / 2.0), vec2(BOX, BOX));
        let hot = response.hovered() && enabled;
        let radius = CornerRadius::same(3);
        if *on {
            let fill = if hot { theme::mix(theme::ACCENT_TEXT, theme::ACCENT, 0.35) } else { theme::ACCENT };
            ui.painter().rect(square, radius, dim(fill, enabled), Stroke::NONE, StrokeKind::Inside);
            let tick = vec![
                pos2(square.left() + 3.4, square.center().y + 0.2),
                pos2(square.left() + 6.4, square.bottom() - 4.0),
                pos2(square.right() - 3.2, square.top() + 4.2),
            ];
            ui.painter().add(Shape::line(tick, Stroke::new(1.8, dim(Color32::WHITE, enabled))));
        } else {
            let line = if hot { theme::ACCENT_TEXT } else { theme::MUTED };
            ui.painter().rect(square, radius, dim(theme::SURF3, enabled), Stroke::new(1.0, dim(line, enabled)), StrokeKind::Inside);
        }
        let at = pos2(rect.left() + BOX + GAP, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, theme::TEXT);
    }
    response
}

/// Horizontal slider over `min..=max` in whole `step`s, as the html range input: grey rail, blue
/// fill up to a blue round thumb. No number beside it.
pub fn slider(ui: &mut Ui, value: &mut f64, min: f64, max: f64, step: f64) -> Response {
    let enabled = ui.is_enabled();
    let (rect, mut response) = ui.allocate_exact_size(vec2(ui.available_width().max(40.0), THUMB * 2.0), Sense::click_and_drag());
    let span = (rect.width() - THUMB * 2.0).max(1.0);
    if enabled && (response.dragged() || response.clicked()) {
        if let Some(p) = response.interact_pointer_pos() {
            let t = ((p.x - rect.left() - THUMB) / span).clamp(0.0, 1.0);
            let v = (min + f64::from(t) * (max - min)).clamp(min, max);
            let v = if step > 0.0 { ((v - min) / step).round() * step + min } else { v };
            if (v - *value).abs() > f64::EPSILON {
                *value = v;
                response.mark_changed();
            }
        }
    }
    if ui.is_rect_visible(rect) {
        let t = if max > min { ((*value - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let x = rect.left() + THUMB + span * t;
        let rail = Rect::from_center_size(rect.center(), vec2(rect.width(), RAIL));
        let round = CornerRadius::same(2);
        ui.painter().rect_filled(rail, round, dim(theme::LINE2, enabled));
        let filled = Rect::from_min_max(rail.min, pos2(x, rail.max.y));
        ui.painter().rect_filled(filled, round, dim(theme::ACCENT, enabled));
        let hot = (response.hovered() || response.dragged()) && enabled;
        let fill = if hot { theme::mix(theme::ACCENT_TEXT, theme::ACCENT, 0.35) } else { theme::ACCENT };
        ui.painter().circle_filled(pos2(x, rect.center().y), THUMB, dim(fill, enabled));
    }
    response
}
