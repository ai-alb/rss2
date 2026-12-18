//! The `Edit shortcuts` view of the Help window (design D42, D45). One row per action: its name, a key cap to
//! click, and `Reset` while the key is not the shipped one. Click the cap, press the new key. A key that another
//! action has is refused: the cap turns red and says who has it. Esc and Enter are fixed.

use eframe::egui::{self, vec2, Align, Align2, CursorIcon, Event, Key, Layout, RichText, Sense, Stroke, StrokeKind};

use super::{card, State, BODY, KBD};
use crate::config;
use crate::keys::{self, Act, KeyMap, ALL};
use crate::ui::theme;

/// Key cap button size: wide enough for `Press a key...` and the longest key name.
const CAP: egui::Vec2 = vec2(104.0, 24.0);
/// `Reset` button size.
const RESET: egui::Vec2 = vec2(50.0, 24.0);
/// Row height.
const ROW: f32 = 30.0;

/// How a key cap looks.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    Waiting,
    Refused,
}

/// A line under a row: why its key was not taken.
pub struct Note {
    pub act: Act,
    pub text: String,
}

/// The whole view: help line, the rows, the reset line.
pub fn view(ui: &mut egui::Ui, state: &mut State, map: &mut KeyMap) {
    take_key(ui, state, map);
    ui.spacing_mut().item_spacing.y = 12.0;
    card(ui, "Shortcuts", |ui| {
        let hint = "Click a key, then press the new one. Esc cancels. Esc and Enter cannot be changed.";
        ui.add(egui::Label::new(RichText::new(hint).size(BODY - 1.5).color(theme::MUTED)).wrap());
        for act in ALL {
            row(ui, act, state, map);
        }
    });
    footer(ui, state, map);
}

/// While a cap waits: the next key press goes to its action.
fn take_key(ui: &mut egui::Ui, state: &mut State, map: &mut KeyMap) {
    let Some(act) = state.capture else {
        return;
    };
    let Some(key) = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            // `?` is Shift + `/` on some keyboards
            Event::Key { key, pressed: true, repeat: false, modifiers, .. } => {
                Some(if *key == Key::Slash && modifiers.shift { Key::Questionmark } else { *key })
            }
            _ => None,
        })
    }) else {
        return;
    };
    // the press is this view's: a focused button must not take it as a click, nothing else may act on it
    ui.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { key: k, .. } if *k == key || (*k == Key::Slash && key == Key::Questionmark))));
    if !keys::allowed(key) {
        let why = if key == Key::Enter { "Enter cannot be changed.".to_owned() } else { format!("{} cannot be a shortcut.", keys::label(key)) };
        state.note = Some(Note { act, text: why });
        return;
    }
    state.capture = None;
    match map.set(act, key) {
        Ok(()) => {
            state.note = None;
            state.changed = true;
        }
        Err(other) => {
            state.note = Some(Note { act, text: format!("{} is already used for \"{}\".", keys::label(key), other.title()) });
        }
    }
}

/// One action: name on the left, `Reset` and the key cap on the right, the note under it.
fn row(ui: &mut egui::Ui, act: Act, state: &mut State, map: &mut KeyMap) {
    let waiting = state.capture == Some(act);
    let note = state.note.as_ref().filter(|n| n.act == act).map(|n| n.text.clone());
    let look = if waiting {
        Look::Waiting
    } else if note.is_some() {
        Look::Refused
    } else {
        Look::Plain
    };
    let mut cap_clicked = false;
    let mut reset_clicked = false;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.label(RichText::new(act.title()).size(BODY).color(theme::TEXT));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let text = if waiting { "Press a key\u{2026}".to_owned() } else { keys::label(map.get(act)) };
            cap_clicked = cap_button(ui, &text, look);
            if !map.is_default_for(act) {
                reset_clicked = reset_button(ui, act);
            }
        });
    });
    if let Some(text) = note {
        ui.add(egui::Label::new(RichText::new(text).size(BODY - 1.5).color(theme::ERR)).wrap());
    }
    if cap_clicked {
        state.capture = if waiting { None } else { Some(act) };
        state.note = None;
        state.armed = false;
    }
    if reset_clicked {
        state.capture = None;
        state.armed = false;
        match map.reset(act) {
            Ok(()) => {
                state.note = None;
                state.changed = true;
            }
            Err(other) => {
                let text = format!("{} is used for \"{}\" now. Change that first.", keys::label(act.default_key()), other.title());
                state.note = Some(Note { act, text });
            }
        }
    }
}

