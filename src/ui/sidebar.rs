//! The left column: one collapsible card per step.

use eframe::egui::{self, pos2, vec2, Align2, CursorIcon, Rect, RichText, Sense, Shape, Stroke, StrokeKind};

use super::gridmap::{Click, GridMap};
use super::piece::{self, PieceAction};
use super::{align_card, export_card, glyph, theme, whole_card};
use crate::align::{Params, THIN_MAX, THIN_START};
use crate::export::plan::Settings;
use crate::model::sheet::Sheet;

const WIDTH: f32 = 360.0;
const PADDING: i8 = 12;
const HEADER: f32 = 38.0;
const RADIUS: u8 = 12;

struct Card {
    title: &'static str,
    icon: glyph::Glyph,
    open: bool,
}

/// How the line of text under the Scans card is coloured (html `#msg`, `.ok`, `.bad`).
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    Ok,
    Bad,
}

pub struct Status {
    pub text: String,
    pub tone: Tone,
}

/// What the sidebar shows besides the sheet.
pub struct Look<'a> {
    pub status: &'a Status,
    /// Crop with the mouse is on.
    pub cropping: bool,
    /// Cropping the whole image with the mouse is on.
    pub framing: bool,
    /// Turning the whole image with the mouse is on.
    pub turning: bool,
    /// The gridlines over the canvas are on.
    pub grid: bool,
    /// Where files are being dragged over the window.
    pub drag: Option<egui::Pos2>,
    /// An alignment, Auto-Fix or export is running: nothing here takes input (html `#side.busy`).
    pub busy: bool,
    /// The size estimate of the Export card.
    pub estimate: &'a export_card::EstimateView,
    /// The keyboard shortcuts, for the hints on the buttons.
    pub keys: &'a crate::keys::KeyMap,
}

/// What the user asked for in the sidebar.
pub enum Action {
    AddMany,
    /// Add one scan into the empty cell (row, column).
    AddOne(usize, usize),
    ResetLayout,
    RemoveAll,
    Undo,
    Redo,
    Piece(PieceAction),
    /// Stitch and save the image.
    Export,
    /// The same image wrapped in a one page PDF.
    ExportPdf,
    /// Estimate the PNG and JPEG sizes of the stitched image.
    EstimateSizes,
    CancelEstimate,
    /// Align the selected piece to the others.
    AlignSelected,
    /// Align every visible piece.
    AlignAll,
    /// Turn and place every visible piece, then align them.
    AutoAll,
    /// Turn the whole image by this many degrees, clockwise.
    TurnAll(f64),
    /// Turn the whole image upright by its own lines.
    Straighten,
    /// All four borders a step wider (1) or narrower (-1).
    Borders(i32),
    /// Start or end cropping the whole image with the mouse.
    FrameMode,
    /// Start or end turning the whole image with the mouse.
    TurnMode,
    /// Show or hide the gridlines.
    Grid(bool),
}

pub struct Sidebar {
    cards: [Card; 4],
    /// The Selected piece card, shown only while a piece is selected.
    piece: Card,
    had_piece: bool,
    map: GridMap,
    /// The Export card's settings.
    pub export: Settings,
    /// The Align card's settings.
    pub align: Params,
    /// The angle of the Whole image card's turn buttons, degrees.
    turn_deg: f64,
}

impl Sidebar {
    pub fn new() -> Self {
        let card = |title, icon| Card { title, icon, open: true };
        Self {
            cards: [
                card("Scans", glyph::Glyph::Layers),
                card("Align", glyph::Glyph::Target),
                card("Whole image", glyph::Glyph::Fit),
                card("Export", glyph::Glyph::Download),
            ],
            piece: card("Selected piece", glyph::Glyph::Move),
            had_piece: false,
            map: GridMap::new(),
            export: Settings::new(),
            align: Params::default(),
            turn_deg: 0.5,
        }
    }

    /// The sidebar is not drawn: its grid cells take no drops.
    pub fn forget_cells(&mut self) {
        self.map.forget_cells();
    }

