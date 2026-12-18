//! What the Help window says (html header menu 163-199, widened by design D42). The key caps follow the
//! key map, so a changed key shows here too.

use crate::keys::{self, Act, KeyMap};

/// Keys on the left, what they do on the right.
pub struct Row {
    pub caps: Vec<String>,
    pub what: String,
}

fn key(text: &str) -> String {
    text.to_owned()
}

fn act(map: &KeyMap, a: Act) -> String {
    keys::label(map.get(a))
}

/// `Ctrl+<key>` as one cap.
fn ctrl(map: &KeyMap, a: Act) -> String {
    format!("Ctrl+{}", keys::label(map.get(a)))
}

fn row(caps: Vec<String>, what: &str) -> Row {
    Row { caps, what: what.to_owned() }
}

/// The `Mouse` card.
pub fn mouse() -> Vec<Row> {
    vec![
        row(vec![key("Drag")], "move the piece under the pointer; on empty space, pan the canvas"),
        row(vec![key("Click")], "select a piece"),
        row(vec![key("Right drag")], "pan the canvas from anywhere (Middle drag too)"),
        row(vec![key("Wheel")], "zoom (pinch too)"),
        row(vec![key("Ctrl+Wheel")], "zoom faster"),
        row(vec![key("Alt+Wheel")], "over a dropdown: next option; over a number field: change it (Shift 10\u{d7})"),
        row(vec![key("Drop files")], "on the window: add scans; on a grid cell: put the scan there"),
    ]
}

/// The `Keyboard` card.
pub fn keyboard(map: &KeyMap) -> Vec<Row> {
    let arrows = [Act::Left, Act::Up, Act::Down, Act::Right];
    let default_arrows = arrows.iter().all(|a| map.get(*a) == a.default_key());
    let nudge = if default_arrows { vec![key("Arrow keys")] } else { arrows.iter().map(|a| act(map, *a)).collect() };
    vec![
        row(nudge, "nudge the piece 1 px (Shift 10, Alt 0.2)"),
        row(vec![act(map, Act::TurnLeft), act(map, Act::TurnRight)], "rotate 0.1\u{b0} (Shift 1\u{b0})"),
        row(vec![act(map, Act::FineLeft), act(map, Act::FineRight)], "fine rotate 0.01\u{b0}"),
        row(vec![act(map, Act::Prev), act(map, Act::Next)], "previous / next piece"),
        row(vec![format!("{} drag", keys::label(map.get(Act::Pan)))], "pan the canvas (hold the key)"),
        row(vec![act(map, Act::Fit)], "fit to window"),
        row(vec![act(map, Act::Sidebar)], "show or hide the sidebar"),
        row(vec![act(map, Act::Crop)], "crop the selected piece with the mouse"),
        row(vec![ctrl(map, Act::Undo)], "undo last change"),
        row(vec![ctrl(map, Act::Redo)], &format!("redo (also Ctrl+Shift+{})", keys::label(map.get(Act::Undo)))),
        row(vec![act(map, Act::Help)], "open or close this window"),
        row(vec![key("Enter")], "end whole-image crop or turn"),
        row(vec![key("Esc")], "leave a crop or turn mode \u{b7} cancel a running job \u{b7} close this window"),
    ]
}

/// Under the keyboard rows.
pub const KEY_NOTE: &str = "Keys do nothing while you type in a field, or with Ctrl held. While the whole image is cropped or turned only the fit and sidebar keys work. Alt with a rotate key does nothing: it is left free for your own hotkeys.";

/// The `Modes` card: bold lead and the rest.
pub fn modes(map: &KeyMap) -> Vec<(String, String)> {
    let crop = keys::label(map.get(Act::Crop));
    vec![
        ("Crop a piece:".to_owned(), format!("{crop}, or \"Crop with mouse\" in Selected piece. Drag its edges or corners. Esc ends it.")),
        ("Crop the whole image:".to_owned(), "\"Crop with mouse\" in Whole image. Drag the frame to set the margins round the pieces. Enter or Esc ends it.".to_owned()),
        ("Turn the whole image:".to_owned(), "\"Turn with mouse\" in Whole image. Drag to turn all pieces together, one undo step. Enter or Esc ends it.".to_owned()),
    ]
}

/// The `Tips` card: bold lead and the rest.
pub const TIPS: &[(&str, &str)] = &[
    ("Scan:", "same DPI for every piece, at least 1 to 2 cm overlap."),
    ("Start:", "press \"Auto-Fix All & Align\", then check the status."),
    ("Check:", "See-through display. Doubled lines = mismatch. \"Gridlines\" show whether the image is upright."),
    ("Grids:", "piece one square off? Drag it close, then \"Align selected\"."),
    ("Upside down:", "\"Turn layout 180\u{b0}\" turns every visible piece around the middle of the layout."),
    ("Wheel:", "a plain wheel scrolls the sidebar. Alt+Wheel on a crop field steps faster the faster you scroll."),
    ("Format:", "Auto gives JPEG when the PNG is over Max size. \"Estimate sizes\" after stitching shows both sizes."),
    ("Seam:", "blend = soft join in the middle of the overlap; top piece wins = hard cut."),
    ("Sharper scan:", "with the blend seam, a clearly blurry part of one scan is replaced by the sharper copy from the scan next to it. Equal sharpness changes nothing. The status line names the soft scan."),
    ("Export:", "\"Level paper tone\" and \"Clean scan noise\" are in the Export card, \"Download as PDF\" next to Download."),
    ("Files:", "PNG or JPEG."),
];

/// The `Buttons` card: bold lead and the rest. One short line per group of controls.
pub const BUTTONS: &[(&str, &str)] = &[
    ("Scans:", "Add scans. Rough overlap % sets the start positions. Grid map: click a piece to select it, an empty cell to add a scan there. Reset layout puts pieces back on the grid (rotation and crop kept). Remove all asks first."),
    ("Toolbar:", "Sidebar, display mode (Normal, See-through, Final look), Outlines, Fit, zoom, 100 %."),
    ("Undo, Redo:", "in the sidebar, grey while there is nothing to undo or redo."),
    ("Selected piece:", "Crop with mouse, Turn layout 180\u{b0}, Visible, Remove. More: Auto-Fix Selected (this piece only), Row / Column, X / Y / Rotation, 90\u{b0} turns, Front / Back (top piece wins), crop fields, Reset crop, Apply crop to all pieces, Replace image."),
    ("Whole image:", "Crop with mouse, Turn with mouse, Straighten (finds the tilt from text and ruled lines). More: margins, Reset canvas, Gridlines, turn angle, 90\u{b0} turns."),
    ("Align:", "Auto-Fix All & Align. More: Align selected, Align all, options, Search range, Max tilt, align after loading. Hover a box to read what it does."),
    ("Export:", "Output size, Colour or Grayscale, Format, File name. More: Seam, Use the sharper scan in overlaps, Blend width, Scan DPI, Clean scan noise colours, Max size."),
];
