//! The grid map in the Scans card: one cell per grid position, with thumbnail and label.
//! Look follows html CSS `.cell` (lines 93-104) and `buildGrid` (584-600).

use std::collections::HashMap;

use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, Rect, Sense, Shape, Stroke, StrokeKind, Vec2};

use super::{stage, theme};
use crate::model::piece::Piece;
use crate::model::sheet::Sheet;

const GAP: f32 = 6.0;
const MAX_CELL: f32 = 90.0;
/// Cell height over width: html `aspect-ratio: 1 / 1.1`.
const ASPECT: f32 = 1.1;
const RADIUS: f32 = 8.0;
const LABEL_HEIGHT: f32 = 17.0;

pub struct GridMap {
    textures: HashMap<u32, egui::TextureHandle>,
    /// Where each cell was drawn, to find the one files are dropped on.
    cells: Vec<(Rect, (usize, usize))>,
}

/// What was clicked in the map.
pub enum Click {
    /// A loaded piece, by id.
    Piece(u32),
    /// The empty cell (row, column).
    Empty(usize, usize),
}

struct Look {
    has: bool,
    selected: bool,
    warn: bool,
    hidden: bool,
    hovered: bool,
    /// Files are being dragged over it.
    over: bool,
}

impl GridMap {
    pub fn new() -> Self {
        Self { textures: HashMap::new(), cells: Vec::new() }
    }

    pub fn forget_cells(&mut self) {
        self.cells.clear();
    }

    /// The cell (row, column) at a window position.
    pub fn cell_at(&self, pos: egui::Pos2) -> Option<(usize, usize)> {
        self.cells.iter().find(|(rect, _)| rect.contains(pos)).map(|&(_, cell)| cell)
    }

    /// Draws the map. Returns the cell that was clicked. `drag` is where files are being dragged.
    pub fn show(&mut self, ui: &mut egui::Ui, sheet: &Sheet, drag: Option<egui::Pos2>) -> Option<Click> {
        self.textures.retain(|id, _| sheet.images.contains_key(id));
        let rows = sheet.rows.max(1);
        let cols = sheet.cols.max(1);
        let gaps = GAP * (cols - 1) as f32;
        let width = ((ui.available_width() - gaps) / cols as f32).clamp(24.0, MAX_CELL);
        let cell = vec2(width, width * ASPECT);
        let total = vec2(cols as f32 * width + gaps, rows as f32 * cell.y + GAP * (rows - 1) as f32);
        let (area, _) = ui.allocate_exact_size(total, Sense::hover());
        let ctx = ui.ctx().clone();
        let mut picked = None;
        for r in 0..rows {
            for c in 0..cols {
                let rect = Rect::from_min_size(area.min + vec2(c as f32 * (width + GAP), r as f32 * (cell.y + GAP)), cell);
                let piece = sheet.pieces.iter().find(|p| p.row == r && p.col == c);
                let response = ui.interact(rect, ui.make_persistent_id(("cell", r, c)), Sense::click());
                let seen = rect.intersect(ui.clip_rect());
                if seen.is_positive() {
                    self.cells.push((seen, (r, c)));
                }
                let (clicked, hovered) = (response.clicked(), response.hovered());
                let name = format!("R{}C{}", r + 1, c + 1);
                let thumb = piece.and_then(|p| {
                    if !self.textures.contains_key(&p.id) {
                        let t = &sheet.images.get(&p.id)?.thumb;
                        let image = egui::ColorImage::from_rgba_unmultiplied([t.w as usize, t.h as usize], &t.rgba);
                        let handle = ctx.load_texture(format!("thumb {}", p.id), image, egui::TextureOptions::LINEAR);
                        self.textures.insert(p.id, handle);
                    }
                    let handle = self.textures.get(&p.id)?;
                    Some((handle.id(), handle.resolution_vec2(), p))
                });
                let look = Look {
                    has: piece.is_some(),
                    selected: piece.is_some_and(|p| Some(p.id) == sheet.sel),
                    warn: piece.is_some_and(|p| p.warn),
                    hidden: piece.is_some_and(|p| !p.visible),
                    hovered,
                    over: drag.is_some_and(|d| seen.contains(d)),
                };
                let label = if look.warn { format!("\u{26a0} {name}") } else { name.clone() };
                paint_cell(ui, rect, label, thumb, &look);
                let title = piece.map_or_else(|| format!("Empty cell {name} \u{b7} click or drop an image to add"), |p| p.name.clone());
                let _ = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(title);
                if clicked {
                    picked = Some(piece.map_or(Click::Empty(r, c), |p| Click::Piece(p.id)));
                }
            }
        }
        picked
    }
}