    /// The grid cell (row, column) at a window position, as last drawn.
    pub fn cell_at(&self, pos: egui::Pos2) -> Option<(usize, usize)> {
        self.map.cell_at(pos)
    }

    /// Returns what was asked for this frame.
    pub fn show(&mut self, ui: &mut egui::Ui, sheet: &mut Sheet, look: &Look) -> Option<Action> {
        let mut action = None;
        // thin overlap mode: the Export card needs to know; the overlap field holds 0 to 5 % there (also at start-up)
        // side by side mode sits on thin overlap mode, with no overlap at all (design D55)
        if self.align.butt {
            self.align.thin = true;
            if sheet.overlap != 0.0 {
                sheet.overlap = 0.0;
            }
        }
        self.export.thin = self.align.thin;
        if self.align.thin && sheet.overlap > THIN_MAX {
            sheet.overlap = THIN_START;
        }
        // cells not drawn this frame (card closed, scrolled away) take no drops
        self.map.forget_cells();
        let frame = egui::Frame::new().fill(theme::SURF).inner_margin(PADDING);
        egui::Panel::left("sidebar").exact_size(WIDTH).resizable(false).frame(frame).show(ui, |ui| {
            if look.busy {
                // html `#side.busy`: opacity .55
                ui.multiply_opacity(0.55);
            }
            // the foot stays in view whatever the cards show (html `#sideFoot` 72, 334-339); it is shown first so the cards get what is left
            let foot = egui::Frame::new().fill(theme::SURF).inner_margin(egui::Margin { left: PADDING, right: PADDING, top: 10, bottom: PADDING });
            egui::Panel::bottom("sidebar foot").frame(foot).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if look.busy {
                    lock(ui);
                }
                export_card::footer(ui, &self.export, sheet, &mut action);
                let status = look.status;
                if !status.text.is_empty() {
                    let colour = match status.tone {
                        Tone::Plain => theme::MUTED,
                        Tone::Ok => theme::OK,
                        Tone::Bad => theme::ERR,
                    };
                    ui.label(RichText::new(&status.text).size(12.6).color(colour));
                }
            });
            // wheel scrolls the sidebar 3 times faster than the egui default (design D39)
            egui::ScrollArea::vertical().auto_shrink([false, false]).wheel_scroll_multiplier(egui::vec2(1.0, 3.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                for (i, card) in self.cards.iter_mut().enumerate() {
                    show_card(ui, card, "", |ui| {
                        if look.busy {
                            lock(ui);
                        }
                        if i == 0 {
                            scans_body(ui, &mut self.map, sheet, look, &mut self.align, &mut action);
                        } else if i == 1 {
                            align_card::body(ui, &mut self.align, sheet, look.keys, &mut action);
                        } else if i == 2 {
                            whole_card::body(ui, sheet, look, &mut self.turn_deg, &mut action);
                        } else {
                            export_card::body(ui, &mut self.export, look.estimate, &mut action);
                        }
                    });
                    // under Scans; it opens again each time it reappears (html `updatePieceUI`)
                    if i == 0 {
                        let selected = sheet.selected().map(|p| (p.id, format!("R{}C{} \u{b7} {}", p.row + 1, p.col + 1, p.name)));
                        if selected.is_some() && !self.had_piece {
                            self.piece.open = true;
                        }
                        self.had_piece = selected.is_some();
                        if let Some((id, meta)) = selected {
                            show_card(ui, &mut self.piece, &meta, |ui| {
                                if look.busy {
                                    lock(ui);
                                }
                                piece::body(ui, sheet, id, look.cropping, &mut action);
                            });
                        }
                    }
                }
            });
        });
        action
    }
}

/// The collapsed `More` part of a card (design D49): closed when first shown, opened by a click.
/// `salt` must differ per card; inside the Selected piece card it is per piece.
pub(super) fn more(ui: &mut egui::Ui, salt: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new("More").id_salt(salt).default_open(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        body(ui);
    });
}

/// No input while a job runs. The panel is dimmed as a whole, so disabling adds no second fade.
fn lock(ui: &mut egui::Ui) {
    ui.visuals_mut().disabled_alpha = 1.0;
    ui.disable();
}

