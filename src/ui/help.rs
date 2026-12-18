//! The Help window (html header menu 163-199, CSS 143-157, widened by design D42) and the button that opens it.
//! The html header is gone, so the button sits at the top right of the stage. The window is centred, at most
//! `MAX_SIDE` big, and scrolls. Four cards: Mouse, Keyboard, Modes, Tips; two columns when the window is wide.
//! Esc, the Help key or a click outside closes it. `Edit shortcuts` swaps the cards for the key list
//! (`help/edit.rs`). Text: `help/text.rs`.

mod edit;
mod text;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, vec2, Align, Align2, CursorIcon, Layout, Margin, Rect, RichText, Sense, Stroke};

use self::text::{Cap, Row};
use super::{theme, toolbar};
use crate::keys::{Act, KeyMap};

/// Largest window (design D42: 760 x 600 pt).
const MAX_SIDE: (f32, f32) = (760.0, 600.0);
/// Space left free around the window on every side, on a small screen.
const MARGIN: f32 = 32.0;
/// Smallest window, for a tiny screen.
const MIN_SIDE: (f32, f32) = (320.0, 200.0);
/// Window frame padding.
const PAD_X: f32 = 18.0;
const PAD_Y: f32 = 14.0;
/// Card padding.
const CARD_PAD: f32 = 12.0;
/// Space between cards, and between the two columns.
const GAP: f32 = 12.0;
/// Inner width from which the cards sit in two columns.
const WIDE: f32 = 640.0;
/// Body text: smaller than v0.66, still bigger than html (14 px at .86 rem).
const BODY: f32 = 14.5;
/// Key caps.
const KBD: f32 = 12.5;
/// Card heading.
const HEAD: f32 = 11.5;
/// Window title.
const TITLE: f32 = 18.0;
/// Gap between the key column and the text (html `.keys` 14 px).
const KEY_GAP: f32 = 12.0;
/// Key cap padding 7 x 2 plus border 1 x 2 (`kbd` CSS 154).
const CAP_EXTRA: f32 = 16.0;
/// A key list wider than this share of the card goes above its text instead of beside it.
const KEY_SHARE: f32 = 0.45;

/// What the Help window is doing.
#[derive(Default)]
pub struct State {
    /// The window is open.
    pub open: bool,
    /// The key list is shown instead of the cards.
    editing: bool,
    /// The action whose cap waits for a key.
    capture: Option<Act>,
    /// The line under a row of the key list.
    note: Option<edit::Note>,
    /// `Reset all keys` was clicked once and waits for the second click.
    armed: bool,
    /// A key changed: the app saves `keys.txt`.
    changed: bool,
    /// Some Export or Align value differs from the default (set by the app each frame).
    pub settings_changed: bool,
    /// The reset button was confirmed: the app puts the Export and Align cards back.
    reset_settings: bool,
}

impl State {
    /// A cap waits for a key: no other key may act.
    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    /// Opens or closes the window.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if !self.open {
            self.leave_edit();
        }
    }

    /// Esc: one step back (stop waiting for a key, leave the key list, close).
    pub fn escape(&mut self) {
        if self.capture.take().is_some() {
            self.note = None;
        } else if self.editing {
            self.leave_edit();
        } else {
            self.open = false;
        }
    }

    /// True once after the settings reset was confirmed.
    pub fn take_reset_settings(&mut self) -> bool {
        std::mem::take(&mut self.reset_settings)
    }

    /// True once after a key changed.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn leave_edit(&mut self) {
        self.editing = false;
        self.capture = None;
        self.note = None;
        self.armed = false;
    }
}

