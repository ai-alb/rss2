//! The Help window (html header menu 163-199, CSS 143-157) and the button that opens it. The html header
//! is gone, so the button sits at the top right of the stage. Esc or a click outside closes the window.

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, vec2, Align, Align2, Layout, Margin, Rect, RichText, Stroke};

use super::{theme, toolbar};

/// Html `.pop` width 460 px, border box (CSS 148).
const WIDTH: f32 = 460.0;
/// Html `.pop` side padding 18 px.
const PAD_X: f32 = 18.0;
/// Body text, html .86 rem of 14 px.
const BODY: f32 = 12.04;
/// Key caps, html `kbd` .75 rem.
const KBD: f32 = 10.5;
/// Html `.keys` column gap.
const KEY_GAP: f32 = 14.0;
/// Key cap padding 7 x 2 plus border 1 x 2 (`kbd` CSS 154).
const CAP_EXTRA: f32 = 16.0;

/// Keys (a lone `+` or `/` is plain text) and what they do.
const KEYS: &[(&[&str], &str)] = &[
    (&["Drag"], "move the piece"),
    (&["Wheel", "/", "Pinch"], "zoom"),
    (&["Space", "+", "Drag", "/", "Middle", "+", "Drag"], "pan the canvas"),
    (&["Arrow keys"], "nudge 1 px (Shift 10, Alt 0.2)"),
    (&["Q", "E"], "rotate 0.1\u{b0} (Shift 1\u{b0})"),
    (&["A", "D"], "fine rotate 0.01\u{b0}"),
    (&["[", "]"], "previous / next piece"),
    (&["Ctrl", "+", "Z"], "undo last change"),
    (&["Ctrl", "+", "Y", "/", "Ctrl", "+", "Shift", "+", "Z"], "redo"),
    (&["Esc"], "leave crop mode \u{b7} cancel a running job \u{b7} close this window"),
    (
        &["Alt", "+", "Wheel"],
        "over a dropdown: cycle its options; over a number field: change the value (Shift = 10\u{d7}); crop fields step faster the faster you scroll. A plain wheel scrolls the sidebar.",
    ),
    (&["F"], "fit to window"),
    (&["C"], "crop with the mouse"),
];

/// Bold word and the rest of the tip.
const TIPS: &[(&str, &str)] = &[
    ("Scan:", "same DPI for every piece, at least 1 to 2 cm overlap."),
    ("Start:", "press \"Auto-Fix All & Align\", then check the status."),
    ("Check:", "See-through display. Doubled lines = mismatch."),
    ("Grids:", "piece one square off? Drag it close, then \"Align selected\"."),
    ("Files:", "PNG or JPEG."),
];

/// Shows the Help button at the top right of `stage` and, while `open`, the window under it.
pub fn show(ctx: &egui::Context, stage: Rect, open: &mut bool) {
    let chip = egui::Area::new(egui::Id::unique("help button"))
        .order(egui::Order::Foreground)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(stage.right_top() + vec2(-12.0, 12.0))
        .show(ctx, |ui| {
            toolbar::bar_frame()
                .show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 32.0;
                    toolbar::button(ui, None, "Help", *open, "Keyboard shortcuts and tips.")
                })
                .inner
        });
    let chip_rect = chip.response.rect;
    if chip.inner {
        *open = !*open;
    }
    if !*open {
        return;
    }
    let shadow = egui::Shadow { offset: [0, 14], blur: 36, spread: 0, color: egui::Color32::from_black_alpha(128) };
    let frame = egui::Frame::new()
        .fill(theme::SURF2)
        .stroke(Stroke::new(1.0, theme::LINE2))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(18, 16))
        .shadow(shadow);
    let room = (ctx.content_rect().height() * 0.78).min(640.0).max(160.0);
    let window = egui::Window::new("Help")
        .id(egui::Id::unique("help window"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(Align2::RIGHT_TOP, vec2(-12.0, 56.0))
        .frame(frame)
        .show(ctx, |ui| {
            let inner = WIDTH - 2.0 * PAD_X - 2.0;
            ui.set_width(inner);
            egui::ScrollArea::vertical().max_height(room - 32.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                heading(ui, "Keyboard & mouse");
                ui.add_space(2.0);
                let key_w = KEYS.iter().map(|(keys, _)| keys_width(ui, keys)).fold(0.0, f32::max);
                for (keys, what) in KEYS {
                    row(ui, keys, what, key_w, inner);
                }
                ui.add_space(10.0);
                heading(ui, "Tips for a good result");
                ui.add_space(2.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                for (lead, rest) in TIPS {
                    tip(ui, lead, rest);
                }
            });
        });
    if let Some(window) = window {
        let inside = window.response.rect;
        let outside = ctx.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !inside.contains(p) && !chip_rect.contains(p))
        });
        if outside {
            *open = false;
        }
    }
}

