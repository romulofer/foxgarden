//! What the editor does after a save rewrote the open buffer: trimmed
//! trailing whitespace, added the final newline, or applied an extension's
//! save action (`fg_extension::SaveActionContribution`). Ctrl+Z takes the
//! rewrite back like any other edit, and the caret stays on the text it was
//! on instead of drifting by the characters added or removed before it.

use fg_core::Document;
use ropey::Rope;

use super::text_area;
use super::widget::{editor_id, record_undo_step};

/// Records `before` as an undo step in every pane showing `path` and moves
/// each pane's caret from `before` to `after`. Call it after the buffer
/// holds `after`.
pub fn follow_save(ctx: &egui::Context, path: &std::path::Path, before: &str, after: &str) {
    record_undo_step(ctx, path, before);
    let before = Rope::from_str(before);
    let after = Rope::from_str(after);
    for pane in 0..2 {
        text_area::map_caret(ctx, editor_id(path, pane), |offset| offset_after_line_edits(&before, &after, offset));
    }
}

/// Moves the caret of every pane showing `doc`, and its other cursors, from
/// `before` to the text a quick fix, a rename or a replacement in many files
/// made of it, `after`.
pub(crate) fn follow_rewrite(ctx: &egui::Context, doc: &mut Document, before: &str, after: &str) {
    let map = offset_after_rewrite(before, after);
    for pane in 0..2 {
        text_area::map_caret(ctx, editor_id(&doc.path, pane), &map);
    }
    for selection in &mut doc.extra_selections {
        *selection = map(selection.start)..map(selection.end);
    }
}

/// Keeps the caret and the undo steps of a tab whose file now is at `to`.
pub(crate) fn follow_move(ctx: &egui::Context, from: &std::path::Path, to: &std::path::Path) {
    for pane in 0..2 {
        text_area::move_state(ctx, editor_id(from, pane), editor_id(to, pane));
    }
}

/// Where a char offset of `before` lands in `after`: moved along behind all
/// that changed, as by an import added above, and between two changes with the
/// line it is on, which formatting may have moved or broken up.
pub(super) fn offset_after_rewrite(before: &str, after: &str) -> impl Fn(usize) -> usize {
    let edit = syntax::diff_edit(before, after);
    let start = before[..edit.start_byte].chars().count();
    let old_end = start + before[edit.start_byte..edit.old_end_byte].chars().count();
    let new_end = start + after[edit.start_byte..edit.new_end_byte].chars().count();
    let before = Rope::from_str(before);
    let after = Rope::from_str(after);
    move |offset| {
        if offset >= old_end {
            offset - old_end + new_end
        } else if offset <= start {
            offset
        } else {
            offset_after_line_moves(&before, &after, offset)
        }
    }
}

/// Where char `offset` of `before` lands in `after`, whose lines are not the
/// same ones: with the text of its line where that is still there, whatever its
/// indentation, else behind as much of the rewritten lines' text as it was.
fn offset_after_line_moves(before: &Rope, after: &Rope, offset: usize) -> usize {
    let trimmed = |text: &Rope| -> Vec<String> { text.lines().map(|line| line.to_string().trim().to_string()).collect() };
    let ops = similar::capture_diff_slices(similar::Algorithm::Patience, &trimmed(before), &trimmed(after));
    let line = before.char_to_line(offset);
    let Some(op) = ops.iter().find(|op| op.old_range().contains(&line)) else {
        return after.len_chars();
    };
    let (from, to) = (op.old_range(), op.new_range());
    if from.len() == to.len() {
        let new_line = to.start + line - from.start;
        let column = offset - before.line_to_char(line);
        return after.line_to_char(new_line) + column_after(&line_content(before, line), &line_content(after, new_line), column);
    }
    let is_text = |c: &char| !c.is_whitespace();
    let old_start = before.line_to_char(from.start);
    let passed = before.slice(old_start..offset).chars().filter(is_text).count();
    let (new_start, new_end) = (after.line_to_char(to.start), after.line_to_char(to.end));
    let rewritten = after.slice(new_start..new_end);
    match passed.checked_sub(1) {
        Some(last) => rewritten.chars().enumerate().filter(|(_, c)| is_text(c)).nth(last).map_or(new_end, |(at, _)| new_start + at + 1),
        None => new_start,
    }
}

/// Where char `offset` of `before` lands in `after`, for a rewrite that keeps
/// every line where it was and only changes text inside lines (what save
/// normalizing does). On its line, a caret before the first changed
/// character stays; one at or after it moves by the line's change in length,
/// kept inside the changed part. So a `;` added where the caret is puts the
/// caret after it, and trailing spaces removed under the caret pull it back
/// to the line's new end.
pub(super) fn offset_after_line_edits(before: &Rope, after: &Rope, offset: usize) -> usize {
    let offset = offset.min(before.len_chars());
    let line = before.char_to_line(offset);
    if line >= after.len_lines() {
        return after.len_chars();
    }
    let column = offset - before.line_to_char(line);
    after.line_to_char(line) + column_after(&line_content(before, line), &line_content(after, line), column)
}

/// Where `column` of `old_line` lands in `new_line`, what became of it.
fn column_after(old_line: &[char], new_line: &[char], column: usize) -> usize {
    let unchanged = old_line.iter().zip(new_line).take_while(|(a, b)| a == b).count();
    if column < unchanged {
        column
    } else {
        let moved = column as isize + new_line.len() as isize - old_line.len() as isize;
        moved.clamp(unchanged as isize, new_line.len() as isize) as usize
    }
}

/// Line `line`'s characters without its line break.
fn line_content(text: &Rope, line: usize) -> Vec<char> {
    let mut chars: Vec<char> = text.line(line).chars().collect();
    while matches!(chars.last(), Some('\n' | '\r')) {
        chars.pop();
    }
    chars
}

#[cfg(test)]
#[path = "save_follow_test.rs"]
mod save_follow_test;
