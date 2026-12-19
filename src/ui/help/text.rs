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
        row(vec![key("Drag")], "move a piece \u{b7} pan on empty space"),
        row(vec![key("Click")], "select a piece"),
        row(vec![key("Right drag")], "pan (Middle drag too)"),
        row(vec![key("Wheel")], "zoom"),
        row(vec![key("Ctrl+Wheel")], "zoom faster"),
        row(vec![key("Alt+Wheel")], "step a field or dropdown (Shift 10\u{d7})"),
        row(vec![key("Drop files")], "add scans or a folder \u{b7} on a cell: place one"),
    ]
}

/// The `Keyboard` card.
pub fn keyboard(map: &KeyMap) -> Vec<Row> {
    let arrows = [Act::Left, Act::Up, Act::Down, Act::Right];
    let default_arrows = arrows.iter().all(|a| map.get(*a) == a.default_key());
    let nudge = if default_arrows { vec![key("Arrow keys")] } else { arrows.iter().map(|a| act(map, *a)).collect() };
    let mut rows = vec![
        row(nudge, "nudge 1 px (Shift 10, Alt 0.2)"),
        row(vec![act(map, Act::TurnLeft), act(map, Act::TurnRight)], "rotate 0.1\u{b0} (Shift 1\u{b0})"),
        row(vec![act(map, Act::FineLeft), act(map, Act::FineRight)], "fine rotate 0.01\u{b0}"),
        row(vec![act(map, Act::Prev), act(map, Act::Next)], "previous / next piece"),
        row(vec![format!("{} drag", keys::label(map.get(Act::Pan)))], "pan (hold the key)"),
        row(vec![act(map, Act::Fit)], "fit to window"),
        row(vec![act(map, Act::Sidebar)], "show / hide the sidebar"),
        row(vec![act(map, Act::Crop)], "crop the selected piece"),
        row(vec![ctrl(map, Act::Undo)], "undo"),
        row(vec![ctrl(map, Act::Redo)], &format!("redo (also Ctrl+Shift+{})", keys::label(map.get(Act::Undo)))),
        row(vec![act(map, Act::Help)], "open / close Help"),
    ];
    // the fixed Delete key is off while an action in `keys.txt` uses it (`app.rs`)
    if !keys::ALL.iter().any(|&a| map.get(a) == eframe::egui::Key::Delete) {
        rows.push(row(vec![key("Delete")], "remove the selected piece"));
    }
    rows.push(row(vec![key("Enter")], "finish a whole-image crop or turn"));
    rows.push(row(vec![key("Esc")], "leave a mode \u{b7} cancel a job \u{b7} close Help"));
    rows
}

/// Under the keyboard rows.
pub const KEY_NOTE: &str = "Keys are off while you type in a field.";

/// The `Modes` card: bold lead and the rest.
pub fn modes(map: &KeyMap) -> Vec<(String, String)> {
    let crop = keys::label(map.get(Act::Crop));
    vec![
        ("Crop a piece:".to_owned(), format!("press {crop}, drag its edges. Esc ends.")),
        ("Whole image:".to_owned(), "Crop or Turn with mouse in the Whole image card, then drag. Enter ends.".to_owned()),
    ]
}

/// The `Tips` card: bold lead and the rest.
pub const TIPS: &[(&str, &str)] = &[
    ("Scan:", "same DPI for every piece, 1 to 2 cm overlap."),
    ("Check:", "See-through display. Doubled lines = mismatch."),
    ("Upside down:", "Turn layout 180\u{b0}."),
    ("One piece off:", "drag it close, then Align selected."),
    (
        "Side by side:",
        "Reorder puts pages that continue into pairs (teal frame) and packs a ragged layout into a grid; a pair moves and saves as one image. Wrong pair: Un-group, or drag a scan beside its page and press Group with neighbour. Download saves one file per pair; the Export card lists each with its size.",
    ),
    ("Unsure:", "hover any button to read what it does."),
];