/// Shows the Help button at the top right of `stage` and, while open, the window under it.
pub fn show(ctx: &egui::Context, stage: Rect, state: &mut State, map: &mut KeyMap) {
    let chip = egui::Area::new(egui::Id::unique("help button"))
        .order(egui::Order::Foreground)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(stage.right_top() + vec2(-12.0, 12.0))
        .show(ctx, |ui| {
            toolbar::bar_frame()
                .show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 32.0;
                    toolbar::button(ui, None, "Help", state.open, "Keyboard shortcuts and tips.")
                })
                .inner
        });
    let chip_rect = chip.response.rect;
    if chip.inner {
        state.toggle();
    }
    if !state.open {
        return;
    }
    let shadow = egui::Shadow { offset: [0, 14], blur: 36, spread: 0, color: egui::Color32::from_black_alpha(128) };
    let frame = egui::Frame::new()
        .fill(theme::SURF2)
        .stroke(Stroke::new(1.0, theme::LINE2))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(PAD_X as i8, PAD_Y as i8))
        .shadow(shadow);
    let screen = ctx.content_rect();
    let outer = vec2(
        (screen.width() - 2.0 * MARGIN).clamp(MIN_SIDE.0, MAX_SIDE.0),
        (screen.height() - 2.0 * MARGIN).clamp(MIN_SIDE.1, MAX_SIDE.1),
    );
    let inner = vec2(outer.x - 2.0 * PAD_X - 2.0, outer.y - 2.0 * PAD_Y - 2.0);
    let mut header = Header::None;
    let window = egui::Window::new("Help")
        .id(egui::Id::unique("help window"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_height(inner.y);
            ui.set_width(inner.x);
            header = title_row(ui, state.editing);
            ui.add_space(8.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if state.editing {
                    edit::view(ui, state, map);
                } else {
                    cards(ui, map);
                }
            });
        });
    if let Some(window) = window {
        let inside = window.response.rect;
        let outside = ctx.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !inside.contains(p) && !chip_rect.contains(p))
        });
        if outside || header == Header::Close {
            state.open = false;
            state.leave_edit();
        } else if header == Header::Edit {
            state.editing = true;
        } else if header == Header::Back {
            state.leave_edit();
        }
    }
}

/// What was clicked in the title row.
#[derive(Clone, Copy, PartialEq)]
enum Header {
    None,
    Close,
    Edit,
    Back,
}

/// The title, `Edit shortcuts` (or `Back` in the key list) and the close cross.
fn title_row(ui: &mut egui::Ui, editing: bool) -> Header {
    let mut clicked = Header::None;
    ui.horizontal(|ui| {
        let title = if editing { "Edit shortcuts" } else { "Help" };
        ui.label(RichText::new(title).font(theme::semibold(TITLE)).color(theme::TEXT));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            let response = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Close");
            if response.hovered() {
                ui.painter().rect_filled(rect, 6, theme::SURF3);
            }
            let c = rect.center();
            let color = if response.hovered() { theme::TEXT } else { theme::MUTED };
            let stroke = Stroke::new(1.6, color);
            ui.painter().line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], stroke);
            ui.painter().line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], stroke);
            if response.clicked() {
                clicked = Header::Close;
            }
            ui.add_space(4.0);
            let (text, tip, result) = if editing {
                ("Back", "Back to the help (Esc)", Header::Back)
            } else {
                ("Edit shortcuts", "Change the keys.", Header::Edit)
            };
            if text_button(ui, text).on_hover_text(tip).clicked() {
                clicked = result;
            }
        });
    });
    clicked
}

/// A small button with text only.
fn text_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let width = ui.painter().layout_no_wrap(text.to_owned(), theme::regular(12.04), theme::TEXT).size().x + 24.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let fill = if response.hovered() { theme::SURF3 } else { theme::SURF2 };
    ui.painter().rect(rect, 8.0, fill, Stroke::new(1.0, theme::LINE2), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, theme::regular(12.04), theme::TEXT);
    response
}

/// The five cards: two columns when wide, else one under the other.
fn cards(ui: &mut egui::Ui, map: &KeyMap) {
    ui.spacing_mut().item_spacing.y = GAP;
    if ui.available_width() >= WIDE {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.columns(2, |cols| {
            card(&mut cols[0], "Mouse", |ui| rows(ui, &text::mouse()));
            card(&mut cols[0], "Modes", |ui| notes(ui, &text::modes(map)));
            card(&mut cols[0], "Buttons", |ui| notes(ui, &buttons()));
            card(&mut cols[1], "Keyboard", |ui| keyboard(ui, map));
            card(&mut cols[1], "Tips", |ui| notes(ui, &tips()));
        });
    } else {
        card(ui, "Mouse", |ui| rows(ui, &text::mouse()));
        card(ui, "Keyboard", |ui| keyboard(ui, map));
        card(ui, "Modes", |ui| notes(ui, &text::modes(map)));
        card(ui, "Buttons", |ui| notes(ui, &buttons()));
        card(ui, "Tips", |ui| notes(ui, &tips()));
    }
}

