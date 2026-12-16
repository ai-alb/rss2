//! The canvas: draws the pieces and takes the mouse and keys (html 618-900).

use eframe::egui::{
    self, pos2, vec2, Color32, CursorIcon, Event, EventFilter, Key, MouseWheelUnit, PointerButton, Pos2, Rect, Response,
    Sense, Shape, Stroke,
};
use eframe::egui_wgpu;

use super::camera::View;
use super::gpu::{Draw, Frame};
use crate::model::sheet::Sheet;
use crate::ui::theme;

/// Longest side of the canvas preview, as the html's `ps`.
const PREVIEW: f32 = 2048.0;
/// Zoomed in this far the pixels are shown as they are, else smoothed (html: smoothing while below 2).
const SHARP_FROM: f64 = 2.0;
/// Wheel units: a Windows wheel notch is one line here, a Chromium notch is 100 px (html `normDelta`).
const LINE: f64 = 100.0;
const PAGE: f64 = 400.0;
/// Html wheel zoom: factor exp(-delta x rate), delta limited to 400.
const RATE: f64 = 0.0015;
const RATE_CTRL: f64 = 0.01;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The top piece wins.
    Normal,
    /// Pieces multiplied: ink of overlapping scans shows darker, doubled lines mean a mismatch.
    SeeThrough,
}

enum Drag {
    Pan,
    Piece { id: u32, moved: bool },
}

pub struct Canvas {
    pub view: View,
    pub mode: Mode,
    pub outlines: bool,
    /// Fit the sheet into the stage at the next frame.
    pub fit_wanted: bool,
    drag: Option<Drag>,
}

impl Canvas {
    pub fn new() -> Self {
        Self { view: View::default(), mode: Mode::SeeThrough, outlines: true, fit_wanted: false, drag: None }
    }

    /// Shows all visible pieces in the stage.
    pub fn fit(&mut self, sheet: &Sheet, stage: Rect, ppp: f64) {
        if let Some(b) = sheet.bounds() {
            self.view.fit(&b, f64::from(stage.width()), f64::from(stage.height()), ppp);
        }
    }

    /// Draws the sheet and handles input. `enabled` is false while a question is open.
    pub fn show(&mut self, ui: &mut egui::Ui, stage: Rect, sheet: &mut Sheet, enabled: bool) {
        let ppp = f64::from(ui.ctx().pixels_per_point());
        if self.fit_wanted {
            self.fit_wanted = false;
            self.fit(sheet, stage, ppp);
        }
        let response = ui.interact(stage, ui.make_persistent_id("canvas"), Sense::click_and_drag());
        if response.has_focus() {
            // the arrow keys move a piece, they must not move the focus away
            let filter = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        }
        if enabled {
            self.pointer(ui, &response, stage, sheet);
            self.wheel(ui, &response, stage, ppp);
            self.keys(ui, stage, sheet, ppp);
        }
        self.draw(ui, stage, sheet, ppp);
    }

    fn sheet_at(&self, stage: Rect, p: Pos2) -> (f64, f64) {
        self.view.to_sheet(f64::from(p.x - stage.min.x), f64::from(p.y - stage.min.y))
    }

