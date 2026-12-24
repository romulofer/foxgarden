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

/// Where a char offset of `before` lands in `after`: moved along behind all
/// that changed, as by an import added above, and between two changes by those
/// on its own line.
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
        } else if before.len_lines() == after.len_lines() {
            offset_after_line_edits(&before, &after, offset)
        } else {
            offset.min(new_end)
        }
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
    let old_line = line_content(before, line);
    let new_line = line_content(after, line);
    let unchanged = old_line.iter().zip(&new_line).take_while(|(a, b)| a == b).count();
    let new_column = if column < unchanged {
        column
    } else {
        let moved = column as isize + new_line.len() as isize - old_line.len() as isize;
        moved.clamp(unchanged as isize, new_line.len() as isize) as usize
    };
    after.line_to_char(line) + new_column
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
