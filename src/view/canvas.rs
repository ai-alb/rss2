//! The canvas: draws the pieces and takes the mouse and keys (html 618-900).

use eframe::egui::{
    self, pos2, vec2, Color32, CursorIcon, Event, EventFilter, Key, MouseWheelUnit, PointerButton, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind,
};
use eframe::egui_wgpu;

use super::camera::View;
use super::crop::{self, Edges};
use super::fin::Fin;
use super::frame_edit::{self, Grip};
use super::gpu::{Draw, Frame};
use crate::export::plan::Settings;
use crate::model::piece::Piece;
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
    /// The export's look (blend, levelling, grey or clean palette) drawn over the pieces, html `final`.
    Final,
}

enum Drag {
    Pan,
    Piece { id: u32, moved: bool },
    Crop { id: u32, edges: Edges, moved: bool },
    Frame { grip: Grip, moved: bool },
}

pub struct Canvas {
    pub view: View,
    pub mode: Mode,
    pub outlines: bool,
    /// Fit the sheet into the stage at the next frame.
    pub fit_wanted: bool,
    /// Crop with the mouse: the selected piece shows its whole image and its crop edges can be dragged.
    pub cropping: bool,
    /// Crop the whole image with the mouse: the edges of the output canvas can be dragged.
    pub framing: bool,
    /// Level and plumb lines over the stage.
    pub grid: bool,
    drag: Option<Drag>,
    /// The Final look: its render and picture.
    pub fin: Fin,
}

impl Canvas {
    pub fn new() -> Self {
        Self { view: View::default(), mode: Mode::SeeThrough, outlines: true, fit_wanted: false, cropping: false, framing: false, grid: false, drag: None, fin: Fin::new() }
    }

    /// True while the mouse holds something on the canvas.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Ends or starts cropping with the mouse. What a drag cropped so far stays.
    pub fn set_cropping(&mut self, on: bool) {
        self.cropping = on;
        self.framing &= !on;
        if !on && matches!(self.drag, Some(Drag::Crop { .. })) {
            self.drag = None;
        }
    }

    /// Ends or starts cropping the whole image with the mouse. The two kinds of cropping exclude each other.
    pub fn set_framing(&mut self, on: bool) {
        if on {
            self.set_cropping(false);
        } else if matches!(self.drag, Some(Drag::Frame { .. })) {
            self.drag = None;
        }
        self.framing = on;
    }

    /// Ends both kinds of cropping.
    pub fn end_modes(&mut self) {
        self.set_cropping(false);
        self.set_framing(false);
    }

    /// The canvas edges under a stage position, while cropping the whole image.
    fn grip_at(&self, stage: Rect, sheet: &Sheet, pos: Pos2) -> Option<Grip> {
        if !self.framing {
            return None;
        }
        frame_edit::hit(frame_edit::on_screen(&sheet.canvas()?, self.view, stage), pos)
    }

    /// The crop edges of the selected piece under a stage position, while cropping.
    fn crop_edges(&self, stage: Rect, sheet: &Sheet, pos: Pos2) -> Option<(u32, Edges)> {
        if !self.cropping {
            return None;
        }
        let p = sheet.selected()?;
        let (x, y) = self.sheet_at(stage, pos);
        crop::hit(p, x, y, crop::REACH / self.view.s).map(|edges| (p.id, edges))
    }

    /// Shows all visible pieces in the stage.
    pub fn fit(&mut self, sheet: &Sheet, stage: Rect, ppp: f64) {
        if let Some(b) = sheet.shown() {
            self.view.fit(&b, f64::from(stage.width()), f64::from(stage.height()), ppp);
        }
    }

