//! The keyboard shortcuts in one table. The canvas, the app and the Help window read their keys from here,
//! so one key is changed in one place (user 2026-12-17: "the shortcuts should be rebindable").
//! Esc, Enter, the Shift / Alt step sizes, the mouse and the wheel are fixed and not in the table.

use eframe::egui::Key;

/// Something a key does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Undo,
    Redo,
    Help,
    Fit,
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
pub const ALL: [Act; 16] = [
    Act::Undo,
    Act::Redo,
    Act::Help,
    Act::Fit,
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
        other => other.name(),
    };
    text.to_owned()
}
