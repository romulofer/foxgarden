//! Undo and redo.

use egui::{Event, Key, Modifiers};

use super::{command_key_event, frame};
use crate::widgets::editor::text_area::shell::*;

#[test]
fn undo_restores_the_snapshot_from_before_two_frames_of_coalesced_typing() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("undo");

    let mut buffer = Rope::from_str("");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("a".into())], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("first keystroke edits"));

    let out = frame(&ctx, id, &buffer, vec![Event::Text("b".into())], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("second keystroke edits"));
    assert_eq!(buffer.to_string(), "ab", "sanity: both keystrokes landed");

    // Same-kind (`Typing`) runs across frames coalesce into one undo step —
    // see `history::tests` for the pure-function proof of the coalescing
    // rule itself; this is the frame-level "keystrokes across real frames
    // actually reach it" half.
    let undo = command_key_event(Key::Z, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![undo], false);
    assert_eq!(
        out.new_text.as_deref(),
        Some(""),
        "one undo should erase both coalesced keystrokes"
    );
}

#[test]
fn redo_reapplies_what_undo_just_undid() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("redo");

    let mut buffer = Rope::from_str("");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("a".into())], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("typed"));

    let undo = command_key_event(Key::Z, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![undo], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("undo produced a snapshot"));
    assert_eq!(buffer.to_string(), "");

    let redo = command_key_event(Key::Y, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![redo], false);
    assert_eq!(out.new_text.as_deref(), Some("a"));
}

/// An edit made outside `show` (a comment toggle, a line move, …) is one
/// undo step of its own: Ctrl+Z after it restores the text it replaced, and
/// a second Ctrl+Z reaches the typing before it.
#[test]
fn an_edit_recorded_from_outside_is_undone_before_the_typing_under_it() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("recorded_edit");

    let mut buffer = Rope::from_str("");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("a".into())], false);
    assert_eq!(out.new_text.as_deref(), Some("a"));

    crate::widgets::editor::text_area::shell::record_edit(&ctx, id, "a");
    buffer = Rope::from_str("// a");

    let undo = command_key_event(Key::Z, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![undo.clone()], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("the recorded edit is undoable"));
    assert_eq!(buffer.to_string(), "a");

    let out = frame(&ctx, id, &buffer, vec![undo], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("and so is the typing under it"));
    assert_eq!(buffer.to_string(), "");

    let redo = command_key_event(Key::Y, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![redo.clone()], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("redo"));
    let out = frame(&ctx, id, &buffer, vec![redo], false);
    assert_eq!(out.new_text.as_deref(), Some("// a"), "redo walks forward through both steps");
}

/// A recorded edit never merges into the typing run before it, even though
/// nothing moved the caret in between.
#[test]
fn a_recorded_edit_breaks_the_typing_run() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("recorded_edit_run");

    let mut buffer = Rope::from_str("");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("a".into())], false);
    assert_eq!(out.new_text.as_deref(), Some("a"));
    crate::widgets::editor::text_area::shell::record_edit(&ctx, id, "a");
    // Inserted after the caret, so the caret still sits right after `a`.
    buffer = Rope::from_str("ab");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("c".into())], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("typed"));
    assert_eq!(buffer.to_string(), "acb");

    let undo = command_key_event(Key::Z, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![undo], false);
    assert_eq!(out.new_text.as_deref(), Some("ab"), "only the typing after the recorded edit");
}

#[test]
fn undo_is_a_no_op_once_the_widget_turns_read_only() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("read_only_undo");

    let mut buffer = Rope::from_str("");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("a".into())], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("typed while still editable"));
    assert_eq!(buffer.to_string(), "a");

    // Same `ShellState` (same `ctx`/`id`) as above, so its `History` from
    // the still-editable frame carries over — the exact "editable earlier
    // in the session, read-only now" shape a large-file guard or an
    // external-change lock produces.
    let undo = command_key_event(Key::Z, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![undo], true);
    assert_eq!(out.new_text, None, "Ctrl+Z must not mutate a read-only buffer");
}

#[test]
fn redo_is_a_no_op_once_the_widget_turns_read_only() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("read_only_redo");

    let mut buffer = Rope::from_str("");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("a".into())], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("typed"));

    let undo = command_key_event(Key::Z, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![undo], false);
    buffer = Rope::from_str(out.new_text.as_deref().expect("undo produced a snapshot"));
    assert_eq!(buffer.to_string(), "");

    let redo = command_key_event(Key::Y, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![redo], true);
    assert_eq!(out.new_text, None, "Ctrl+Y must not mutate a read-only buffer");
}
