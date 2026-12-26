//! Keyboard events held back from the text area, and what they mean to several
//! carets.

use egui::{Event, Key};

use crate::keymap::{self, Action};
use crate::widgets::editor::auto_edit::is_pairable;
use crate::widgets::editor::multi_cursor::MultiEditOp;

/// Whether `event` could mutate the buffer if left in the queue — either via
/// egui's own built-in `TextEdit` editing (typed text, paste, cut,
/// `Backspace`/`Delete`/`Tab`/`Enter`, the emacs-style `Ctrl+H`/`K`/`U`
/// deletions, undo/redo on `Z`/`Y`) or via one of this file's own
/// shortcut-triggered edits (`Ctrl+J` join, `Ctrl+Shift+G` generate,
/// `Ctrl+Shift+U`/`L` case conversion, `Ctrl+/` comment toggle, `Alt+↑`/`↓`
/// move/duplicate line). Deliberately an allowlist of *keys* that get
/// blocked outright rather than an attempt to replicate every modifier
/// condition each mutating path actually checks — simpler to keep correct
/// as new shortcuts are added, and none of these keys are needed for
/// read-only navigation (arrows, Home/End, PageUp/Down, Escape, and
/// pointer/scroll events are untouched, since they're not `Event::Key` at
/// all).
///
/// `Key::W` is deliberately *not* in this list even though bare `Ctrl+W` is
/// also one of egui's built-in emacs-style deletions (`check_for_mutating_
/// key_press`'s "delete previous word") — `show`'s own `Ctrl+W`/`Ctrl+Shift+
/// W` semantic-selection expand/shrink always consumes that event itself
/// before `TextEdit::show()` ever sees it (regardless of `doc.read_only`,
/// the same as `Ctrl+D` staying available on a read-only file), so it never
/// reaches egui's mutating handling to strip in the first place.
///
/// A key that stands for a command goes by what that one does, whichever key
/// it is.
pub(super) fn is_mutating_event(event: &Event) -> bool {
    if let Some(action) = keymap::action_of(event) {
        return action.edits();
    }
    match event {
        Event::Text(_) | Event::Paste(_) | Event::Cut => true,
        Event::Key {
            key: Key::ArrowUp | Key::ArrowDown,
            pressed: true,
            modifiers,
            ..
        } if modifiers.alt => true,
        Event::Key { key, pressed: true, .. } => matches!(
            key,
            Key::Backspace
                | Key::Delete
                | Key::Tab
                | Key::Enter
                | Key::H
                | Key::K
                | Key::U
                | Key::L
                | Key::Y
                | Key::Z
                | Key::J
                | Key::G
                | Key::Slash
        ),
        _ => false,
    }
}

/// Drops every mutating event (`is_mutating_event`) from this frame's queue
/// — `doc.read_only`'s entire enforcement mechanism, see `show`'s call site.
pub(super) fn strip_mutating_events(ui: &egui::Ui) {
    ui.input_mut(|i| i.events.retain(|e| !is_mutating_event(e)));
}

/// Keyboard events held back from an editor that doesn't have focus, and
/// put back into the frame's input when dropped, for whichever widget does.
pub(super) struct KeyboardStash {
    ctx: egui::Context,
    events: Vec<Event>,
}

impl KeyboardStash {
    pub(super) fn unless_focused(ui: &egui::Ui, widget_id: egui::Id) -> Self {
        let events = if ui.memory(|m| m.has_focus(widget_id)) {
            Vec::new()
        } else {
            ui.input_mut(|i| {
                let (keyboard, rest) = std::mem::take(&mut i.events).into_iter().partition(is_keyboard_event);
                i.events = rest;
                keyboard
            })
        };
        Self {
            ctx: ui.ctx().clone(),
            events,
        }
    }
}

impl Drop for KeyboardStash {
    fn drop(&mut self) {
        if !self.events.is_empty() {
            let events = std::mem::take(&mut self.events);
            self.ctx.input_mut(|i| i.events.extend(events));
        }
    }
}

/// Undo/redo shortcuts, pastes and IME commits — edits whose text was not
/// typed one character at a time.
pub(super) fn is_restoring_or_pasting_event(event: &Event) -> bool {
    is_undo_or_redo(event) || matches!(event, Event::Paste(_) | Event::Ime(_))
}

pub(super) fn is_undo_or_redo(event: &Event) -> bool {
    keymap::is_press(event, Action::Undo) || keymap::is_press(event, Action::Redo)
}

fn is_keyboard_event(event: &Event) -> bool {
    matches!(
        event,
        Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(_)
    )
}

pub(super) fn take_event(ui: &egui::Ui, predicate: impl Fn(&Event) -> bool) -> Option<Event> {
    ui.input_mut(|i| {
        let index = i.events.iter().position(predicate)?;
        Some(i.events.remove(index))
    })
}

/// The single character `event` types, if it's exactly one character *and*
/// one this editor auto-pairs — the condition that makes it a candidate for
/// wrap-selection to intercept. Shared between the cheap "is there anything
/// worth loading the persisted caret for" check and the actual removal, so
/// the two can't drift apart on what counts as a match.
pub(super) fn single_pairable_char(event: &Event) -> Option<char> {
    let Event::Text(s) = event else { return None };
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if is_pairable(c) => Some(c),
        _ => None,
    }
}

pub(super) fn is_multi_edit_event(event: &Event) -> bool {
    matches!(
        event,
        Event::Text(_)
            | Event::Paste(_)
            | Event::Key {
                key: Key::Backspace | Key::Delete | Key::Enter,
                pressed: true,
                ..
            }
    ) && keymap::action_of(event).is_none()
}

pub(super) fn multi_edit_op_from_events(events: &[Event]) -> MultiEditOp {
    let mut inserted = String::new();
    for event in events {
        match event {
            Event::Text(s) => inserted.push_str(s),
            Event::Paste(s) => inserted.push_str(s),
            Event::Key { key: Key::Enter, .. } => inserted.push('\n'),
            Event::Key {
                key: Key::Backspace, ..
            } => return MultiEditOp::Backspace,
            Event::Key { key: Key::Delete, .. } => return MultiEditOp::Delete,
            _ => {}
        }
    }
    MultiEditOp::Insert(inserted)
}

/// Where `event` presses the primary button, unless Alt is held: that press
/// starts an Alt+Click, which adds a caret to the ones there are.
pub(super) fn multi_cursor_ending_press(event: &Event) -> Option<egui::Pos2> {
    match event {
        Event::PointerButton {
            pos,
            pressed: true,
            button: egui::PointerButton::Primary,
            modifiers,
        } if !modifiers.alt => Some(*pos),
        _ => None,
    }
}

pub(super) fn is_multi_cursor_collapse_key(event: &Event) -> bool {
    matches!(
        event,
        Event::Key {
            key: Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Home
                | Key::End
                | Key::PageUp
                | Key::PageDown
                | Key::Escape,
            pressed: true,
            ..
        }
    )
}