fn tips() -> Vec<(String, String)> {
    text::TIPS.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

fn buttons() -> Vec<(String, String)> {
    text::BUTTONS.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

/// A card: heading, then the content, full width.
fn card(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width();
    egui::Frame::new()
        .fill(theme::SURF)
        .stroke(Stroke::new(1.0, theme::LINE))
        .corner_radius(10)
        .inner_margin(Margin::same(CARD_PAD as i8))
        .show(ui, |ui| {
            ui.set_width(width - 2.0 * CARD_PAD - 2.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(title.to_uppercase()).font(theme::semibold(HEAD)).extra_letter_spacing(1.0).color(theme::MUTED));
            content(ui);
        });
}

/// The keyboard rows and the note under them.
fn keyboard(ui: &mut egui::Ui, map: &KeyMap) {
    rows(ui, &text::keyboard(map));
    ui.add(egui::Label::new(RichText::new(text::KEY_NOTE).size(BODY - 1.5).color(theme::MUTED)).wrap());
}

/// Html `.keys`: short key lists right-aligned in one column, what they do beside it. A long list goes
/// above its text.
fn rows(ui: &mut egui::Ui, list: &[Row]) {
    let width = ui.available_width();
    let limit = width * KEY_SHARE;
    let key_w = list.iter().map(|r| keys_width(ui, &r.caps)).filter(|w| *w <= limit).fold(0.0, f32::max);
    for r in list {
        if keys_width(ui, &r.caps) <= limit {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(vec2(key_w, 0.0), Layout::right_to_left(Align::Center), |ui| {
                    ui.set_width(key_w);
                    caps(ui, &r.caps, true);
                });
                ui.add_space(KEY_GAP);
                ui.allocate_ui(vec2((width - key_w - KEY_GAP).max(40.0), 0.0), |ui| what(ui, &r.what));
            });
        } else {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| caps(ui, &r.caps, false));
                what(ui, &r.what);
            });
        }
    }
}

/// What a row does.
fn what(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(BODY).color(theme::MUTED)).wrap());
}

/// Bold lead and the rest, as a bulleted list (html `.tips`).
fn notes(ui: &mut egui::Ui, list: &[(String, String)]) {
    for (lead, rest) in list {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(2.0);
            ui.label(RichText::new("\u{2022}").size(BODY).color(theme::MUTED));
            ui.add_space(8.0);
            let mut job = LayoutJob::default();
            job.append(lead, 0.0, TextFormat::simple(theme::semibold(BODY), theme::TEXT));
            job.append(&format!(" {rest}"), 0.0, TextFormat::simple(theme::regular(BODY), theme::MUTED));
            ui.add(egui::Label::new(job).wrap());
        });
    }
}

/// Width of one key cap with this text.
fn cap_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::monospace(KBD), theme::TEXT).size().x + CAP_EXTRA
}

/// Natural width of a key list (4 px gap).
fn keys_width(ui: &egui::Ui, list: &[Cap]) -> f32 {
    let widths: f32 = list
        .iter()
        .map(|c| match c {
            Cap::Sep(t) => ui.painter().layout_no_wrap((*t).to_owned(), theme::regular(BODY), theme::MUTED).size().x,
            Cap::Key(t) => cap_width(ui, t),
        })
        .sum();
    widths + 4.0 * list.len().saturating_sub(1) as f32
}

/// Draws the caps in order. `reversed`: the layout runs right to left, so the list goes backwards.
fn caps(ui: &mut egui::Ui, list: &[Cap], reversed: bool) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let one = |ui: &mut egui::Ui, c: &Cap| match c {
        Cap::Sep(t) => {
            ui.label(RichText::new(*t).size(BODY).color(theme::MUTED));
        }
        Cap::Key(t) => kbd(ui, t),
    };
    if reversed {
        for c in list.iter().rev() {
            one(ui, c);
        }
    } else {
        for c in list {
            one(ui, c);
        }
    }
}

/// One key cap: monospace, border 1 px with 2 px at the bottom (html `kbd`).
fn kbd(ui: &mut egui::Ui, text: &str) {
    let shown = egui::Frame::new()
        .fill(theme::SURF3)
        .stroke(Stroke::new(1.0, theme::LINE2))
        .corner_radius(6)
        .inner_margin(Margin { left: 7, right: 7, top: 3, bottom: 4 })
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().size(KBD).color(theme::TEXT));
        });
    let r = shown.response.rect;
    ui.painter().line_segment([r.left_bottom() + vec2(4.0, -0.5), r.right_bottom() + vec2(-4.0, -0.5)], Stroke::new(1.0, theme::LINE2));
}