    /// Draws the sheet and handles input. `enabled` is false while a question is open. `settings` are the
    /// Export card's, the Final look follows them.
    pub fn show(&mut self, ui: &mut egui::Ui, stage: Rect, sheet: &mut Sheet, enabled: bool, settings: &Settings) {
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
        if self.mode != Mode::Final {
            // html 1045: leaving the mode frees the picture and stops the render
            self.fin.release();
        } else if !self.cropping && !self.framing && sheet.pieces.iter().any(|p| p.visible) {
            self.fin.step(ui.ctx(), stage, self.view, ppp, sheet, settings);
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
            let edges = origin.filter(|_| primary).and_then(|o| self.crop_edges(stage, sheet, o));
            let grip = origin.filter(|_| primary).and_then(|o| self.grip_at(stage, sheet, o));
            let hit = match origin {
                // while the whole image is cropped the pieces stay where they are
                Some(o) if primary && edges.is_none() && !self.framing => {
                    let (x, y) = self.sheet_at(stage, o);
                    sheet.hit(x, y)
                }
                _ => None,
            };
            self.drag = Some(match (grip, edges, hit) {
                (Some(grip), _, _) => Drag::Frame { grip, moved: false },
                (None, Some((id, edges)), _) => Drag::Crop { id, edges, moved: false },
                (None, None, Some(id)) => {
                    sheet.sel = Some(id);
                    Drag::Piece { id, moved: false }
                }
                (None, None, None) => Drag::Pan,
            });
        } else if response.clicked_by(PointerButton::Primary) && !space && !self.framing {
            response.request_focus();
            // a click on a crop edge changes nothing, not even the selection
            let pos = response.interact_pointer_pos().filter(|&o| self.crop_edges(stage, sheet, o).is_none());
            if let Some(pos) = pos {
                let (x, y) = self.sheet_at(stage, pos);
                if let Some(id) = sheet.hit(x, y) {
                    sheet.sel = Some(id);
                }
            }
        }
        if response.dragged() {
            let pointer = ui.input(|i| i.pointer.latest_pos()).map(|p| self.sheet_at(stage, p));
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
                Some(Drag::Crop { id, edges, moved }) => {
                    let old = sheet.pieces.iter().find(|p| p.id == *id).cloned();
                    if let (Some((x, y)), Some(old)) = (pointer, old) {
                        let mut next = old.clone();
                        edges.drag(&mut next, x, y);
                        if next.crop != old.crop {
                            // the undo step is taken at the first change, so a plain press adds none
                            if !*moved {
                                sheet.remember("crop");
                                *moved = true;
                            }
                            if let Some(p) = sheet.piece_mut(*id) {
                                *p = next;
                            }
                        }
                    }
                }
                Some(Drag::Frame { grip, moved }) => {
                    if let (Some((x, y)), Some(b)) = (pointer, sheet.bounds()) {
                        let next = grip.drag(sheet.frame, b, x, y);
                        if next != sheet.frame {
                            // one undo step per drag, taken at the first change
                            if !*moved {
                                sheet.remember("crop image");
                                *moved = true;
                            }
                            sheet.frame = next;
                        }
                    }
                }
                None => {}
            }
        }
        if response.drag_stopped() || (self.drag.is_some() && !ui.input(|i| i.pointer.any_down())) {
            self.drag = None;
        }
        let cursor = match &self.drag {
            Some(Drag::Crop { edges, .. }) => Some(edges.cursor()),
            Some(Drag::Frame { grip, .. }) => Some(grip.cursor()),
            Some(_) => Some(CursorIcon::Grabbing),
            None => response.hover_pos().map(|pos| {
                if let Some(grip) = self.grip_at(stage, sheet, pos) {
                    return grip.cursor();
                }
                self.crop_edges(stage, sheet, pos).map_or(CursorIcon::Grab, |(_, edges)| edges.cursor())
            }),
        };
        if let Some(cursor) = cursor {
            ui.ctx().set_cursor_icon(cursor);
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

    /// Html keys: arrows nudge, Q / E / A / D turn, [ ] pick a piece, C crops, Esc ends cropping, F fits.
    fn keys(&mut self, ui: &egui::Ui, stage: Rect, sheet: &mut Sheet, ppp: f64) {
        // typing in a number field
        if ui.ctx().text_edit_focused() {
            return;
        }
        // Esc works during a drag too
        if self.cropping && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.set_cropping(false);
        }
        if self.framing && ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter)) {
            self.set_framing(false);
        }
        // a mouse drag in progress: its undo step would be stale
        if self.drag.is_some() {
            return;
        }
        // no piece is moved or turned by a stray key while the whole image is cropped
        if self.framing {
            if ui.input(|i| i.key_pressed(Key::F)) {
                self.fit(sheet, stage, ppp);
            }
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
        // once per press: a held key must not flicker the mode
        let c_pressed = ui.input(|i| {
            i.events.iter().any(|e| matches!(e, Event::Key { key: Key::C, pressed: true, repeat: false, .. }))
        });
        if c_pressed {
            self.set_cropping(!self.cropping);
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
            // the white sheet under the multiplied pieces: the pieces and the canvas together
            if let Some(b) = sheet.shown() {
                let white = Rect::from_two_pos(at(b.min_x, b.min_y), at(b.max_x, b.max_y)).intersect(stage);
                if white.is_positive() {
                    painter.rect_filled(white, 0.0, Color32::WHITE);
                }
            }
        } else if !sheet.frame.is_empty() {
            // the canvas is white wherever no piece lies (design D16)
            if let Some(b) = sheet.canvas() {
                let paper = Rect::from_two_pos(at(b.min_x, b.min_y), at(b.max_x, b.max_y)).intersect(stage);
                if paper.is_positive() {
                    painter.rect_filled(paper, 0.0, Color32::WHITE);
                }
            }
        }
        let phys = view.pixels(ppp);
        let mut draws = Vec::new();
        // the piece being cropped shows its whole image, over all others
        let cropped = sheet.selected().filter(|p| self.cropping && p.visible);
        let rest = sheet.pieces.iter().filter(|p| p.visible && Some(p.id) != cropped.map(|c| c.id));
        for (p, whole) in rest.map(|p| (p, false)).chain(cropped.map(|p| (p, true))) {
            let Some(scan) = sheet.images.get(&p.id) else {
                continue;
            };
            let pts = shown_corners(p, whole).map(|(x, y)| at(x, y));
            // pieces fully off screen are not drawn
            if !Rect::from_points(&pts).intersects(stage) {
                continue;
            }
            let ndc = pts.map(|q| {
                [(q.x - stage.min.x) / stage.width() * 2.0 - 1.0, 1.0 - (q.y - stage.min.y) / stage.height() * 2.0]
            });
            let (w, h) = (p.w as f32, p.h as f32);
            let cut = if whole { Default::default() } else { p.crop };
            let (l, t) = (cut.l as f32 / w, cut.t as f32 / h);
            let (r, b) = (1.0 - cut.r as f32 / w, 1.0 - cut.b as f32 / h);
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
        // the export's look over the plain pieces, once it is ready (html 734-737); not while cropping
        if self.mode == Mode::Final && !self.cropping && !self.framing {
            if let Some((texture, [x, y, w, h])) = self.fin.ready() {
                let rect = Rect::from_two_pos(at(x, y), at(x + w, y + h));
                painter.image(texture, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
        }
        // the output canvas: what lies outside it is hidden, or only dimmed while its edges are dragged
        if (!sheet.frame.is_empty() || self.framing) && cropped.is_none() {
            if let Some(b) = sheet.canvas() {
                let edge = frame_edit::on_screen(&b, view, stage);
                frame_edit::outside(&painter, stage, edge, self.framing);
                if self.framing {
                    frame_edit::handles(&painter, edge);
                } else {
                    painter.rect_stroke(edge, 0.0, Stroke::new(1.5, theme::ACCENT_TEXT), StrokeKind::Outside);
                }
            }
        }
        if let Some(p) = cropped {
            crop::overlay(&painter, p, &at);
        }
        if self.outlines && !self.framing {
            outlines(&painter, stage, sheet, at);
        }
        if self.grid {
            frame_edit::gridlines(&painter, stage);
        }
    }
}

/// The corners of what is drawn of a piece: the whole image or the cropped part.
fn shown_corners(p: &Piece, whole: bool) -> [(f64, f64); 4] {
    if whole {
        p.image_corners()
    } else {
        p.corners()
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
