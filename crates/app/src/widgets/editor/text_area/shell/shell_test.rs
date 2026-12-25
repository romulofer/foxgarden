//! Smoke tests for the interactive shell ([`super`]) — the shell is
//! explicitly frame-driven, "only smoke-testable" code, so these drive real
//! `egui::Context::run_ui` frames (following `widget/tests.rs`'s own
//! `focused_frame` pattern: request focus, then call `show` with a queue of
//! synthetic events) rather than asserting on pure functions in isolation —
//! that half already has exhaustive coverage in `input/tests.rs` and
//! `history/tests.rs`.

mod pointer_test;
mod undo_test;

use egui::{Event, Key, Modifiers};

use super::*;

fn key_event(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn command_key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn sized_raw_input(events: Vec<Event>) -> egui::RawInput {
    // Mirrors `focused_frame`'s derivation in `widget/tests.rs`: the
    // top-level `modifiers` field (what `ui.input(|i| i.modifiers)` and
    // `Event::Key`'s own per-event `modifiers` both need to agree with) has
    // to be set from whichever event actually carries the modifier, since
    // `RawInput::modifiers` defaults to `NONE` independently of the events.
    let modifiers = events
        .iter()
        .find_map(|e| match e {
            Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events,
        modifiers,
        ..Default::default()
    }
}

/// Runs one frame of `shell::show` against `buffer`, focused, with `events`
/// queued — on `ctx`, so the caller controls whether persisted `ShellState`
/// (caret/history/IME) carries over from a prior call (same `ctx`, same
/// `id`) or starts fresh (a new `ctx` each time).
fn frame(ctx: &egui::Context, id: egui::Id, buffer: &Rope, events: Vec<Event>, read_only: bool) -> ShellOutput {
    let mut result = None;
    let text = buffer.to_string();
    let _ = ctx.run_ui(sized_raw_input(events), |ui| {
        ui.memory_mut(|m| m.request_focus(id));
        egui::ScrollArea::vertical()
            .max_height(400.0)
            .id_salt("shell_tests_scroll_area")
            .show(ui, |ui| {
                result = Some(show(
                    ui,
                    id,
                    buffer,
                    0,
                    &text,
                    egui::FontId::monospace(14.0),
                    egui::Color32::WHITE,
                    read_only,
                    &[],
                    &[],
                    false,
                    true,
                ));
            });
    });
    result.expect("show ran inside the scroll area closure")
}

/// Regression test for scroll-follows-cursor: repeated `ArrowDown` past the
/// bottom of a 400px-tall viewport must eventually scroll the `ScrollArea`
/// so the caret's own line comes back into view — before `show`'s own
/// `ui.scroll_to_rect_animation` call, the caret would move but the viewport
/// wouldn't follow it, leaving it to scroll off-screen.
///
/// `ui.scroll_to_rect` only ever schedules a target offset; the enclosing
/// `ScrollArea` reads and starts moving toward it on its own *next* `show`
/// call, then keeps easing every call after using real elapsed wall-clock
/// time (`egui`'s own `ScrollArea` animation, `ScrollAnimation::none()` here
/// just collapses its duration to zero rather than skipping the mechanism
/// entirely) — so proving it actually arrived needs a couple of realistic,
/// real-time-spaced frames after the one that moved the caret, exactly like
/// a real 60fps run already provides well before a user could ever notice.
#[test]
fn arrow_down_past_the_visible_window_scrolls_the_caret_into_view() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("scroll_follow");
    let lines: Vec<String> = (0..100).map(|i| format!("line{i}")).collect();
    let buffer = Rope::from_str(&lines.join("\n"));

    let arrow_downs = std::iter::repeat_with(|| key_event(Key::ArrowDown)).take(60).collect();
    let out = frame(&ctx, id, &buffer, arrow_downs, false);
    let caret_line = buffer.char_to_line(out.caret.expect("focused").primary);
    assert_eq!(caret_line, 60);
    assert!(
        !out.base.row_galleys.iter().any(|(line, _)| *line == caret_line),
        "line 60 shouldn't already be visible the same frame it was reached"
    );

    for _ in 0..2 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let _ = frame(&ctx, id, &buffer, vec![], false);
    }
    let out = frame(&ctx, id, &buffer, vec![], false);
    assert!(
        out.base.row_galleys.iter().any(|(line, _)| *line == caret_line),
        "line 60 should now be visible after the scroll took effect"
    );
}