fn show_card(ui: &mut egui::Ui, card: &mut Card, meta: &str, body: impl FnOnce(&mut egui::Ui)) {
    let frame = egui::Frame::new().stroke(Stroke::new(1.0, theme::LINE)).corner_radius(RADIUS);
    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER), Sense::click());
        if response.clone().on_hover_cursor(CursorIcon::PointingHand).hovered() {
            ui.painter().rect_filled(row, RADIUS, theme::SURF2);
        }
        let painter = ui.painter();
        let icon = Rect::from_center_size(pos2(row.left() + 20.0, row.center().y), vec2(14.0, 14.0));
        glyph::draw(painter, icon, card.icon, theme::ACCENT_TEXT);
        let text_at = pos2(icon.right() + 9.0, row.center().y);
        let title = painter.text(text_at, Align2::LEFT_CENTER, card.title, theme::semibold(12.6), theme::TEXT);
        let room = row.right() - 32.0 - (title.right() + 8.0);
        if !meta.is_empty() && room > 0.0 {
            let mut job = egui::text::LayoutJob::simple_singleline(meta.to_string(), theme::regular(10.64), theme::MUTED);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            let galley = painter.layout_job(job);
            let at = pos2(title.right() + 8.0, row.center().y - galley.size().y / 2.0);
            painter.galley(at, galley, theme::MUTED);
        }

        // chevron: points down when closed, up when open
        let c = pos2(row.right() - 19.0, row.center().y);
        let dy = if card.open { -1.6 } else { 1.6 };
        let points = vec![pos2(c.x - 3.2, c.y - dy), pos2(c.x, c.y + dy), pos2(c.x + 3.2, c.y - dy)];
        painter.add(Shape::line(points, Stroke::new(1.5, theme::MUTED)));

        if response.clicked() {
            card.open = !card.open;
        }
        if card.open {
            // html `details.step > .body`: padding 2px 12px 12px
            let margin = egui::Margin { left: PADDING, right: PADDING, top: 2, bottom: PADDING };
            egui::Frame::new().inner_margin(margin).show(ui, body);
        }
    });
}

/// Html lines 203-218.
fn scans_body(ui: &mut egui::Ui, map: &mut GridMap, sheet: &mut Sheet, look: &Look, params: &mut Params, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 8.0;
    mode_row(ui, params, sheet);
    add_row(ui, sheet, params.thin, params.butt, action);
    match map.show(ui, sheet, look.drag) {
        Some(Click::Piece(id)) => sheet.sel = Some(id),
        Some(Click::Empty(row, col)) => *action = Some(Action::AddOne(row, col)),
        None => {}
    }
    reset_row(ui, action);
}

/// The mode switch (design D54): `Overlap` (1 to 2 cm or more) or `Thin overlap` (a few millimetres at most).
/// The overlap number means something else in each, so it changes to a fitting value with the mode.
fn mode_row(ui: &mut egui::Ui, params: &mut Params, sheet: &mut Sheet) {
    let row = piece::columns(ui, 3);
    let tip = "Pieces overlap by 1 to 2 cm or more (survey plans, documents). Auto-Fix finds the neighbours of each piece by its edges, in any order and any turn.";
    if piece::button(ui, row[0], None, "Overlap", !params.thin, tip) && params.thin {
        params.thin = false;
        params.butt = false;
        if sheet.overlap <= THIN_MAX {
            sheet.overlap = 10.0;
        }
    }
    let tip = "Pieces overlap by a few millimetres at most (scans from the internet). Pieces go where the grid puts them, so add them in order; the aligner then matches the thin strip. Overlap % starts at 0 (the pieces touch); set it to about what the strip is when the pieces overlap.";
    if piece::button(ui, row[1], None, "Thin", params.thin && !params.butt, tip) && (!params.thin || params.butt) {
        params.thin = true;
        params.butt = false;
        if sheet.overlap > THIN_MAX {
            sheet.overlap = THIN_START;
        }
    }
    let tip = "No overlap, nothing to match: each piece starts where the one before it stops. Auto-Fix & Align tests which way round two pieces fit (by their edges), then places them on the grid, touching. Move or turn a piece by hand where it needs it.";
    if piece::button(ui, row[2], None, "Side by side", params.butt, tip) && !params.butt {
        params.thin = true;
        params.butt = true;
        sheet.overlap = 0.0;
    }
}

