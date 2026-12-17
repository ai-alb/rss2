//! The Whole image card (design D16, D18; the html has no twin): margins that grow or cut the canvas of
//! the stitched image, and a turn of the whole image.

use eframe::egui::{self, RichText};

use super::piece::{button, columns, labelled, number_with, Wheel};
use super::sidebar::{self, Action};
use super::{glyph, theme};
use crate::model::crop::Side;
use crate::model::sheet::Sheet;

pub fn body(ui: &mut egui::Ui, sheet: &mut Sheet, angle: &mut f64, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 8.0;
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