fn paint_cell(ui: &egui::Ui, rect: Rect, label: String, thumb: Option<(egui::TextureId, egui::Vec2, &Piece)>, look: &Look) {
    let painter = ui.painter();
    // an empty cell is drawn at 75 % opacity until the pointer is over it
    let opacity = if look.has || look.hovered || look.over { 1.0 } else { 0.75 };
    let fill = if look.over {
        theme::mix(theme::ACCENT, theme::SURF, 0.16)
    } else if look.hovered {
        theme::SURF3
    } else {
        theme::SURF2
    };
    painter.rect_filled(rect, RADIUS, theme::fade(fill, opacity));
    let marked = look.selected || look.warn;
    let border = if marked { 2.0 } else { 1.0 };

    if let Some((id, size, piece)) = thumb {
        paint_thumb(painter, rect.shrink(border), id, size, piece, look.hidden);
    }

    if marked {
        let colour = if look.warn && !look.over { theme::WARN } else { theme::ACCENT_TEXT };
        painter.rect_stroke(rect, RADIUS, Stroke::new(2.0, colour), StrokeKind::Inside);
        if look.selected {
            // html: box-shadow 0 0 0 1px
            painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, theme::ACCENT_TEXT), StrokeKind::Outside);
        }
    } else if look.has {
        let colour = if look.over { theme::ACCENT_TEXT } else { theme::LINE2 };
        painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, colour), StrokeKind::Inside);
    } else {
        let colour = if look.hovered || look.over { theme::ACCENT_TEXT } else { theme::fade(theme::LINE2, opacity) };
        let outline = stage::rounded_outline(rect.shrink(0.5), RADIUS);
        painter.extend(Shape::dashed_line(&outline, Stroke::new(1.0, colour), 3.0, 3.0));
    }

    // label pill: top left, 3 px inside the border
    let (text, fill, line) = if look.warn {
        (Color32::from_rgb(0x20, 0x14, 0x00), theme::WARN, theme::WARN)
    } else {
        (theme::TEXT, Color32::from_rgba_unmultiplied(14, 17, 22, 209), theme::LINE2)
    };
    let galley = painter.layout_no_wrap(label, theme::semibold(10.0), text);
    let pill = Rect::from_min_size(rect.min + vec2(3.0 + border, 3.0 + border), vec2(galley.rect.width() + 14.0, LABEL_HEIGHT));
    painter.rect(pill, LABEL_HEIGHT / 2.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    painter.galley(pill.min + vec2(7.0, (LABEL_HEIGHT - galley.rect.height()) / 2.0), galley, text);
}

/// The cropped piece, turned as it lies on the sheet, on white, fitted into `inner` (html `afThumb`).
fn paint_thumb(painter: &egui::Painter, inner: Rect, id: egui::TextureId, size: Vec2, piece: &Piece, hidden: bool) {
    let (w, h) = (piece.w as f32, piece.h as f32);
    let (cw, ch) = piece.cropped();
    // the cropped part and the box round it once turned, both in thumbnail pixels
    let part = vec2(size.x * cw as f32 / w, size.y * ch as f32 / h);
    let (s, c) = (piece.rot.to_radians() as f32).sin_cos();
    let boxed = vec2(part.x * c.abs() + part.y * s.abs(), part.x * s.abs() + part.y * c.abs());
    if boxed.x <= 0.0 || boxed.y <= 0.0 {
        return;
    }
    let scale = (inner.width() / boxed.x).min(inner.height() / boxed.y);
    let alpha: f32 = if hidden { 0.25 } else { 0.92 };
    let tint = Color32::from_white_alpha((alpha * 255.0).round() as u8);
    painter.rect_filled(Rect::from_center_size(inner.center(), boxed * scale), 0.0, tint);

    let (l, t) = (piece.crop.l as f32 / w, piece.crop.t as f32 / h);
    let (r, b) = (1.0 - piece.crop.r as f32 / w, 1.0 - piece.crop.b as f32 / h);
    let half = part * scale / 2.0;
    let corners = [(-1.0, -1.0, l, t), (1.0, -1.0, r, t), (1.0, 1.0, r, b), (-1.0, 1.0, l, b)];
    let mut mesh = Mesh::with_texture(id);
    for (sx, sy, u, v) in corners {
        let (x, y) = (sx * half.x, sy * half.y);
        let pos = inner.center() + vec2(c * x - s * y, s * x + c * y);
        mesh.vertices.push(Vertex { pos, uv: pos2(u, v), color: tint });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}