/// "Add scans…" and the rough overlap field: two equal columns, bottoms level, 34 px controls. `thin`: the
/// field is "Overlap %", 0 to 5 with one decimal.
fn add_row(ui: &mut egui::Ui, sheet: &mut Sheet, thin: bool, butt: bool, action: &mut Option<Action>) {
    const CONTROL: f32 = 34.0;
    const LABEL: f32 = 15.0;
    const GAP: f32 = 8.0;
    let width = ui.available_width();
    let half = (width - GAP) / 2.0;
    let (row, _) = ui.allocate_exact_size(vec2(width, LABEL + 4.0 + CONTROL), Sense::hover());
    let top = row.top() + LABEL + 4.0;
    let button = Rect::from_min_size(pos2(row.left(), top), vec2(half, CONTROL));
    if tint_button(ui, button, glyph::Glyph::Upload, "Add scans\u{2026}", "Choose the scan images. Any order, any rotation; you can also drop files anywhere on the window.") {
        *action = Some(Action::AddMany);
    }
    let left = row.left() + half + GAP;
    ui.painter().text(pos2(left, row.top() + LABEL / 2.0), Align2::LEFT_CENTER, if thin { "Overlap %" } else { "Rough overlap %" }, theme::regular(10.36), theme::MUTED);
    let field = Rect::from_min_size(pos2(left, top), vec2(half, CONTROL));
    ui.scope(|ui| {
        field_style(ui);
        let drag = if thin {
            egui::DragValue::new(&mut sheet.overlap).range(0.0..=THIN_MAX).fixed_decimals(1).speed(0.02)
        } else {
            egui::DragValue::new(&mut sheet.overlap).range(0.0..=60.0).fixed_decimals(0).speed(0.2)
        };
        // side by side: nothing overlaps, the field stays at 0
        ui.add_enabled_ui(!butt, |ui| {
            ui.put(field, drag);
        });
    });
}

/// Html `input`, `select`: filled, thin border, 8 px corners.
pub fn field_style(ui: &mut egui::Ui) {
    let radius = egui::CornerRadius::same(8);
    let widgets = &mut ui.style_mut().visuals.widgets;
    for w in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
        w.weak_bg_fill = theme::SURF2;
        w.bg_fill = theme::SURF2;
        w.bg_stroke = Stroke::new(1.0, theme::LINE2);
        w.corner_radius = radius;
    }
}

/// Reset layout and Remove all: two equal columns (html `.row` of buttons).
fn reset_row(ui: &mut egui::Ui, action: &mut Option<Action>) {
    const CONTROL: f32 = 34.0;
    const GAP: f32 = 8.0;
    let width = ui.available_width();
    let size = vec2((width - GAP) / 2.0, CONTROL);
    let (row, _) = ui.allocate_exact_size(vec2(width, CONTROL), Sense::hover());
    let left = Rect::from_min_size(row.min, size);
    let right = Rect::from_min_size(pos2(left.right() + GAP, row.top()), size);
    let tip = "Move every piece back to its start position in the grid, using the rough overlap. Rotation and crop are kept.";
    if delete_button(ui, left, None, "Reset layout", true, tip) {
        *action = Some(Action::ResetLayout);
    }
    if delete_button(ui, right, None, "Remove all", true, "Remove every loaded scan and start over.") {
        *action = Some(Action::RemoveAll);
    }
}

