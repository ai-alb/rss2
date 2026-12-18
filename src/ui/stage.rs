//! The stage: the canvas with the view toolbar and zoom line on top. With no scans loaded it shows the drop card.

use eframe::egui::{self, pos2, vec2, Align2, CursorIcon, Pos2, Rect, Sense, Shape, Stroke};

use super::{busy, glyph, theme, toolbar};
use crate::model::sheet::Sheet;
use crate::export::plan::Settings;
use crate::keys::KeyMap;
use crate::view::canvas::{Canvas, Mode};

const CARD: egui::Vec2 = vec2(440.0, 200.0);
const RADIUS: f32 = 16.0;

/// What a click on the drop card asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CardPick {
    Files,
    Folder,
}

/// Shows the stage. `dropping`: files are dragged over the window, show the overlay (html `#drop`, 141, 1052-1066).
/// Returns what the drop card was clicked for (the card: scan files, the line under it: a folder), and true when the running job's Cancel was. `working`:
/// what that job is doing, shows the busy overlay. `enabled` is false while a question is open or a job runs.
/// `hidden`: the sidebar is not shown; the toolbar button flips it.
/// `settings` are the Export card's, the Final look follows them. `map` holds the keys, the Help window changes them.
pub fn show(ui: &mut egui::Ui, canvas: &mut Canvas, sheet: &mut Sheet, enabled: bool, settings: &Settings, dropping: bool, help: &mut super::help::State, working: Option<&str>, map: &mut KeyMap, hidden: &mut bool) -> (Option<CardPick>, bool) {
    let mut clicked = None;
    let mut stop = false;
    let frame = egui::Frame::new().fill(theme::STAGE);
    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        let area = ui.max_rect();
        let ppp = f64::from(ui.ctx().pixels_per_point());
        canvas.keep_centre(area);
        // the Help button is there with or without scans
        super::help::show(ui.ctx(), area, help, map);
        if sheet.pieces.is_empty() {
            canvas.fin.release();
            let card = Rect::from_center_size(area.center(), CARD.min(area.size() - vec2(40.0, 40.0)));
            // the folder line is made after the card, so it takes the clicks over its own rect
            let files = ui.interact(card, ui.make_persistent_id("drop card"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let link = folder_link(card);
            let folder = ui.interact(link, ui.make_persistent_id("drop card folder"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            drop_card(ui.painter(), card, link, folder.hovered());
            if folder.clicked() {
                clicked = Some(CardPick::Folder);
            } else if files.clicked() {
                clicked = Some(CardPick::Files);
            }
        } else {
            canvas.show(ui, area, sheet, enabled, settings, &*map);
        }
        let (w, h) = (f64::from(area.width()), f64::from(area.height()));
        let fit_tip = format!("Fit the whole layout in the window ({}).", crate::keys::label(map.get(crate::keys::Act::Fit)));
        let side_key = crate::keys::label(map.get(crate::keys::Act::Sidebar));
        let side_tip = format!("{} the sidebar ({side_key}).", if *hidden { "Show" } else { "Hide" });
        match toolbar::show(ui.ctx(), area, &mut canvas.mode, &mut canvas.outlines, working.is_some(), &fit_tip, (!*hidden, &side_tip)) {
            Some(toolbar::Tool::Sidebar) => *hidden = !*hidden,
            Some(toolbar::Tool::Fit) => canvas.fit(sheet, area, ppp),
            Some(toolbar::Tool::ZoomOut) => canvas.view.zoom_at(w / 2.0, h / 2.0, 0.8, ppp),
            Some(toolbar::Tool::ZoomIn) => canvas.view.zoom_at(w / 2.0, h / 2.0, 1.25, ppp),
            Some(toolbar::Tool::Actual) => canvas.view.actual(w / 2.0, h / 2.0, ppp),
            None => {}
        }
        toolbar::hud(&ui.painter_at(area), area, &hud_text(canvas, sheet, settings, ppp));
        if dropping {
            drop_overlay(ui.ctx(), area);
        }
        if let Some(text) = working {
            stop = busy::show(ui.ctx(), area, text);
        }
    });
    (clicked, stop)
}

/// Html `#hud`: the zoom and the size of the output canvas.
fn hud_text(canvas: &Canvas, sheet: &Sheet, settings: &crate::export::plan::Settings, ppp: f64) -> String {
    let digits = if canvas.view.pixels(ppp) < 0.1 { 1 } else { 0 };
    let mut text = format!("zoom {:.digits$} %", canvas.view.percent(ppp));
    if let Some(b) = sheet.canvas() {
        text.push_str(&format!(" \u{b7} canvas {} \u{d7} {} px", b.w().ceil(), b.h().ceil()));
    }
    if canvas.framing {
        text.push_str(" \u{b7} drag the edges to crop, Esc when done");
    }
    if let Some(degrees) = canvas.turned() {
        text.push_str(&format!(" \u{b7} turned {degrees:.2}\u{b0}"));
    } else if canvas.turning {
        text.push_str(" \u{b7} drag to turn, Esc when done");
    }
    if canvas.mode == Mode::Final {
        if canvas.cropping || canvas.framing {
            text.push_str(" \u{b7} final look is off while cropping");
        } else if canvas.fin.busy {
            text.push_str(" \u{b7} rendering final look\u{2026}");
        }
    }
    if canvas.mode == Mode::Blur {
        if canvas.cropping || canvas.framing {
            text.push_str(" \u{b7} blur check is off while cropping");
        } else if settings.butt {
            text.push_str(" \u{b7} blur check is not used in side by side mode");
        } else if !crate::export::blur::enabled(settings) {
            text.push_str(" \u{b7} blur check needs the Blend seam and \"Use the sharper scan in overlaps\" (Export, More)");
        } else if canvas.fin.busy {
            text.push_str(" \u{b7} checking blur\u{2026}");
        } else if canvas.fin.soft_tiles() == Some(0) {
            text.push_str(" \u{b7} no soft part found in the overlaps");
        } else {
            text.push_str(" \u{b7} red: soft scan still shown \u{b7} green: sharper copy used");
        }
    }
    text
}

/// Html `#drop`: dashed frame 10 px inside the stage, tinted fill, text in the middle.
fn drop_overlay(ctx: &egui::Context, area: Rect) {
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop overlay"));
    let painter = ctx.layer_painter(layer);
    let r = area.shrink(10.0);
    // html: 16 % accent over rgba(14, 17, 22, .7)
    painter.rect_filled(r, RADIUS, egui::Color32::from_rgba_unmultiplied(18, 30, 56, 191));
    let outline = rounded_outline(r.shrink(1.0), RADIUS - 1.0);
    painter.extend(Shape::dashed_line(&outline, Stroke::new(2.0, theme::ACCENT_TEXT), 6.0, 4.0));
    painter.text(r.center(), Align2::CENTER_CENTER, "Drop all scans here", theme::semibold(16.8), theme::TEXT);
}

/// The clickable line under the card text: add a folder instead of files.
fn folder_link(card: Rect) -> Rect {
    Rect::from_center_size(pos2(card.center().x, card.top() + 170.0), vec2(150.0, 24.0))
}

fn drop_card(painter: &egui::Painter, card: Rect, link: Rect, link_hot: bool) {
    painter.rect_filled(card, RADIUS, theme::SURF);
    let outline = rounded_outline(card.shrink(1.0), RADIUS - 1.0);
    painter.extend(Shape::dashed_line(&outline, Stroke::new(2.0, theme::LINE2), 6.0, 4.0));

    let x = card.center().x;
    let icon = Rect::from_center_size(pos2(x, card.top() + 72.0), vec2(44.0, 44.0));
    glyph::draw(painter, icon, glyph::Glyph::Upload, theme::ACCENT_TEXT);
    let line = |y: f32, text: &str, font, color| {
        painter.text(pos2(x, card.top() + y), Align2::CENTER_CENTER, text, font, color);
    };
    line(113.0, "Drop your scans here", theme::semibold(15.4), theme::TEXT);
    line(141.0, "or click to add scans · any order, any rotation", theme::regular(12.0), theme::MUTED);
    let colour = if link_hot { theme::TEXT } else { theme::ACCENT_TEXT };
    let text = painter.text(link.center(), Align2::CENTER_CENTER, "or add a folder", theme::regular(12.0), colour);
    painter.line_segment([pos2(text.left(), text.bottom() + 1.0), pos2(text.right(), text.bottom() + 1.0)], Stroke::new(1.0, colour));
}

/// Closed path round a rounded rectangle, for the dashed border.
pub(super) fn rounded_outline(r: Rect, radius: f32) -> Vec<Pos2> {
    const STEPS: u8 = 8;
    // corner centres clockwise from the top right, each with the angle its arc starts at
    let corners = [
        (pos2(r.right() - radius, r.top() + radius), -90.0_f32),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
        (pos2(r.left() + radius, r.top() + radius), 180.0),
    ];
    let mut path = Vec::new();
    for (centre, start) in corners {
        for i in 0..=STEPS {
            let a = (start + 90.0 * f32::from(i) / f32::from(STEPS)).to_radians();
            path.push(centre + radius * vec2(a.cos(), a.sin()));
        }
    }
    if let Some(&first) = path.first() {
        path.push(first);
    }
    path
}
