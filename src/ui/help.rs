//! The Help window (html header menu 163-199, CSS 143-157) and the button that opens it. The html header
//! is gone, so the button sits at the top right of the stage. Esc or a click outside closes the window.

use eframe::egui::{self, vec2, Align2, Margin, Rect, RichText, Stroke};

use super::{theme, toolbar};

const WIDTH: f32 = 470.0;
/// Width of the key column; long key lists wrap inside it.
const KEYS_W: f32 = 160.0;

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
    let room = (stage.height() - 96.0).max(160.0);
    let window = egui::Window::new("Help")
        .id(egui::Id::unique("help window"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(Align2::RIGHT_TOP, vec2(-12.0, 56.0))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH - 36.0);
            egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                heading(ui, "Keyboard & mouse");
                for (keys, what) in KEYS {
                    row(ui, keys, what);
                }
                ui.add_space(8.0);
                heading(ui, "Tips for a good result");
                for (lead, rest) in TIPS {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new(*lead).font(theme::semibold(13.0)).color(theme::TEXT));
                        ui.label(RichText::new(*rest).size(13.0).color(theme::MUTED));
                    });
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

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).font(theme::semibold(10.4)).color(theme::MUTED));
}

/// Keys on the left, what they do on the right.
fn row(ui: &mut egui::Ui, keys: &[&str], what: &str) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui(vec2(KEYS_W, 0.0), |ui| {
            ui.set_width(KEYS_W);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for key in keys {
                    if matches!(*key, "+" | "/") {
                        ui.label(RichText::new(*key).size(13.0).color(theme::MUTED));
                    } else {
                        kbd(ui, key);
                    }
                }
            });
        });
        ui.add(egui::Label::new(RichText::new(what).size(13.0).color(theme::MUTED)).wrap());
    });
}

/// One key cap.
fn kbd(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::SURF3)
        .stroke(Stroke::new(1.0, theme::LINE2))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(7, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().size(11.5).color(theme::TEXT));
        });
}
