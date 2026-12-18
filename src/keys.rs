//! The keyboard shortcuts in one table. The canvas, the app and the Help window read their keys from here,
//! so one key is changed in one place (user 2026-12-17: "the shortcuts should be rebindable").
//! Esc, Enter, the Shift / Alt step sizes, the mouse and the wheel are fixed and not in the table.
//! The changed keys are kept in `keys.txt` (design D43, D45): `name = key`, only keys that differ from the defaults.

use eframe::egui::Key;

/// Something a key does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Undo,
    Redo,
    Help,
    Fit,
    Sidebar,
    Crop,
    Prev,
    Next,
    Left,
    Right,
    Up,
    Down,
    TurnLeft,
    TurnRight,
    FineLeft,
    FineRight,
    Pan,
}

/// Every action, in the order the table and the Help window list them.
pub const ALL: [Act; 17] = [
    Act::Undo,
    Act::Redo,
    Act::Help,
    Act::Fit,
    Act::Sidebar,
    Act::Crop,
    Act::Prev,
    Act::Next,
    Act::Left,
    Act::Right,
    Act::Up,
    Act::Down,
    Act::TurnLeft,
    Act::TurnRight,
    Act::FineLeft,
    Act::FineRight,
    Act::Pan,
];

impl Act {
    /// The key the program ships with.
    pub fn default_key(self) -> Key {
        match self {
            Act::Undo => Key::Z,
            Act::Redo => Key::Y,
            Act::Help => Key::Questionmark,
            Act::Fit => Key::F,
            Act::Sidebar => Key::S,
            Act::Crop => Key::C,
            Act::Prev => Key::OpenBracket,
            Act::Next => Key::CloseBracket,
            Act::Left => Key::ArrowLeft,
            Act::Right => Key::ArrowRight,
            Act::Up => Key::ArrowUp,
            Act::Down => Key::ArrowDown,
            Act::TurnLeft => Key::Q,
            Act::TurnRight => Key::E,
            Act::FineLeft => Key::A,
            Act::FineRight => Key::D,
            Act::Pan => Key::Space,
        }
    }

    /// The name in `keys.txt`.
    pub fn name(self) -> &'static str {
        match self {
            Act::Undo => "undo",
            Act::Redo => "redo",
            Act::Help => "help",
            Act::Fit => "fit",
            Act::Sidebar => "sidebar",
            Act::Crop => "crop",
            Act::Prev => "prev",
            Act::Next => "next",
            Act::Left => "left",
            Act::Right => "right",
            Act::Up => "up",
            Act::Down => "down",
            Act::TurnLeft => "turn_left",
            Act::TurnRight => "turn_right",
            Act::FineLeft => "fine_left",
            Act::FineRight => "fine_right",
            Act::Pan => "pan",
        }
    }

    /// What the edit list says for this action.
    pub fn title(self) -> &'static str {
        match self {
            Act::Undo => "Undo (with Ctrl)",
            Act::Redo => "Redo (with Ctrl)",
            Act::Help => "Open or close Help",
            Act::Fit => "Fit to window",
            Act::Sidebar => "Show or hide the sidebar",
            Act::Crop => "Crop the selected piece",
            Act::Prev => "Previous piece",
            Act::Next => "Next piece",
            Act::Left => "Nudge left",
            Act::Right => "Nudge right",
            Act::Up => "Nudge up",
            Act::Down => "Nudge down",
            Act::TurnLeft => "Rotate left 0.1\u{b0}",
            Act::TurnRight => "Rotate right 0.1\u{b0}",
            Act::FineLeft => "Fine rotate left 0.01\u{b0}",
            Act::FineRight => "Fine rotate right 0.01\u{b0}",
            Act::Pan => "Pan (hold the key)",
        }
    }

    fn from_name(text: &str) -> Option<Act> {
        ALL.into_iter().find(|a| a.name() == text)
    }

    /// Undo and Redo are pressed with Ctrl, the others without: a key may serve one of each.
    fn with_ctrl(self) -> bool {
        matches!(self, Act::Undo | Act::Redo)
    }
}