/// Regression test for scroll-follows-cursor on an *externally-driven* jump
/// (`set_caret` — how `widget.rs` applies a Ctrl+D occurrence hop, Ctrl+J
/// join, go-to-line, a getter/setter jump, …, all *after* `show` already ran
/// that frame). Unlike an arrow key, the caret change here never happens
/// between two of `show`'s own runs, so `caret_moved` can't see it — the
/// `scroll_to_caret` flag `set_caret` raises is what forces the follow. Before
/// that flag, a Ctrl+D landing far off-screen moved the caret but left the
/// viewport behind.
#[test]
fn an_external_set_caret_jump_scrolls_the_caret_into_view() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("scroll_follow_external");
    let lines: Vec<String> = (0..100).map(|i| format!("line{i}")).collect();
    let buffer = Rope::from_str(&lines.join("\n"));

    // Frame 1: caret at 0, line 0 visible.
    let _ = frame(&ctx, id, &buffer, vec![], false);

    // A jump to line 60, applied the way `widget.rs` applies Ctrl+D's own.
    let target = buffer.line_to_char(60);
    set_caret(&ctx, id, Caret::at(target));

    // The frame that consumes the jump schedules the scroll but can't have
    // shaped the far row yet — same one-frame lag the arrow-down test asserts.
    let out = frame(&ctx, id, &buffer, vec![], false);
    assert_eq!(buffer.char_to_line(out.caret.expect("focused").primary), 60);
    assert!(
        !out.base.row_galleys.iter().any(|(line, _)| *line == 60),
        "line 60 shouldn't already be visible the same frame the jump is consumed"
    );

    for _ in 0..2 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let _ = frame(&ctx, id, &buffer, vec![], false);
    }
    let out = frame(&ctx, id, &buffer, vec![], false);
    assert!(
        out.base.row_galleys.iter().any(|(line, _)| *line == 60),
        "line 60 should be visible after the scroll took effect"
    );
}

/// A jump from elsewhere (find in files, a build error) to a line out of
/// view centers it, rather than leaving it on the viewport's edge.
#[test]
fn an_external_jump_out_of_view_centers_its_line() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("jump_centers");
    let lines: Vec<String> = (0..100).map(|i| format!("line{i}")).collect();
    let buffer = Rope::from_str(&lines.join("\n"));
    let _ = frame(&ctx, id, &buffer, vec![], false);

    set_caret(&ctx, id, Caret::at(buffer.line_to_char(60)));
    for _ in 0..3 {
        let _ = frame(&ctx, id, &buffer, vec![], false);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let out = frame(&ctx, id, &buffer, vec![], false);
    let shown: Vec<usize> = out.base.row_galleys.iter().map(|(line, _)| *line).collect();
    assert!(
        shown.contains(&55) && shown.contains(&65),
        "lines on both sides of line 60 are in view: {shown:?}"
    );
}

#[test]
fn typing_inserts_text_and_advances_the_caret() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("typing");
    let buffer = Rope::from_str("");
    let out = frame(
        &ctx,
        id,
        &buffer,
        vec![Event::Text("a".into()), Event::Text("b".into())],
        false,
    );
    assert_eq!(out.new_text.as_deref(), Some("ab"));
    assert_eq!(out.caret, Some(Caret::at(2)));
}

#[test]
fn end_then_backspace_deletes_the_last_char() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("backspace");
    let buffer = Rope::from_str("ab");
    let out = frame(
        &ctx,
        id,
        &buffer,
        vec![key_event(Key::End), key_event(Key::Backspace)],
        false,
    );
    assert_eq!(out.new_text.as_deref(), Some("a"));
    assert_eq!(out.caret, Some(Caret::at(1)));
}

#[test]
fn enter_splits_the_line_at_the_caret() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("enter");
    let buffer = Rope::from_str("ab");
    let out = frame(
        &ctx,
        id,
        &buffer,
        vec![key_event(Key::Home), key_event(Key::ArrowRight), key_event(Key::Enter)],
        false,
    );
    assert_eq!(out.new_text.as_deref(), Some("a\nb"));
    assert_eq!(out.caret, Some(Caret::at(2)));
}

#[test]
fn read_only_blocks_typing_but_not_navigation() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("read_only");
    let buffer = Rope::from_str("ab");
    let out = frame(
        &ctx,
        id,
        &buffer,
        vec![Event::Text("x".into()), key_event(Key::End)],
        true,
    );
    assert_eq!(out.new_text, None, "read-only must not mutate the buffer");
    assert_eq!(out.caret, Some(Caret::at(2)), "navigation stays live in read-only mode");
}

#[test]
fn select_all_then_typing_replaces_the_whole_buffer() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("select_all");
    let buffer = Rope::from_str("hello");
    let select_all = command_key_event(Key::A, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![select_all, Event::Text("x".into())], false);
    assert_eq!(out.new_text.as_deref(), Some("x"));
}

#[test]
fn ctrl_home_goes_to_the_very_start_of_the_document_not_just_the_current_line() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("ctrl_home");
    let buffer = Rope::from_str("aaa\nbbb\nccc");
    let ctrl_home = command_key_event(Key::Home, Modifiers::COMMAND);
    // End first, on the last line, so a plain Home (line-start) and Ctrl+Home
    // (document-start) would land at genuinely different offsets — proving
    // this reaches `move_document_start`, not `move_home`.
    let out = frame(&ctx, id, &buffer, vec![key_event(Key::End), ctrl_home], false);
    assert_eq!(out.caret, Some(Caret::at(0)));
}

