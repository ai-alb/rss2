//! What the canvas shows (html 700-775): sheet, pieces, Final look, canvas edges, crop, outlines, gridlines.

use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Shape, Stroke, StrokeKind};
use eframe::egui_wgpu;

use super::{Canvas, Mode};
use crate::model::piece::Piece;
use crate::model::sheet::Sheet;
use crate::model::unit;
use crate::ui::theme;
use crate::view::crop;
use crate::view::frame_edit;
use crate::view::gpu::{Draw, Frame};

/// Longest side of the canvas preview, as the html's `ps`.
const PREVIEW: f32 = 2048.0;
/// Zoomed in this far the pixels are shown as they are, else smoothed (html: smoothing while below 2).
const SHARP_FROM: f64 = 2.0;

impl Canvas {
    pub(super) fn draw(&self, ui: &egui::Ui, stage: Rect, sheet: &Sheet, ppp: f64) {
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
        // the piece being cropped shows its whole image, over all others
        let cropped = sheet.selected().filter(|p| self.cropping && p.visible);
        // white under it in See-through: what is cut away would vanish into the dark stage
        if let Some(p) = cropped.filter(|_| multiply) {
            let paper = p.image_corners().iter().map(|&(x, y)| at(x, y)).collect();
            painter.add(Shape::convex_polygon(paper, Color32::WHITE, Stroke::NONE));
        }
        let mut draws = Vec::new();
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
        if matches!(self.mode, Mode::Final | Mode::Blur) && !self.cropping && !self.framing {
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
        if sheet.butt && !self.framing && !self.turning {
            pair_frames(&painter, sheet, &at);
        }
        if self.outlines && !self.framing && !self.turning {
            outlines(&painter, stage, sheet, at);
        }
        // while the image is dragged round, the lines show when it is upright
        if self.grid || self.turned().is_some() {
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

/// Side by side (design D68): a frame round the two halves of each continuation pair, shown with or without outlines.
fn pair_frames(painter: &egui::Painter, sheet: &Sheet, at: &impl Fn(f64, f64) -> Pos2) {
    let teal = Color32::from_rgba_unmultiplied(45, 212, 191, 230);
    for (a, b) in unit::pairs(&sheet.pieces) {
        let (a, b) = (&sheet.pieces[a], &sheet.pieces[b]);
        if !a.visible || !b.visible {
            continue;
        }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in a.corners().into_iter().chain(b.corners()) {
            (min_x, min_y, max_x, max_y) = (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y));
        }
        let corners = [(min_x, min_y), (max_x, min_y), (max_x, max_y), (min_x, max_y)];
        painter.add(Shape::closed_line(corners.iter().map(|&(x, y)| at(x, y)).collect(), Stroke::new(3.0, teal)));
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