/// The key cap: monospace, like the caps in the cards (html `kbd`), but a button.
fn cap_button(ui: &mut egui::Ui, text: &str, look: Look) -> bool {
    let (rect, response) = ui.allocate_exact_size(CAP, Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let (fill, line, color) = match look {
        Look::Plain => (if response.hovered() { theme::LINE } else { theme::SURF3 }, theme::LINE2, theme::TEXT),
        Look::Waiting => (theme::mix(theme::ACCENT, theme::SURF3, 0.8), theme::ACCENT_TEXT, theme::ACCENT_TEXT),
        Look::Refused => (theme::mix(theme::ERR, theme::SURF3, 0.86), theme::ERR, theme::ERR),
    };
    let painter = ui.painter();
    painter.rect(rect, 6.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    painter.text(rect.center(), Align2::CENTER_CENTER, text, egui::FontId::monospace(KBD), color);
    response.clicked()
}

/// `Reset` for one row. Red at rest, stronger under the pointer, like every button that resets or deletes.
fn reset_button(ui: &mut egui::Ui, act: Act) -> bool {
    let (rect, response) = ui.allocate_exact_size(RESET, Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("Back to {}", keys::label(act.default_key())));
    let hot = response.hovered();
    let fill = theme::mix(theme::ERR, theme::SURF2, if hot { 0.20 } else { 0.08 });
    let line = theme::mix(theme::ERR, theme::LINE2, if hot { 0.6 } else { 0.4 });
    ui.painter().rect(rect, 6.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Reset", theme::regular(12.04), theme::ERR);
    response.clicked()
}

/// `Reset keys and settings` (asks with a second click) and where they are kept.
fn footer(ui: &mut egui::Ui, state: &mut State, map: &mut KeyMap) {
    ui.horizontal(|ui| {
        let changed = !map.is_default() || state.settings_changed;
        let text = if state.armed { "Click again to reset keys and settings" } else { "Reset keys and settings" };
        let (rect, response) = ui.allocate_exact_size(vec2(260.0, 32.0), Sense::click());
        let response = response.on_hover_cursor(if changed { CursorIcon::PointingHand } else { CursorIcon::Default });
        // red at rest; dim while there is nothing to reset
        let hot = changed && (response.hovered() || state.armed);
        let strength = if !changed { 0.04 } else if hot { 0.20 } else { 0.08 };
        let fill = theme::mix(theme::ERR, theme::SURF2, strength);
        let line = theme::mix(theme::ERR, theme::LINE2, if hot { 0.6 } else if changed { 0.4 } else { 0.15 });
        let color = if changed { theme::ERR } else { theme::mix(theme::ERR, theme::SURF2, 0.5) };
        ui.painter().rect(rect, 8.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, theme::regular(12.04), color);
        if changed && response.clicked() {
            if state.armed {
                map.reset_all();
                state.reset_settings = state.settings_changed;
                state.armed = false;
                state.capture = None;
                state.note = None;
                state.changed = true;
            } else {
                state.armed = true;
            }
        } else if !changed {
            state.armed = false;
        }
    });
    let place = config::dir().map_or_else(|| "the Windows settings folder".to_owned(), |d| d.display().to_string());
    let note = format!("Changed keys (keys.txt) and settings (settings.txt) are saved in {place}.");
    ui.add(egui::Label::new(RichText::new(note).size(BODY - 1.5).color(theme::MUTED)).wrap());
}