#[test]
fn ctrl_end_goes_to_the_very_end_of_the_document_not_just_the_current_line() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("ctrl_end");
    let buffer = Rope::from_str("aaa\nbbb\nccc");
    let ctrl_end = command_key_event(Key::End, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![ctrl_end], false);
    assert_eq!(out.caret, Some(Caret::at(buffer.len_chars())));
}

#[test]
fn paste_replaces_a_selection() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("paste");
    let buffer = Rope::from_str("hello");
    let select_all = command_key_event(Key::A, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![select_all, Event::Paste("bye".into())], false);
    assert_eq!(out.new_text.as_deref(), Some("bye"));
}

#[test]
fn ime_preedit_previews_text_then_commit_finalizes_it() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("ime");

    let buffer = Rope::from_str("");
    let preedit = Event::Ime(egui::ImeEvent::Preedit {
        text: "n".into(),
        active_range_chars: Some(0..1),
    });
    let out = frame(&ctx, id, &buffer, vec![preedit], false);
    let after_preedit = out.new_text.expect("preedit previews text into the buffer");
    assert_eq!(after_preedit, "n");

    let buffer = Rope::from_str(&after_preedit);
    let commit = Event::Ime(egui::ImeEvent::Commit("ñ".into()));
    let out = frame(&ctx, id, &buffer, vec![commit], false);
    assert_eq!(
        out.new_text.as_deref(),
        Some("ñ"),
        "commit replaces the preedit preview with the final composed text"
    );
    assert_eq!(out.caret, Some(Caret::at(1)));
}

#[test]
fn peek_caret_reads_what_a_prior_frame_left_persisted() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("peek");
    assert_eq!(peek_caret(&ctx, id), None, "nothing persisted before the first frame");

    let buffer = Rope::from_str("");
    let out = frame(&ctx, id, &buffer, vec![Event::Text("a".into())], false);
    assert_eq!(peek_caret(&ctx, id), out.caret);
}

#[test]
fn set_caret_overrides_what_the_next_frame_sees_and_breaks_the_undo_run() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("set");

    let mut buffer = Rope::from_str("ab");
    // Establish some history so there's a run to break.
    let out = frame(
        &ctx,
        id,
        &buffer,
        vec![key_event(Key::End), Event::Text("c".into())],
        false,
    );
    buffer = Rope::from_str(out.new_text.as_deref().unwrap());

    set_caret(&ctx, id, Caret::at(0));
    assert_eq!(peek_caret(&ctx, id), Some(Caret::at(0)));

    // Typing right after an external caret set should start a fresh undo
    // step rather than coalescing into the run from before the jump.
    let out = frame(&ctx, id, &buffer, vec![Event::Text("X".into())], false);
    assert_eq!(out.new_text.as_deref(), Some("Xabc"));
}

/// Select-all then Backspace used to close the editor: the post-edit
/// reshape kept the pre-edit line range (`shape_line` clamps the line it
/// shapes but the row kept its old line number), so `base` carried rows
/// for lines the emptied buffer no longer has, and resolving the pointer
/// over one of them (`hover::hovered_span`) panicked in
/// `Rope::line_to_char`.
#[test]
fn deleting_every_line_leaves_no_rows_past_the_buffer_end() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("delete_all");
    let text: String = (0..50).map(|i| format!("line {i}\n")).collect();
    let buffer = Rope::from_str(&text);
    let _ = frame(&ctx, id, &buffer, Vec::new(), false);

    let select_all = command_key_event(Key::A, Modifiers::COMMAND);
    let out = frame(&ctx, id, &buffer, vec![select_all, key_event(Key::Backspace)], false);

    let emptied = Rope::from_str(out.new_text.as_deref().expect("Backspace edited the buffer"));
    assert_eq!(emptied.len_chars(), 0);
    assert!(
        out.base.row_galleys.iter().all(|(line, _)| *line < emptied.len_lines()),
        "rows for lines the emptied buffer no longer has: {:?}",
        out.base.row_galleys.iter().map(|(line, _)| *line).collect::<Vec<_>>()
    );
    let below_the_first_row = out.base.content_origin + egui::vec2(10.0, out.base.row_height * 30.5);
    assert_eq!(char_offset_for_pos(&out.base, &emptied, below_the_first_row), 0);
}

#[test]
fn the_arrows_keep_the_column_of_a_caret_moved_from_outside() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("column");
    let buffer = Rope::from_str("abcdef\n\nabcdef\nabcdef");
    let down = |ctx: &egui::Context| frame(ctx, id, &buffer, vec![key_event(Key::ArrowDown)], false).caret;
    frame(&ctx, id, &buffer, vec![key_event(Key::End)], false);

    set_caret(&ctx, id, Caret::at(2));
    assert_eq!(down(&ctx), Some(Caret::at(7)), "the empty line");
    // Nothing moves here, so the column is still the first line's.
    map_caret(&ctx, id, |offset| offset);
    assert_eq!(down(&ctx), Some(Caret::at(10)));
    map_caret(&ctx, id, |offset| offset + 2);
    assert_eq!(down(&ctx), Some(Caret::at(19)));
}
