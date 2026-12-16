//! The grid map in the Scans card: one cell per grid position, with thumbnail and label.
//! Look follows html CSS `.cell` (lines 93-104) and `buildGrid` (584-600).

use std::collections::HashMap;

use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, Rect, Sense, Shape, Stroke, StrokeKind};

use super::{stage, theme};
use crate::model::sheet::Sheet;

const GAP: f32 = 6.0;
const MAX_CELL: f32 = 90.0;
/// Cell height over width: html `aspect-ratio: 1 / 1.1`.
const ASPECT: f32 = 1.1;
const RADIUS: f32 = 8.0;
const LABEL_HEIGHT: f32 = 17.0;

pub struct GridMap {
    textures: HashMap<u32, egui::TextureHandle>,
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
}

impl GridMap {
    pub fn new() -> Self {
        Self { textures: HashMap::new() }
    }

    /// Draws the map. Returns the cell that was clicked.
    pub fn show(&mut self, ui: &mut egui::Ui, sheet: &Sheet) -> Option<Click> {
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
                    Some((handle.id(), handle.resolution_vec2()))
                });
                let look = Look {
                    has: piece.is_some(),
                    selected: piece.is_some_and(|p| Some(p.id) == sheet.sel),
                    warn: piece.is_some_and(|p| p.warn),
                    hidden: piece.is_some_and(|p| !p.visible),
                    hovered,
                };
                let label = if look.warn { format!("\u{26a0} {name}") } else { name.clone() };
                paint_cell(ui, rect, label, thumb, &look);
                let title = piece.map_or_else(|| format!("Empty cell {name} \u{b7} click to add an image"), |p| p.name.clone());
                let _ = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(title);
                if clicked {
                    picked = Some(piece.map_or(Click::Empty(r, c), |p| Click::Piece(p.id)));
                }
            }
        }
        picked
    }
}

fn paint_cell(ui: &egui::Ui, rect: Rect, label: String, thumb: Option<(egui::TextureId, egui::Vec2)>, look: &Look) {
    let painter = ui.painter();
    // an empty cell is drawn at 75 % opacity until the pointer is over it
    let opacity = if look.has || look.hovered { 1.0 } else { 0.75 };
    let fill = if look.hovered { theme::SURF3 } else { theme::SURF2 };
    painter.rect_filled(rect, RADIUS, theme::fade(fill, opacity));
    let marked = look.selected || look.warn;
    let border = if marked { 2.0 } else { 1.0 };

    if let Some((id, size)) = thumb {
        let inner = rect.shrink(border);
        let scale = (inner.width() / size.x).min(inner.height() / size.y);
        let shown = Rect::from_center_size(inner.center(), size * scale);
        let alpha: f32 = if look.hidden { 0.25 } else { 0.92 };
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(id, shown, uv, Color32::from_white_alpha((alpha * 255.0).round() as u8));
    }

    if marked {
        let colour = if look.warn { theme::WARN } else { theme::ACCENT_TEXT };
        painter.rect_stroke(rect, RADIUS, Stroke::new(2.0, colour), StrokeKind::Inside);
        if look.selected {
            // html: box-shadow 0 0 0 1px
            painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, theme::ACCENT_TEXT), StrokeKind::Outside);
        }
    } else if look.has {
        painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, theme::LINE2), StrokeKind::Inside);
    } else {
        let colour = if look.hovered { theme::ACCENT_TEXT } else { theme::fade(theme::LINE2, opacity) };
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
