//! The canvas: its state and modes (html 618-900). `input` takes the mouse and keys, `paint` draws.

use eframe::egui::{self, EventFilter, Pos2, Rect, Sense};

use super::camera::View;
use super::crop::Edges;
use super::fin::Fin;
use super::frame_edit::Grip;
use super::turn::Turn;
use crate::export::plan::Settings;
use crate::keys::KeyMap;
use crate::model::sheet::Sheet;

mod input;
mod paint;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The top piece wins.
    Normal,
    /// Pieces multiplied: ink of overlapping scans shows darker, doubled lines mean a mismatch.
    SeeThrough,
    /// The export's look (blend, levelling, grey or clean palette) drawn over the pieces, html `final`.
    Final,
    /// The Final look with the soft parts of the overlaps tinted red and the sharper copy green (design D52).
    Blur,
}

enum Drag {
    Pan,
    Piece { id: u32, moved: bool },
    Crop { id: u32, edges: Edges, moved: bool },
    Frame { grip: Grip, moved: bool },
    Turn { turn: Turn, moved: bool },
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
    /// Turn the whole image with the mouse.
    pub turning: bool,
    /// Level and plumb lines over the stage.
    pub grid: bool,
    drag: Option<Drag>,
    /// The size of the stage in the last frame, for `keep_centre`.
    size: Option<(f32, f32)>,
    /// The Final look: its render and picture.
    pub fin: Fin,
}

impl Canvas {
    pub fn new() -> Self {
        Self { view: View::default(), mode: Mode::SeeThrough, outlines: true, fit_wanted: false, cropping: false, framing: false, turning: false, grid: false, drag: None, size: None, fin: Fin::new() }
    }

    /// True while the mouse holds something on the canvas.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Ends or starts cropping with the mouse. What a drag cropped so far stays.
    pub fn set_cropping(&mut self, on: bool) {
        self.cropping = on;
        self.framing &= !on;
        if on {
            self.set_turning(false);
        }
        if !on && matches!(self.drag, Some(Drag::Crop { .. })) {
            self.drag = None;
        }
    }

    /// Ends or starts cropping the whole image with the mouse. The two kinds of cropping exclude each other.
    pub fn set_framing(&mut self, on: bool) {
        if on {
            self.set_cropping(false);
            self.set_turning(false);
        } else if matches!(self.drag, Some(Drag::Frame { .. })) {
            self.drag = None;
        }
        self.framing = on;
    }

    /// Starts or ends turning the whole image with the mouse. It excludes both kinds of cropping.
    pub fn set_turning(&mut self, on: bool) {
        if on {
            self.set_cropping(false);
            self.set_framing(false);
        } else if matches!(self.drag, Some(Drag::Turn { .. })) {
            self.drag = None;
        }
        self.turning = on;
    }

    /// Ends every mouse mode.
    pub fn end_modes(&mut self) {
        self.set_cropping(false);
        self.set_framing(false);
        self.set_turning(false);
    }

    /// Degrees of the turn being dragged.
    pub fn turned(&self) -> Option<f64> {
        match &self.drag {
            Some(Drag::Turn { turn, .. }) => Some(turn.total),
            _ => None,
        }
    }

    /// Call every frame with the stage. When the stage gets bigger or smaller (window maximised or restored,
    /// sidebar shown or hidden) the sheet point in the middle of the stage stays in the middle. The view
    /// counts from the top left of the stage, so without this a centred sheet would keep its distance from
    /// the left and top edge and land off centre.
    pub fn keep_centre(&mut self, stage: Rect) {
        let now = (stage.width(), stage.height());
        if let Some((w, h)) = self.size.replace(now) {
            self.view.x += f64::from(now.0 - w) / 2.0;
            self.view.y += f64::from(now.1 - h) / 2.0;
        }
    }

    /// Shows all visible pieces in the stage.
    pub fn fit(&mut self, sheet: &Sheet, stage: Rect, ppp: f64) {
        if let Some(b) = sheet.shown() {
            self.view.fit(&b, f64::from(stage.width()), f64::from(stage.height()), ppp);
        }
    }

    /// Draws the sheet and handles input. `enabled` is false while a question is open. `settings` are the
    /// Export card's, the Final look follows them. `map` holds the keys.
    pub fn show(&mut self, ui: &mut egui::Ui, stage: Rect, sheet: &mut Sheet, enabled: bool, settings: &Settings, map: &KeyMap) {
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
            self.pointer(ui, &response, stage, sheet, map, settings.butt);
            self.wheel(ui, &response, stage, ppp);
            self.keys(ui, stage, sheet, ppp, map, settings.butt);
        }
        if !matches!(self.mode, Mode::Final | Mode::Blur) {
            // html 1045: leaving the mode frees the picture and stops the render
            self.fin.release();
        } else if !self.cropping && !self.framing && sheet.pieces.iter().any(|p| p.visible) {
            self.fin.step(ui.ctx(), stage, self.view, ppp, sheet, settings, self.mode == Mode::Blur);
        }
        self.draw(ui, stage, sheet, ppp);
    }

    fn sheet_at(&self, stage: Rect, p: Pos2) -> (f64, f64) {
        self.view.to_sheet(f64::from(p.x - stage.min.x), f64::from(p.y - stage.min.y))
    }
}
