//! One key with what is held down for it, and how it is written.

use std::fmt;
use std::str::FromStr;

use egui::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub key: Key,
    /// Ctrl, or Cmd on macOS.
    pub command: bool,
    pub alt: bool,
    pub shift: bool,
}

/// Why a chord cannot stand for a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// It types something, or moves the caret.
    NeedsCtrlOrAlt,
    /// The keyboard's focus, the dialogs and the interface zoom go by it.
    Taken,
}

impl Chord {
    pub fn new(key: Key, held: Modifiers) -> Self {
        Self { key, command: held.command, alt: held.alt, shift: held.shift }
    }

    pub fn is(self, key: Key, held: Modifiers) -> bool {
        self == Self::new(key, held)
    }

    /// The same key with more held than asked for, where a keyboard may need
    /// that to write it: `/` is Shift+7 on a German one, `\` is AltGr+ß.
    pub fn is_nearly(self, key: Key, held: Modifiers) -> bool {
        self.key == key
            && is_symbol(key)
            && self.command == held.command
            && (held.shift || !self.shift)
            && (held.alt || !self.alt)
    }

    pub fn refusal(self) -> Option<Refusal> {
        let zooms = matches!(self.key, Key::Plus | Key::Equals | Key::Minus | Key::Num0) && self.command && !self.alt;
        let moves_focus = self.key == Key::Tab && !self.command && !self.alt;
        if self.key == Key::Escape || moves_focus || zooms {
            return Some(Refusal::Taken);
        }
        (!self.command && !self.alt && !is_function_key(self.key)).then_some(Refusal::NeedsCtrlOrAlt)
    }
}

/// Whether it is one of those that are held, which egui reports as keys too.
pub fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

fn is_symbol(key: Key) -> bool {
    let name = key.symbol_or_name();
    name.chars().count() == 1 && !name.chars().all(char::is_alphanumeric) && !is_arrow(key)
}

fn is_arrow(key: Key) -> bool {
    matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight)
}

fn is_function_key(key: Key) -> bool {
    key.name().strip_prefix('F').is_some_and(|number| number.parse::<u8>().is_ok())
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (is_held, name) in [(self.command, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if is_held {
                f.write_str(name)?;
            }
        }
        // The fonts have no glyph for egui's arrows.
        f.write_str(if is_arrow(self.key) { self.key.name() } else { self.key.symbol_or_name() })
    }
}

impl FromStr for Chord {
    type Err = ();

    fn from_str(written: &str) -> Result<Self, ()> {
        let mut held = Modifiers::NONE;
        let mut rest = written;
        loop {
            if let Some(after) = rest.strip_prefix("Ctrl+") {
                held.command = true;
                rest = after;
            } else if let Some(after) = rest.strip_prefix("Alt+") {
                held.alt = true;
                rest = after;
            } else if let Some(after) = rest.strip_prefix("Shift+") {
                held.shift = true;
                rest = after;
            } else {
                break;
            }
        }
        Key::from_name(rest).filter(|key| !is_modifier(*key)).map(|key| Self::new(key, held)).ok_or(())
    }
}
