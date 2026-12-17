//! The Whole image card (design D16, D18; the html has no twin): margins that grow or cut the canvas of
//! the stitched image, and a turn of the whole image.

use eframe::egui::{self, RichText};

use super::piece::{button, columns, labelled, number_with, Wheel};
use super::sidebar::{self, Action, Look};
use super::{glyph, theme};
use crate::model::crop::Side;
use crate::model::sheet::Sheet;

pub fn body(ui: &mut egui::Ui, sheet: &mut Sheet, look: &Look, angle: &mut f64, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 8.0;
    let crop = columns(ui, 1);
    let text = if look.framing { "Done cropping" } else { "Crop with mouse" };
    if button(ui, crop[0], Some(glyph::Glyph::Fit), text, look.framing, "Drag the edges and corners of the whole stitched image on the canvas. Esc or Enter finishes.") {
        *action = Some(Action::FrameMode);
    }
    let steps = columns(ui, 2);
    if button(ui, steps[0], None, "Narrower", false, "Make all four borders a little narrower.") {
        *action = Some(Action::Borders(-1));
    }
    if button(ui, steps[1], None, "Wider", false, "Make all four borders a little wider.") {
        *action = Some(Action::Borders(1));
    }
    let note = "Canvas margins in px: plus grows the canvas, minus cuts it.";
    ui.label(RichText::new(note).size(10.64).color(theme::MUTED));
    let f = sheet.frame;
    let sides = [
        (["Left", "Top"], [(Side::Left, f.l), (Side::Top, f.t)]),
        (["Right", "Bottom"], [(Side::Right, f.r), (Side::Bottom, f.b)]),
    ];
    for (labels, values) in sides {
        let fields = labelled(ui, &labels);
        for (rect, (side, value)) in fields.into_iter().zip(values) {
            if let Some(v) = number_with(ui, rect, f64::from(value), 0, 1.0, Wheel::Fast) {
                sheet.set_frame_side(side, v);
            }
        }
    }
    let reset = columns(ui, 1);
    if sidebar::delete_button(ui, reset[0], None, "Reset canvas", false, "Take all margins away: the canvas is the box round the pieces again.") {
        sheet.reset_frame();
    }

    let auto = columns(ui, 1);
    if button(ui, auto[0], None, "Straighten", false, "Find the tilt from the text and ruled lines of the stitched image and turn it upright.") {
        *action = Some(Action::Straighten);
    }
    let trim = columns(ui, 1);
    let tip = "Where two scans overlap, the overlap is often blurry (paper not pressed onto the glass). Cut a quarter of it off the edge of each scan, so the overlap is half as wide and the seam falls in the middle. Only where the other scan covers the same ground. Undo takes it back.";
    if button(ui, trim[0], None, "Trim overlap edges", false, tip) {
        *action = Some(Action::Trim);
    }
    let mut grid = look.grid;
    if super::check::checkbox(ui, &mut grid, "Gridlines").on_hover_text("Level and plumb lines over the canvas, to judge whether the image is upright.").changed() {
        *action = Some(Action::Grid(grid));
    }
    let mouse = columns(ui, 1);
    let text = if look.turning { "Done turning" } else { "Turn with mouse" };
    if button(ui, mouse[0], Some(glyph::Glyph::RotR), text, look.turning, "Drag on the canvas to turn the whole stitched image. Esc or Enter finishes.") {
        *action = Some(Action::TurnMode);
    }
    let one = labelled(ui, &["Turn angle (\u{b0})"]);
    if let Some(v) = number_with(ui, one[0], *angle, 2, 0.05, Wheel::Step(0.05)) {
        *angle = v.clamp(0.01, 45.0);
    }
    let turns = columns(ui, 2);
    if button(ui, turns[0], Some(glyph::Glyph::RotL), "Left", false, "Turn the whole image anticlockwise by the angle above.") {
        *action = Some(Action::TurnAll(-*angle));
    }
    if button(ui, turns[1], Some(glyph::Glyph::RotR), "Right", false, "Turn the whole image clockwise by the angle above.") {
        *action = Some(Action::TurnAll(*angle));
    }
    let quarters = columns(ui, 2);
    if button(ui, quarters[0], Some(glyph::Glyph::RotL), "90\u{b0}", false, "Turn the whole image 90\u{b0} anticlockwise.") {
        *action = Some(Action::TurnAll(-90.0));
    }
    if button(ui, quarters[1], Some(glyph::Glyph::RotR), "90\u{b0}", false, "Turn the whole image 90\u{b0} clockwise.") {
        *action = Some(Action::TurnAll(90.0));
    }
    ui.label(RichText::new("All visible pieces turn together about the middle of the layout.").size(10.64).color(theme::MUTED));
}
