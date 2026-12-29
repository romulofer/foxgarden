//! Moves the caret of a file's editor, from anywhere.

use fg_core::Diagnostic;

use crate::widgets::editor::text_area;
use crate::widgets::editor::text_area::Caret;

/// The byte offset of the diagnostic after (or, `forward = false`, before)
/// `caret_byte`, wrapping around the ends so repeated presses cycle rather
/// than stopping at the last one. `None` only when there are no
/// diagnostics at all.
pub(super) fn neighbouring_diagnostic(diagnostics: &[&Diagnostic], caret_byte: usize, forward: bool) -> Option<usize> {
    let mut starts: Vec<usize> = diagnostics.iter().map(|d| d.range.start).collect();
    starts.sort_unstable();
    starts.dedup();
    if forward {
        starts
            .iter()
            .copied()
            .find(|&start| start > caret_byte)
            .or_else(|| starts.first().copied())
    } else {
        starts
            .iter()
            .rev()
            .copied()
            .find(|&start| start < caret_byte)
            .or_else(|| starts.last().copied())
    }
}

/// Overrides the persisted caret for the document at `path` to `char_offset`
/// and gives its widget keyboard focus — the HTTP route map's
/// jump-to-handler, and the one place outside this module
/// needs to reach into `text_area`'s otherwise-internal caret storage. Wraps
/// `text_area::set_caret`/`Caret::at` and the exact same `Id::new`
/// computation `show`'s own `widget_id` uses, so a caller (`app.rs`) never
/// needs to touch `Caret`/`text_area` — both stay `pub(super)`, reachable
/// only from within `widgets::editor` — or duplicate that `Id` computation
/// itself.
///
/// The focus request matters as much as the caret move: `shell::show`'s own
/// `has_focus` only ever becomes true from a real click/drag on the widget
/// or already having had focus last frame (see its own doc comment on read-
/// before-shape timing) — nothing about moving the persisted caret alone
/// makes a widget focused, so without this, a jump would land the cursor at
/// the right position but leave the pane looking (and behaving) unfocused,
/// e.g. no blinking caret, arrow keys not landing there. Called ahead of
/// `tabs::show`/`editor::show` in the same frame (see `app.rs`'s own call
/// site), so `ui.memory(|m| m.has_focus(id))` already sees it as focused
/// the very first time that document's widget runs this frame — no extra
/// frame of delay needed for focus, unlike the caret move itself.
pub fn jump_to(ctx: &egui::Context, path: &std::path::Path, char_offset: usize) {
    let widget_id = egui::Id::new(path.to_string_lossy().into_owned());
    text_area::set_caret(ctx, widget_id, Caret::at(char_offset));
    ctx.memory_mut(|m| m.request_focus(widget_id));
}

/// Moves the caret of `path`'s editor in `pane`, which scrolls to it. The
/// keyboard stays where it is.
pub fn place_caret(ctx: &egui::Context, path: &std::path::Path, pane: usize, char_offset: usize) {
    text_area::set_caret(ctx, editor_id(path, pane), Caret::at(char_offset));
}

/// `jump_to`, with `start..end` (chars) selected and the caret at `end`: a
/// find-in-files result arrives with its match selected.
pub fn select_range(ctx: &egui::Context, path: &std::path::Path, start: usize, end: usize) {
    jump_to(ctx, path, end);
    let widget_id = egui::Id::new(path.to_string_lossy().into_owned());
    text_area::set_caret(ctx, widget_id, Caret { primary: end, anchor: start });
}

/// Gives `path`'s editor in `pane` the keyboard focus and leaves its caret
/// where it was: `jump_to` without the caret move, for a document that is
/// already open.
pub fn focus(ctx: &egui::Context, path: &std::path::Path, pane: usize) {
    let widget_id = editor_id(path, pane);
    ctx.memory_mut(|m| m.request_focus(widget_id));
}

/// The pane showing `path` that has the keyboard focus.
pub fn focused_pane(ctx: &egui::Context, path: &std::path::Path) -> Option<usize> {
    (0..2).find(|&pane| ctx.memory(|m| m.has_focus(editor_id(path, pane))))
}

/// Removes and returns the first event in this frame's input queue matching
/// `predicate`, if any. The shared "pull one event out of the queue before
/// `TextEdit::show()` sees it" primitive behind wrap-selection's and the
/// Tab/Shift+Tab indent interception's single-event removal (see
/// `TECHNICAL_DEBT.md`'s formerly-open "two interception mechanisms" entry)
/// — factored out once a third call site needed the identical shape, rather
/// than let each new feature reinvent its own `position` + `remove`.
/// The salt `show` derives the editor widget's id from — see the comment at
/// its use in `show` for why it is a pure function of path and pane.
/// The editor widget's id for `path` in `pane`, the same one `show` uses.
pub(in crate::widgets::editor) fn editor_id(path: &std::path::Path, pane: usize) -> egui::Id {
    egui::Id::new(editor_id_salt(path, pane))
}

pub(super) fn editor_id_salt(path: &std::path::Path, pane: usize) -> String {
    if pane == 0 {
        path.to_string_lossy().into_owned()
    } else {
        format!("{}\u{0}pane{pane}", path.to_string_lossy())
    }
}