    /// Html pointer handlers: drag a piece, pan on empty space, right / middle button or Space = pan.
    fn pointer(&mut self, ui: &egui::Ui, response: &Response, stage: Rect, sheet: &mut Sheet) {
        let space = ui.input(|i| i.key_down(Key::Space));
        // egui reports a drag only after a few pixels of movement: those pixels are taken up at once
        let mut from_press = None;
        if response.drag_started() {
            response.request_focus();
            let origin = ui.input(|i| i.pointer.press_origin());
            from_press = origin.and_then(|o| ui.input(|i| i.pointer.latest_pos()).map(|p| p - o));
            let primary = response.drag_started_by(PointerButton::Primary) && !space;
            let hit = match origin {
                Some(o) if primary => {
                    let (x, y) = self.sheet_at(stage, o);
                    sheet.hit(x, y)
                }
                _ => None,
            };
            self.drag = Some(match hit {
                Some(id) => {
                    sheet.sel = Some(id);
                    Drag::Piece { id, moved: false }
                }
                None => Drag::Pan,
            });
        } else if response.clicked_by(PointerButton::Primary) && !space {
            response.request_focus();
            if let Some(pos) = response.interact_pointer_pos() {
                let (x, y) = self.sheet_at(stage, pos);
                if let Some(id) = sheet.hit(x, y) {
                    sheet.sel = Some(id);
                }
            }
        }
        if response.dragged() {
            let delta = from_press.unwrap_or_else(|| response.drag_delta());
            let (dx, dy) = (f64::from(delta.x), f64::from(delta.y));
            match &mut self.drag {
                Some(Drag::Pan) => {
                    self.view.x += dx;
                    self.view.y += dy;
                }
                Some(Drag::Piece { id, moved }) => {
                    if dx != 0.0 || dy != 0.0 {
                        // the undo step is taken at the first move, so a plain click adds none
                        if !*moved {
                            sheet.remember("move piece");
                            *moved = true;
                        }
                        let s = self.view.s;
                        if let Some(p) = sheet.piece_mut(*id) {
                            p.x += dx / s;
                            p.y += dy / s;
                            p.warn = false;
                        }
                    }
                }
                None => {}
            }
        }
        if response.drag_stopped() || (self.drag.is_some() && !ui.input(|i| i.pointer.any_down())) {
            self.drag = None;
        }
        if self.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
    }

    /// Wheel zoom about the pointer (html 'wheel' handler).
    fn wheel(&mut self, ui: &egui::Ui, response: &Response, stage: Rect, ppp: f64) {
        let Some(pos) = response.hover_pos() else {
            return;
        };
        let factor = ui.input(|i| {
            let mut factor = 1.0_f64;
            for event in &i.events {
                if let Event::MouseWheel { unit, delta, modifiers, .. } = event {
                    let scale = match unit {
                        MouseWheelUnit::Point => 1.0,
                        MouseWheelUnit::Line => LINE,
                        MouseWheelUnit::Page => PAGE,
                    };
                    // egui: positive y = wheel up = zoom in; the html's deltaY is the other way round
                    let d = (f64::from(delta.y) * scale).clamp(-400.0, 400.0);
                    factor *= (d * if modifiers.ctrl { RATE_CTRL } else { RATE }).exp();
                }
            }
            factor
        });
        self.view.zoom_at(f64::from(pos.x - stage.min.x), f64::from(pos.y - stage.min.y), factor, ppp);
    }

    /// Html keys: arrows nudge, Q / E / A / D turn, [ ] pick a piece, F fits.
    fn keys(&mut self, ui: &egui::Ui, stage: Rect, sheet: &mut Sheet, ppp: f64) {
        // typing in a number field, or a mouse drag in progress (its undo step would be stale)
        if ui.ctx().text_edit_focused() || self.drag.is_some() {
            return;
        }
        let m = ui.input(|i| i.modifiers);
        // Ctrl+Z is the app's
        if m.command || m.ctrl {
            return;
        }
        let presses = |k: Key| ui.input(|i| i.num_presses(k));
        let net = |plus: Key, minus: Key| presses(plus) as f64 - presses(minus) as f64;
        let step = if m.shift {
            10.0
        } else if m.alt {
            0.2
        } else {
            1.0
        };
        let turn = if m.shift { 1.0 } else { 0.1 };
        if let Some(id) = sheet.sel {
            let (dx, dy) = (net(Key::ArrowRight, Key::ArrowLeft) * step, net(Key::ArrowDown, Key::ArrowUp) * step);
            if dx != 0.0 || dy != 0.0 {
                sheet.remember_once(id, "move", "move");
                if let Some(p) = sheet.piece_mut(id) {
                    p.x += dx;
                    p.y += dy;
                    p.warn = false;
                }
            }
            // Alt+Q / Alt+E are left free for the user's own hotkeys
            let r = if m.alt { 0.0 } else { net(Key::E, Key::Q) * turn + net(Key::D, Key::A) * 0.01 };
            if r != 0.0 {
                sheet.remember_once(id, "rotate", "rotate");
                if let Some(p) = sheet.piece_mut(id) {
                    p.rot += r;
                    p.warn = false;
                }
            }
        }
        for _ in 0..presses(Key::CloseBracket) {
            sheet.select_step(1);
        }
        for _ in 0..presses(Key::OpenBracket) {
            sheet.select_step(-1);
        }
        if presses(Key::F) > 0 {
            self.fit(sheet, stage, ppp);
        }
    }