/// Html `.hp-sec`: 9.8 px, weight 700, letter spacing .08 em, upper case.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).font(theme::semibold(9.8)).extra_letter_spacing(0.78).color(theme::MUTED));
}

/// Width of one key cap with this text.
fn cap_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::monospace(KBD), theme::TEXT).size().x + CAP_EXTRA
}

/// Natural width of a key list (html `dt`: no wrap, 4 px gap).
fn keys_width(ui: &egui::Ui, keys: &[&str]) -> f32 {
    let widths: f32 = keys
        .iter()
        .map(|k| {
            if matches!(*k, "+" | "/") {
                ui.painter().layout_no_wrap((*k).to_owned(), theme::regular(BODY), theme::MUTED).size().x
            } else {
                cap_width(ui, k)
            }
        })
        .sum();
    widths + 4.0 * keys.len().saturating_sub(1) as f32
}

/// Html `.keys` row: keys right-aligned in a column as wide as the widest row, what they do beside it.
fn row(ui: &mut egui::Ui, keys: &[&str], what: &str, key_w: f32, inner: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(vec2(key_w, 0.0), Layout::right_to_left(Align::Center), |ui| {
            ui.set_width(key_w);
            ui.spacing_mut().item_spacing.x = 4.0;
            for key in keys.iter().rev() {
                if matches!(*key, "+" | "/") {
                    ui.label(RichText::new(*key).size(BODY).color(theme::MUTED));
                } else {
                    kbd(ui, key);
                }
            }
        });
        ui.add_space(KEY_GAP);
        ui.allocate_ui(vec2((inner - key_w - KEY_GAP).max(40.0), 0.0), |ui| {
            ui.add(egui::Label::new(RichText::new(what).size(BODY).color(theme::MUTED)).wrap());
        });
    });
}

/// Html `.tips` item: disc, bold lead in the text colour, rest muted.
fn tip(ui: &mut egui::Ui, lead: &str, rest: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(6.0);
        ui.label(RichText::new("\u{2022}").size(BODY).color(theme::MUTED));
        ui.add_space(8.0);
        let mut job = LayoutJob::default();
        job.append(lead, 0.0, TextFormat::simple(theme::semibold(BODY), theme::TEXT));
        job.append(&format!(" {rest}"), 0.0, TextFormat::simple(theme::regular(BODY), theme::MUTED));
        ui.add(egui::Label::new(job).wrap());
    });
}

/// One key cap: 600 weight monospace, border 1 px with 2 px at the bottom (html `kbd`).
fn kbd(ui: &mut egui::Ui, text: &str) {
    let shown = egui::Frame::new()
        .fill(theme::SURF3)
        .stroke(Stroke::new(1.0, theme::LINE2))
        .corner_radius(6)
        .inner_margin(Margin { left: 7, right: 7, top: 4, bottom: 5 })
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().size(KBD).color(theme::TEXT));
        });
    let r = shown.response.rect;
    ui.painter().line_segment([r.left_bottom() + vec2(4.0, -0.5), r.right_bottom() + vec2(-4.0, -0.5)], Stroke::new(1.0, theme::LINE2));
}
