//! The canvas's mouse and keys (html 790-900).

use eframe::egui::{self, CursorIcon, Event, Key, MouseWheelUnit, PointerButton, Pos2, Rect, Response};

use super::{Canvas, Drag};
use crate::keys::{Act, KeyMap};
use crate::model::sheet::Sheet;
use crate::view::crop::{self, Edges};
use crate::view::frame_edit::{self, Grip};
use crate::view::turn::Turn;

/// Wheel units: a Windows wheel notch is one line here, a Chromium notch is 100 px (html `normDelta`).
const LINE: f64 = 100.0;
const PAGE: f64 = 400.0;
/// Html wheel zoom: factor exp(-delta x rate), delta limited to 400.
const RATE: f64 = 0.0015;
const RATE_CTRL: f64 = 0.01;

impl Canvas {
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

    /// Html pointer handlers: drag a piece, pan on empty space, right / middle button or Space = pan.
    pub(super) fn pointer(&mut self, ui: &egui::Ui, response: &Response, stage: Rect, sheet: &mut Sheet, map: &KeyMap, butt: bool) {
        let space = ui.input(|i| i.key_down(map.get(Act::Pan)));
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
                Some(o) if primary && edges.is_none() && !self.framing && !self.turning => {
                    let (x, y) = self.sheet_at(stage, o);
                    sheet.hit(x, y)
                }
                _ => None,
            };
            let turn = origin.filter(|_| primary && self.turning).and_then(|o| {
                let (x, y) = self.sheet_at(stage, o);
                Turn::new(sheet, x, y, self.view.s)
            });
            self.drag = Some(match (grip, edges, hit) {
                (Some(grip), _, _) => Drag::Frame { grip, moved: false },
                (None, Some((id, edges)), _) => Drag::Crop { id, edges, moved: false },
                (None, None, Some(id)) => {
                    sheet.sel = Some(id);
                    Drag::Piece { id, moved: false }
                }
                (None, None, None) => turn.map_or(Drag::Pan, |turn| Drag::Turn { turn, moved: false }),
            });
        } else if response.clicked_by(PointerButton::Primary) && !space && !self.framing && !self.turning {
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
                        // side by side (design D68): the other half of a continuation pair goes with it
                        let mate = if butt { crate::model::unit::partner(&sheet.pieces, *id).map(|at| sheet.pieces[at].id) } else { None };
                        for moved_id in std::iter::once(*id).chain(mate) {
                            if let Some(p) = sheet.piece_mut(moved_id) {
                                p.x += dx / s;
                                p.y += dy / s;
                                p.warn = false;
                            }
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
                Some(Drag::Turn { turn, moved }) => {
                    if let Some((x, y)) = pointer {
                        if turn.step(x, y, self.view.s).is_some() {
                            // one undo step per drag, taken at the first change
                            if !*moved {
                                sheet.remember("turn image");
                                *moved = true;
                            }
                            turn.apply(sheet);
                        }
                    }
                }
                None => {}
            }
        }
        if response.drag_stopped() || (self.drag.is_some() && !ui.input(|i| i.pointer.any_down())) {
            // side by side (design D61): a dragged piece attaches to the grid
            if let Some(Drag::Piece { id, moved: true }) = &self.drag {
                if butt {
                    sheet.snap_to_cell(*id);
                }
            }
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
    pub(super) fn wheel(&mut self, ui: &egui::Ui, response: &Response, stage: Rect, ppp: f64) {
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

    /// Html keys: arrows nudge, Q / E / A / D turn, [ ] pick a piece, C crops, Esc ends cropping, F fits (the
    /// letters are the defaults, `map` holds the real ones).
    pub(super) fn keys(&mut self, ui: &egui::Ui, stage: Rect, sheet: &mut Sheet, ppp: f64, map: &KeyMap, butt: bool) {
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
        if self.turning && ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter)) {
            self.set_turning(false);
        }
        // a mouse drag in progress: its undo step would be stale
        if self.drag.is_some() {
            return;
        }
        // no piece is moved or turned by a stray key while the whole image is cropped or turned
        if self.framing || self.turning {
            if ui.input(|i| i.key_pressed(map.get(Act::Fit))) {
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
            let (dx, dy) = (net(map.get(Act::Right), map.get(Act::Left)) * step, net(map.get(Act::Down), map.get(Act::Up)) * step);
            // side by side (design D61): the pieces attach to the grid, no nudge
            if !butt && (dx != 0.0 || dy != 0.0) {
                sheet.remember_once(id, "move", "move");
                if let Some(p) = sheet.piece_mut(id) {
                    p.x += dx;
                    p.y += dy;
                    p.warn = false;
                }
            }
            // Alt+Q / Alt+E are left free for the user's own hotkeys
            let r = if m.alt { 0.0 } else { net(map.get(Act::TurnRight), map.get(Act::TurnLeft)) * turn + net(map.get(Act::FineRight), map.get(Act::FineLeft)) * 0.01 };
            if r != 0.0 {
                sheet.remember_once(id, "rotate", "rotate");
                if let Some(p) = sheet.piece_mut(id) {
                    p.rot += r;
                    p.warn = false;
                }
            }
        }
        for _ in 0..presses(map.get(Act::Next)) {
            sheet.select_step(1);
        }
        for _ in 0..presses(map.get(Act::Prev)) {
            sheet.select_step(-1);
        }
        // once per press: a held key must not flicker the mode
        let crop_key = map.get(Act::Crop);
        let c_pressed = ui.input(|i| {
            i.events.iter().any(|e| matches!(e, Event::Key { key, pressed: true, repeat: false, .. } if *key == crop_key))
        });
        if c_pressed {
            self.set_cropping(!self.cropping);
        }
        if presses(map.get(Act::Fit)) > 0 {
            self.fit(sheet, stage, ppp);
        }
    }
}
