//! What the Help window says (html header menu 163-199, widened by design D42). The key caps follow the
//! key map, so a changed key shows here too.

use crate::keys::{self, Act, KeyMap};

/// One piece of a key list: a key cap, or plain text between caps.
pub enum Cap {
    Key(String),
    Sep(&'static str),
}

/// Keys on the left, what they do on the right.
pub struct Row {
    pub caps: Vec<Cap>,
    pub what: String,
}

fn key(text: &str) -> Cap {
    Cap::Key(text.to_owned())
}

fn act(map: &KeyMap, a: Act) -> Cap {
    Cap::Key(keys::label(map.get(a)))
}

fn row(caps: Vec<Cap>, what: &str) -> Row {
    Row { caps, what: what.to_owned() }
}

/// The `Mouse` card.
pub fn mouse() -> Vec<Row> {
    vec![
        row(vec![key("Drag")], "move the piece under the pointer"),
        row(vec![key("Click")], "select a piece"),
        row(vec![key("Drag"), Cap::Sep("on empty space")], "pan the canvas"),
        row(vec![key("Right"), Cap::Sep("/"), key("Middle"), Cap::Sep("+"), key("Drag")], "pan the canvas, from anywhere"),
        row(vec![key("Wheel"), Cap::Sep("/"), key("Pinch")], "zoom"),
        row(vec![key("Ctrl"), Cap::Sep("+"), key("Wheel")], "zoom faster"),
        row(
            vec![key("Alt"), Cap::Sep("+"), key("Wheel")],
            "over a dropdown: cycle its options; over a number field: change the value (Shift = 10\u{d7}); crop fields step faster the faster you scroll. A plain wheel scrolls the sidebar.",
        ),
        row(vec![key("Drop files")], "anywhere on the window to add scans, or on a grid cell to put the scan in that cell"),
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
        row(vec![act(map, Act::Pan), Cap::Sep("+"), key("Drag")], "pan the canvas (hold the key)"),
        row(vec![act(map, Act::Fit)], "fit to window"),
        row(vec![act(map, Act::Sidebar)], "show or hide the sidebar"),
        row(vec![act(map, Act::Crop)], "crop the selected piece with the mouse"),
        row(vec![key("Ctrl"), Cap::Sep("+"), act(map, Act::Undo)], "undo last change"),
        row(
            vec![key("Ctrl"), Cap::Sep("+"), act(map, Act::Redo), Cap::Sep("/"), key("Ctrl"), Cap::Sep("+"), key("Shift"), Cap::Sep("+"), act(map, Act::Undo)],
            "redo",
        ),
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
    ("One piece:", "\"Auto-Fix Selected\" fixes only the selected piece."),
    ("Check:", "See-through display. Doubled lines = mismatch. \"Gridlines\" show whether the image is upright."),
    ("Grids:", "piece one square off? Drag it close, then \"Align selected\"."),
    ("Upside down:", "\"Turn layout 180\u{b0}\" turns every visible piece around the middle of the layout."),
    ("Export:", "\"Estimate sizes\" after stitching shows PNG and JPEG sizes. \"Level paper tone\" and \"Clean scan noise\" are in the Export card, and \"Download as PDF\" next to Download."),
    ("Files:", "PNG or JPEG."),
];

/// The `Buttons` card: bold lead and the rest. One line per group of controls, worded as their tooltips.
pub const BUTTONS: &[(&str, &str)] = &[
    ("Scans card:", "Add scans (or drop files). Rough overlap % sets the start positions. In the grid map click a piece to select it, or an empty cell to add a scan there. Reset layout moves every piece back to its grid start (rotation and crop kept). Remove all asks first."),
    ("Toolbar:", "Sidebar (show or hide the left column), display drop-down (Normal, See-through, Final look), Outlines (show or hide outlines and labels), Fit, zoom out and in, 100 % (one image pixel per screen pixel)."),
    ("Undo, Redo:", "in the sidebar, greyed out while there is nothing to undo or redo."),
    ("Selected piece:", "Crop with mouse, Turn layout 180\u{b0}, Visible and Remove stay in view. Under More: Auto-Fix Selected (this piece only), Row and Column move it to another cell. X, Y and Rotation set its place and angle. 90\u{b0} turns, Front or Back (where pieces overlap, the top piece wins), the crop fields, Reset crop, Apply crop to all pieces, Replace image (keeps its place)."),
    ("Whole image:", "Crop with mouse, Turn with mouse and Straighten (finds the tilt from text and ruled lines) stay in view. Under More: Narrower, Wider and Reset canvas change the margins. Left and Right turn by the angle, 90\u{b0} turns a quarter. Gridlines show level and plumb lines."),
    ("Align card:", "Auto-Fix All & Align and Undo, Redo stay in view. Under More: Align selected, Align all, Also correct rotation, Pixel-exact seams, Fast start, Global sub-pixel solve, Use the graphics card, Straighten after aligning, Search range, Max tilt, and align automatically after loading. Hover a box to read what it does."),
    ("Export card:", "Output size, Colour or Grayscale, Format (Auto gives JPEG when the PNG is over Max size), File name. More: Seam (blend in the middle of the overlap, or the top piece wins with a hard cut), Blend width, Scan DPI (written into the file), Colours kept and Colour boost for Clean scan noise, Max size (MB)."),
];