    fn draw(&self, ui: &egui::Ui, stage: Rect, sheet: &Sheet, ppp: f64) {
        let painter = ui.painter_at(stage);
        let view = self.view;
        let at = |x: f64, y: f64| {
            let (sx, sy) = view.to_screen(x, y);
            pos2(stage.min.x + sx as f32, stage.min.y + sy as f32)
        };
        let multiply = self.mode == Mode::SeeThrough;
        if multiply {
            // the white sheet under the multiplied pieces
            if let Some(b) = sheet.bounds() {
                let white = Rect::from_two_pos(at(b.min_x, b.min_y), at(b.max_x, b.max_y)).intersect(stage);
                if white.is_positive() {
                    painter.rect_filled(white, 0.0, Color32::WHITE);
                }
            }
        }
        let phys = view.pixels(ppp);
        let mut draws = Vec::new();
        for p in sheet.pieces.iter().filter(|p| p.visible) {
            let Some(scan) = sheet.images.get(&p.id) else {
                continue;
            };
            let pts = p.corners().map(|(x, y)| at(x, y));
            // pieces fully off screen are not drawn
            if !Rect::from_points(&pts).intersects(stage) {
                continue;
            }
            let ndc = pts.map(|q| {
                [(q.x - stage.min.x) / stage.width() * 2.0 - 1.0, 1.0 - (q.y - stage.min.y) / stage.height() * 2.0]
            });
            let (w, h) = (p.w as f32, p.h as f32);
            let (l, t) = (p.crop.l as f32 / w, p.crop.t as f32 / h);
            let (r, b) = (1.0 - p.crop.r as f32 / w, 1.0 - p.crop.b as f32 / h);
            let uv = [[l, t], [r, t], [r, b], [l, b]];
            // the preview shows the same as the scan while the zoom is at or below its scale (html `ps`)
            let preview_scale = f64::from((PREVIEW / w.max(h)).min(1.0));
            draws.push(Draw {
                id: p.id,
                scan: scan.clone(),
                ndc,
                uv,
                want_full: preview_scale < 1.0 && phys > preview_scale,
                sharp: phys >= SHARP_FROM,
            });
        }
        let alive = sheet.pieces.iter().map(|p| p.id).collect();
        painter.add(egui_wgpu::Callback::new_paint_callback(stage, Frame { draws, alive, multiply }));
        if self.outlines {
            outlines(&painter, stage, sheet, at);
        }
    }
}

/// Outlines of all visible pieces, then their labels (html 'outlines' block).
fn outlines(painter: &egui::Painter, stage: Rect, sheet: &Sheet, at: impl Fn(f64, f64) -> Pos2) {
    let amber = Color32::from_rgba_unmultiplied(245, 158, 11, 191);
    for p in sheet.pieces.iter().filter(|p| p.visible) {
        let selected = Some(p.id) == sheet.sel;
        let stroke = if selected { Stroke::new(2.5, theme::ACCENT_TEXT) } else { Stroke::new(1.2, amber) };
        painter.add(Shape::closed_line(p.corners().iter().map(|&(x, y)| at(x, y)).collect(), stroke));
    }
    for p in sheet.pieces.iter().filter(|p| p.visible) {
        let c = at(p.x, p.y);
        // label is off screen
        if c.x < stage.min.x - 100.0 || c.y < stage.min.y - 20.0 || c.x > stage.max.x + 100.0 || c.y > stage.max.y + 20.0 {
            continue;
        }
        let name = format!("R{}C{}", p.row + 1, p.col + 1);
        let text = if p.warn { format!("\u{26a0} {name}") } else { name };
        let colour = if p.warn {
            Color32::from_rgb(0xf8, 0x71, 0x71)
        } else if Some(p.id) == sheet.sel {
            theme::ACCENT_TEXT
        } else {
            Color32::from_rgb(0xfb, 0xbf, 0x24)
        };
        let galley = painter.layout_no_wrap(text, theme::semibold(12.0), colour);
        let size = vec2(galley.size().x + 10.0, 18.0);
        let pill = Rect::from_center_size(c, size);
        painter.rect_filled(pill, 0.0, Color32::from_black_alpha(178));
        painter.galley(pill.center() - galley.size() / 2.0, galley, colour);
    }
}
