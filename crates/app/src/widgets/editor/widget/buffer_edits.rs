//! Writes to a file's buffer, with what has to follow each.

use fg_core::Document;
use syntax::IncrementalParser;

use super::navigation::editor_id;
use crate::widgets::editor::text_area::edited_rope;
use crate::widgets::editor::{breakpoint_gutter, text_area};

/// Commits `new_text` as `doc`'s buffer and brings `parser` (if any) back in
/// sync with it via the incremental diff-and-reparse path: compute the edit
/// between `old_text` and `new_text`, reparse, refresh diagnostics from the
/// result. Every path in `show` that produces a new full-text snapshot from
/// an old one — multi-cursor edits, plain typing, `Ctrl+J`, wrap-selection —
/// needs this exact sequence, so it's centralized here rather than repeated
/// at each call site (repetition that's exactly how a future edit path
/// could forget the reparse step and silently drift out of sync, the same
/// bug `save_tab` in `panels::tabs` had before it started reusing this
/// pattern too).
///
/// Also records `old_text` as an undo step on the editor `widget_id`
/// (`text_area::record_edit`): these edits are made here rather than by the
/// text area's own input handling, so its undo history would otherwise never
/// hear of them and Ctrl+Z would skip straight past a comment toggle, a
/// joined line or a moved line to whatever was typed before it. The one
/// caller that must not record is the text area's own output, which it has
/// already checkpointed itself (`write_edit`).
pub(in crate::widgets::editor) fn apply_edit(
    ctx: &egui::Context,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &str,
    new_text: &str,
) {
    if old_text != new_text {
        text_area::record_edit(ctx, widget_id, old_text);
    }
    write_edit(doc, parser, old_text, new_text);
}

/// `apply_edit` without the undo step, for an edit the text area already
/// recorded: the text it produced from typed input, undo and redo included.
pub(super) fn write_edit(doc: &mut Document, parser: &mut Option<IncrementalParser>, old_text: &str, new_text: &str) {
    let edit = syntax::diff_edit(old_text, new_text);
    doc.buffer.replace(edited_rope(&doc.buffer, old_text, new_text, &edit));
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    if let Some(parser) = parser.as_mut() {
        breakpoint_gutter::move_breakpoints(doc, old_text, new_text, &edit);
        parser.reparse(new_text, edit);
        doc.diagnostics = syntax::errors_to_mark(parser.tree().expect("just reparsed"), new_text, parser.language());
    }
}

/// Records `before` as an undo step in every editor pane showing `path`, for
/// an edit made to an open document from outside the editor widget (a
/// language server's rename or quick fix, a version restored from local
/// history), so Ctrl+Z in the editor puts the text back like any other edit.
/// Call it before writing the new text into the buffer.
pub fn record_undo_step(ctx: &egui::Context, path: &std::path::Path, before: &str) {
    // Two panes at most (`PLAN.md` Track 11); a pane that never showed
    // `path` has no history and `record_edit` leaves it alone.
    for pane in 0..2 {
        text_area::record_edit(ctx, editor_id(path, pane), before);
    }
}
