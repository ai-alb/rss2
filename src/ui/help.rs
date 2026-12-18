//! The Help window (html header menu 163-199, CSS 143-157, widened by design D42) and the button that opens it.
//! The html header is gone, so the button sits at the top right of the stage. The window is centred, at most
//! `MAX_SIDE` big, and scrolls. A quick start row on top (design D53), then the cards Mouse, Keyboard, Modes,
//! Colours, Tips; two columns when the window is wide.
//! Esc, the Help key or a click outside closes it. `Edit shortcuts` swaps the cards for the key list
//! (`help/edit.rs`). Text: `help/text.rs`.

mod edit;
mod text;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CursorIcon, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind};

use self::text::Row;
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
/// The key column is at most this share of the card; a longer key list wraps inside it.
const KEY_SHARE: f32 = 0.45;
/// Card width from which the three quick start boxes sit in a row.
const STEP_ROW: f32 = 480.0;
/// Height of a quick start box.
const STEP_H: f32 = 54.0;
/// Size of a colour sample chip.
const CHIP: (f32, f32) = (64.0, 22.0);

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

/// The quick start row, then the cards: two columns when wide, else one under the other.
fn cards(ui: &mut egui::Ui, map: &KeyMap) {
    ui.spacing_mut().item_spacing.y = GAP;
    card(ui, "Quick start", start);
    if ui.available_width() >= WIDE {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.columns(2, |cols| {
            card(&mut cols[0], "Mouse", |ui| rows(ui, &text::mouse()));
            card(&mut cols[0], "Colours", colours);
            card(&mut cols[0], "Tips", |ui| notes(ui, &tips()));
            card(&mut cols[1], "Keyboard", |ui| keyboard(ui, map));
            card(&mut cols[1], "Modes", |ui| notes(ui, &text::modes(map)));
        });
    } else {
        card(ui, "Mouse", |ui| rows(ui, &text::mouse()));
        card(ui, "Keyboard", |ui| keyboard(ui, map));
        card(ui, "Modes", |ui| notes(ui, &text::modes(map)));
        card(ui, "Colours", colours);
        card(ui, "Tips", |ui| notes(ui, &tips()));
    }
}

fn tips() -> Vec<(String, String)> {
    text::TIPS.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

/// The three steps of a job: three boxes in a row, one under the other on a narrow window.
/// The look of the real buttons: the first two tinted blue, `Download` solid blue.
fn start(ui: &mut egui::Ui) {
    const STEPS: [(&str, &str, &str, bool); 3] = [
        ("1", "Add scans", "click, or drop files", false),
        ("2", "Auto-Fix All & Align", "turn, place, align", false),
        ("3", "Download", "PNG, JPEG or PDF", true),
    ];
    let width = ui.available_width();
    if width >= STEP_ROW {
        let each = (width - 2.0 * GAP) / 3.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (n, title, sub, solid) in STEPS {
                step_box(ui, each, n, title, sub, solid);
            }
        });
    } else {
        for (n, title, sub, solid) in STEPS {
            step_box(ui, width, n, title, sub, solid);
        }
    }
}

/// One step: a number disc, the button name, a few words under it.
fn step_box(ui: &mut egui::Ui, width: f32, n: &str, title: &str, sub: &str, solid: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, STEP_H), Sense::hover());
    let (fill, line, head, tail, disc_text) = if solid {
        (theme::ACCENT, theme::ACCENT, Color32::WHITE, theme::mix(Color32::WHITE, theme::ACCENT, 0.75), theme::ACCENT)
    } else {
        (theme::mix(theme::ACCENT, theme::SURF2, 0.16), theme::mix(theme::ACCENT, theme::LINE2, 0.5), theme::ACCENT_TEXT, theme::MUTED, theme::SURF2)
    };
    let painter = ui.painter();
    painter.rect(rect, 10.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let disc = pos2(rect.left() + 24.0, rect.center().y);
    painter.circle_filled(disc, 12.0, head);
    painter.text(disc, Align2::CENTER_CENTER, n, theme::semibold(13.5), disc_text);
    painter.text(pos2(rect.left() + 46.0, rect.center().y - 9.0), Align2::LEFT_CENTER, title, theme::semibold(13.5), head);
    painter.text(pos2(rect.left() + 46.0, rect.center().y + 9.0), Align2::LEFT_CENTER, sub, theme::regular(12.0), tail);
}

/// What the button colours mean: a sample chip and one short line each.
fn colours(ui: &mut egui::Ui) {
    let blue = (theme::mix(theme::ACCENT, theme::SURF2, 0.16), theme::mix(theme::ACCENT, theme::LINE2, 0.5), theme::ACCENT_TEXT);
    let amber = (theme::mix(theme::WARN, theme::SURF2, 0.10), theme::mix(theme::WARN, theme::LINE2, 0.5), theme::WARN);
    let red = (theme::mix(theme::ERR, theme::SURF2, 0.10), theme::mix(theme::ERR, theme::LINE2, 0.45), theme::ERR);
    let list = [("Blue", blue, "the next step"), ("Amber", amber, "flips the whole layout"), ("Red", red, "removes or resets")];
    for (name, (fill, line, ink), what) in list {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (rect, _) = ui.allocate_exact_size(vec2(CHIP.0, CHIP.1), Sense::hover());
            ui.painter().rect(rect, 6.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, theme::semibold(12.04), ink);
            ui.add_space(KEY_GAP);
            ui.add(egui::Label::new(RichText::new(what).size(BODY).color(theme::MUTED)).wrap());
        });
    }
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

/// Html `.keys`: one key column, the same width for every row, left-aligned; what the row does beside it.
/// A long key list wraps inside its column.
fn rows(ui: &mut egui::Ui, list: &[Row]) {
    let width = ui.available_width();
    let limit = width * KEY_SHARE;
    let key_w = list.iter().map(|r| keys_width(ui, &r.caps)).fold(0.0, f32::max).min(limit);
    for r in list {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(vec2(key_w, 0.0), Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| {
                ui.set_width(key_w);
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for c in &r.caps {
                    kbd(ui, c);
                }
            });
            ui.add_space(KEY_GAP);
            ui.allocate_ui(vec2((width - key_w - KEY_GAP).max(40.0), 0.0), |ui| what(ui, &r.what));
        });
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
fn keys_width(ui: &egui::Ui, list: &[String]) -> f32 {
    let widths: f32 = list.iter().map(|t| cap_width(ui, t)).sum();
    widths + 4.0 * list.len().saturating_sub(1) as f32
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