/// True when `key` may be given to an action: letters, digits, arrows, Space, the editing keys, punctuation
/// and F1-F12. Esc and Enter are fixed. Tab moves the focus, the rest (modifiers, media, browser keys) is not a
/// shortcut.
pub fn allowed(key: Key) -> bool {
    let one = key.name();
    if one.len() == 1 && one.as_bytes()[0].is_ascii_alphanumeric() {
        return true;
    }
    matches!(
        key,
        Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::Space
            | Key::Insert
            | Key::Delete
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::Comma
            | Key::Period
            | Key::Minus
            | Key::Equals
            | Key::Semicolon
            | Key::Quote
            | Key::Backtick
            | Key::Backslash
            | Key::Slash
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::Questionmark
            | Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12
    )
}

/// True when two keys cannot both be used. `?` is Shift + `/` on some keyboards, so those two are one key.
fn same(a: Key, b: Key) -> bool {
    a == b || matches!((a, b), (Key::Slash, Key::Questionmark) | (Key::Questionmark, Key::Slash))
}

/// The key of every action.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyMap {
    keys: [Key; ALL.len()],
}

impl Default for KeyMap {
    fn default() -> Self {
        let mut keys = [Key::Escape; ALL.len()];
        for (slot, act) in keys.iter_mut().zip(ALL) {
            *slot = act.default_key();
        }
        Self { keys }
    }
}

impl KeyMap {
    pub fn get(&self, act: Act) -> Key {
        self.keys[act as usize]
    }

    /// True when every key is the one the program ships with.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// True when `act` has its shipped key.
    pub fn is_default_for(&self, act: Act) -> bool {
        self.get(act) == act.default_key()
    }

    /// The other action that already uses `key`, if any (design D45: only actions pressed the same way clash).
    pub fn clash(&self, act: Act, key: Key) -> Option<Act> {
        ALL.into_iter().find(|&o| o != act && o.with_ctrl() == act.with_ctrl() && same(self.get(o), key))
    }

    /// Gives `act` the key. `Err(other)`: `other` has that key already, nothing changed. A key that is not
    /// `allowed` is refused the same way by the caller before this.
    pub fn set(&mut self, act: Act, key: Key) -> Result<(), Act> {
        if let Some(other) = self.clash(act, key) {
            return Err(other);
        }
        self.keys[act as usize] = key;
        Ok(())
    }

    /// Back to the shipped key. `Err(other)`: another action took that key meanwhile.
    pub fn reset(&mut self, act: Act) -> Result<(), Act> {
        self.set(act, act.default_key())
    }

    pub fn reset_all(&mut self) {
        *self = Self::default();
    }

    /// The `keys.txt` text: one line per changed key, empty when none is changed.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for act in ALL {
            if !self.is_default_for(act) {
                text.push_str(&format!("{} = {}\n", act.name(), self.get(act).name()));
            }
        }
        if !text.is_empty() {
            text.insert_str(0, "# Scan Stitcher keys. Only keys that differ from the defaults are listed.\n");
        }
        text
    }

    /// Reads `keys.txt`. Lines that are not understood are skipped. If the keys clash (a hand-edited file),
    /// the later action goes back to its own key.
    pub fn from_text(text: &str) -> Self {
        let mut map = Self::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let act = Act::from_name(&name.trim().to_ascii_lowercase());
            let key = Key::from_name(value.trim()).filter(|k| allowed(*k));
            if let (Some(act), Some(key)) = (act, key) {
                map.keys[act as usize] = key;
            }
        }
        map.settle();
        map
    }

    /// Sends one action of every clashing pair back to its own key until none clash. The shipped keys never
    /// clash, so this ends.
    fn settle(&mut self) {
        loop {
            let pair = ALL.iter().enumerate().find_map(|(i, &a)| {
                ALL[i + 1..].iter().find(|&&b| a.with_ctrl() == b.with_ctrl() && same(self.get(a), self.get(b))).map(|&b| (a, b))
            });
            let Some((a, b)) = pair else {
                return;
            };
            let back = if self.is_default_for(b) { a } else { b };
            self.keys[back as usize] = back.default_key();
        }
    }
}

/// What a key cap in the Help window says for `key`. Words, not arrow glyphs: the fonts may lack the glyphs.
pub fn label(key: Key) -> String {
    let text = match key {
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        Key::Space => "Space",
        Key::Escape => "Esc",
        Key::Questionmark => "?",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Slash => "/",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Minus => "-",
        Key::Equals => "=",
        Key::Semicolon => ";",
        Key::Quote => "'",
        Key::Backtick => "`",
        Key::Backslash => "\\",
        other => other.name(),
    };
    text.to_owned()
}
