//! Whether a keyboard shortcut was pressed, by what was held at that moment.
//! `InputState::modifiers` tells what is held at the end of the frame: in a
//! slow one the user may have let go of Ctrl already, and the save would be
//! lost.

use egui::{Event, InputState, Key, Modifiers};

/// Whether `key` was pressed this frame while `holds` was true of the modifiers.
pub(crate) fn pressed(input: &InputState, key: Key, holds: impl Fn(Modifiers) -> bool) -> bool {
    input.events.iter().any(|event| {
        matches!(event, Event::Key { key: pressed_key, pressed: true, modifiers, .. } if *pressed_key == key && holds(*modifiers))
    })
}

/// Whether an arrow, Backspace or Delete pressed with `held` goes by whole
/// words: with Ctrl, or Option on macOS.
pub(crate) fn is_by_word(held: Modifiers) -> bool {
    if cfg!(target_os = "macos") { held.alt } else { held.command }
}

#[cfg(test)]
#[path = "shortcut_test.rs"]
mod shortcut_test;
