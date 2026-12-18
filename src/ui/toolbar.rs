//! The view toolbar floating over the canvas, and the zoom line under it. Look follows the html CSS
//! `.ftb` (lines 123-132) and `#hud` (122); markup lines 344-355.

use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, Painter, Rect, Sense, Stroke, StrokeKind};

use super::{glyph, theme};
use crate::view::canvas::Mode;

const HEIGHT: f32 = 32.0;
const ICON: f32 = 14.0;
const FONT: f32 = 13.12;

/// What the buttons ask for.
pub enum Tool {
    /// Show or hide the sidebar.
    Sidebar,
    Fit,
    ZoomOut,
    ZoomIn,
    Actual,
}

/// Shows the toolbar at the top left of the stage. Mode and outlines change in place. `locked`: a job
/// runs, nothing here takes input, Alt + wheel included.
pub fn show(ctx: &egui::Context, stage: Rect, mode: &mut Mode, outlines: &mut bool, locked: bool, fit_tip: &str, side: (bool, &str)) -> Option<Tool> {
    let mut tool = None;
    let frame = bar_frame();
    egui::Area::new(egui::Id::unique("view toolbar"))
        .order(egui::Order::Foreground)
        .fixed_pos(stage.min + vec2(12.0, 12.0))
        .show(ctx, |ui| {
            if locked {
                // the overlay dims it already
                ui.visuals_mut().disabled_alpha = 1.0;
                ui.disable();
            }
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.spacing_mut().interact_size.y = HEIGHT;
                    // lit while the sidebar is shown (same meaning as Outlines)
                    if button(ui, None, "Sidebar", side.0, side.1) {
                        tool = Some(Tool::Sidebar);
                    }
                    mode_select(ui, mode);
                    let tip = "Show or hide the piece outlines and labels.";
                    if button(ui, Some(glyph::Glyph::Outline), "Outlines", *outlines, tip) {
                        *outlines = !*outlines;
                    }
                    separator(ui);
                    if button(ui, Some(glyph::Glyph::Fit), "Fit", false, fit_tip) {
                        tool = Some(Tool::Fit);
                    }
                    if button(ui, None, "\u{2212}", false, "Zoom out") {
                        tool = Some(Tool::ZoomOut);
                    }
                    if button(ui, None, "+", false, "Zoom in") {
                        tool = Some(Tool::ZoomIn);
                    }
                    if button(ui, None, "100 %", false, "Zoom to 100 %: one image pixel per screen pixel.") {
                        tool = Some(Tool::Actual);
                    }
                });
            });
        });
    tool
}

/// The rounded floating bar the toolbar and the Help button sit in.
pub(super) fn bar_frame() -> egui::Frame {
    let shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(102) };
    egui::Frame::new()
        .fill(theme::mix(theme::SURF, theme::STAGE, 0.92))
        .stroke(Stroke::new(1.0, theme::LINE2))
        .corner_radius(12)
        .inner_margin(5)
        .shadow(shadow)
}

fn mode_select(ui: &mut egui::Ui, mode: &mut Mode) {
    let tip = "Display mode. Normal: top piece wins. See-through: pieces multiplied, best for checking alignment. Final look: live preview of the export. Blur check: soft parts of the overlaps in red, the sharper copy that replaces them in green. Alt + scroll to cycle.";
    ui.scope(|ui| {
        let radius = egui::CornerRadius::same(8);
        let widgets = &mut ui.style_mut().visuals.widgets;
        for w in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            w.weak_bg_fill = theme::SURF2;
            w.bg_fill = theme::SURF2;
            w.bg_stroke = Stroke::new(1.0, theme::LINE2);
            w.corner_radius = radius;
        }
        let label = match mode {
            Mode::Normal => "Normal (top wins)",
            Mode::SeeThrough => "See-through",
            Mode::Final => "Final look",
            Mode::Blur => "Blur check",
        };
        const MODES: [Mode; 4] = [Mode::Normal, Mode::SeeThrough, Mode::Final, Mode::Blur];
        let combo = egui::ComboBox::from_id_salt("display mode")
            .selected_text(egui::RichText::new(label).size(FONT))
            .width(118.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(mode, Mode::Normal, "Normal (top wins)");
                ui.selectable_value(mode, Mode::SeeThrough, "See-through");
                ui.selectable_value(mode, Mode::Final, "Final look");
                ui.selectable_value(mode, Mode::Blur, "Blur check");
            })
            .response
            .on_hover_text(tip);
        let at = MODES.iter().position(|m| *m == *mode).unwrap_or(0);
        if let Some(i) = super::wheel::cycle(ui, combo.rect, egui::Id::unique("display mode wheel"), at, MODES.len()) {
            *mode = MODES[i];
        }
    });
}

/// A button or chip: 32 px high, 10 px side padding, icon left of the text when given.
/// `on` = switched on (accent tint).
pub(super) fn button(ui: &mut egui::Ui, icon: Option<glyph::Glyph>, text: &str, on: bool, tip: &str) -> bool {
    const GAP: f32 = 7.0;
    let colour = if on { theme::ACCENT_TEXT } else { theme::TEXT };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::semibold(FONT), colour);
    let icon_width = if icon.is_some() { ICON + GAP } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + icon_width + 20.0, HEIGHT), Sense::click());
    let hovered = response.hovered();
    let fill = if on {
        theme::mix(theme::ACCENT, theme::SURF2, 0.22)
    } else if hovered {
        theme::SURF3
    } else {
        theme::SURF2
    };
    let line = if on { theme::mix(theme::ACCENT, theme::LINE2, 0.6) } else { theme::LINE2 };
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let mut x = rect.left() + 10.0;
    if let Some(icon) = icon {
        let at = Rect::from_center_size(pos2(x + ICON / 2.0, rect.center().y), vec2(ICON, ICON));
        glyph::draw(painter, at, icon, colour);
        x += icon_width;
    }
    painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, colour);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

fn separator(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::LINE2);
}

/// The zoom line at the bottom left of the stage.
pub fn hud(painter: &Painter, stage: Rect, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), theme::regular(11.84), theme::MUTED);
    // padding 3 x 9 plus the 1 px border
    let size = galley.size() + vec2(20.0, 8.0);
    let rect = Rect::from_min_size(pos2(stage.left() + 12.0, stage.bottom() - 10.0 - size.y), size);
    painter.rect(rect, 8.0, Color32::from_rgba_unmultiplied(14, 17, 22, 209), Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
    painter.galley(rect.min + vec2(10.0, 4.0), galley, theme::MUTED);
}