/// A button that deletes or resets: red at rest (`danger`, html `button.danger`), stronger under the pointer.
/// Every caller passes `danger` (design D53).
pub fn delete_button(ui: &mut egui::Ui, rect: Rect, icon: Option<glyph::Glyph>, text: &str, danger: bool, tip: &str) -> bool {
    const ICON: f32 = 13.85;
    const SPACE: f32 = 5.0;
    let response = ui.interact(rect, ui.make_persistent_id(text), Sense::click());
    let hot = response.hovered();
    let red = danger || hot;
    let fill = if hot { theme::mix(theme::ERR, theme::SURF2, 0.14) } else { theme::SURF2 };
    let line = if red { theme::mix(theme::ERR, theme::LINE2, 0.45) } else { theme::LINE2 };
    let colour = if red { theme::ERR } else { theme::TEXT };
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let lead = if icon.is_some() { ICON + SPACE } else { 0.0 };
    let at = pos2(rect.center().x + lead / 2.0, rect.center().y);
    let shown = painter.text(at, Align2::CENTER_CENTER, text, theme::regular(12.04), colour);
    if let Some(icon) = icon {
        let place = Rect::from_center_size(pos2(shown.left() - SPACE - ICON / 2.0, rect.center().y), vec2(ICON, ICON));
        glyph::draw(painter, place, icon, colour);
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let response = if tip.is_empty() { response } else { response.on_hover_text(tip) };
    response.clicked()
}

/// Button with the undo arrow, greyed out while there is nothing to undo.
pub(super) fn undo_button(ui: &mut egui::Ui, rect: Rect, key: &str, last: Option<&str>) -> bool {
    history_button(ui, rect, "Undo", glyph::Glyph::Undo, key, last)
}

/// Button with the redo arrow, greyed out while there is nothing to redo.
pub(super) fn redo_button(ui: &mut egui::Ui, rect: Rect, key: &str, last: Option<&str>) -> bool {
    history_button(ui, rect, "Redo", glyph::Glyph::Redo, key, last)
}

fn history_button(ui: &mut egui::Ui, rect: Rect, name: &str, mark: glyph::Glyph, key: &str, last: Option<&str>) -> bool {
    const ICON: f32 = 13.85;
    const GAP: f32 = 7.0;
    let enabled = last.is_some();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, ui.make_persistent_id(name), sense);
    let fill = if enabled && response.hovered() { theme::SURF3 } else { theme::SURF2 };
    // html `button:disabled`: opacity .4
    let opacity = if enabled { 1.0 } else { 0.4 };
    let text = theme::fade(theme::TEXT, opacity);
    let painter = ui.painter();
    let line = Stroke::new(1.0, theme::fade(theme::LINE2, opacity));
    painter.rect(rect, 8.0, theme::fade(fill, opacity), line, StrokeKind::Inside);
    let at = pos2(rect.center().x + (ICON + GAP) / 2.0, rect.center().y);
    let shown = painter.text(at, Align2::CENTER_CENTER, name, theme::regular(12.04), text);
    let icon = Rect::from_center_size(pos2(shown.left() - GAP - ICON / 2.0, rect.center().y), vec2(ICON, ICON));
    glyph::draw(painter, icon, mark, text);
    let tip = last.map_or_else(|| format!("Nothing to {} ({key}).", name.to_lowercase()), |l| format!("{name} {l} ({key})."));
    let response = if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
    response.on_hover_text(tip).clicked() && enabled
}

/// Html `button.tint`: accent tinted, icon left of the text. Returns true when clicked.
pub(super) fn tint_button(ui: &mut egui::Ui, rect: Rect, mark: glyph::Glyph, text: &str, tip: &str) -> bool {
    const ICON: f32 = 13.85;
    const GAP: f32 = 7.0;
    let response = ui.interact(rect, ui.make_persistent_id(text), Sense::click());
    let fill = theme::mix(theme::ACCENT, theme::SURF2, if response.hovered() { 0.26 } else { 0.16 });
    let line = theme::mix(theme::ACCENT, theme::LINE2, 0.5);
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    // the text sits centred in what is left of the group (icon + gap + text)
    let at = pos2(rect.center().x + (ICON + GAP) / 2.0, rect.center().y);
    let shown = painter.text(at, Align2::CENTER_CENTER, text, theme::regular(12.04), theme::ACCENT_TEXT);
    let icon = Rect::from_center_size(pos2(shown.left() - GAP - ICON / 2.0, rect.center().y), vec2(ICON, ICON));
    glyph::draw(painter, icon, mark, theme::ACCENT_TEXT);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}
