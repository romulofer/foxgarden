//! Saves files, one or all.

use std::collections::HashSet;
use std::path::PathBuf;

use fg_core::{Document, EditorState, FormatRequest};
use fg_i18n::msg;
use ropey::Rope;
use syntax::IncrementalParser;

/// Saves `doc`, then reparses it against `parser` if it has one.
/// `Document::save` may itself rewrite the buffer (trimming trailing
/// whitespace) as a side effect of saving — without a reparse afterward,
/// the existing parse tree silently drifts out of sync with what's actually
/// in `doc.buffer`, which is what made highlighting (and squiggle
/// positions) look subtly wrong immediately after a save that trimmed
/// anything. Captures the buffer's text *before* saving specifically so it
/// can reparse incrementally (`syntax::diff_edit` + `parser.reparse`, the
/// same pattern every edit path in `widgets::editor::show` already uses)
/// instead of discarding the tree and reparsing from scratch — a save only
/// ever changes a handful of trailing-whitespace bytes, not the whole file,
/// so there's no reason to pay for a full reparse just because the edit
/// came from `Document::save` instead of a keystroke. Shared by `save_tab`
/// (`Ctrl+S`/File > Save/the close-confirmation modal's "Save" button, all
/// of which look the document up by tab index first) and the editor's
/// right-click "Save" (which already has `doc`/`parser` in hand, with no
/// tab index involved at all) — neither can reintroduce the "saved without
/// reparsing at all" bug by skipping this.
pub(crate) fn save_document(
    ctx: &egui::Context,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    last_error: &mut Option<String>,
    save_options: &fg_core::SaveOptions,
) {
    let old_text = doc.buffer.to_string();
    // The extensions' save actions (`fg_extension::SaveActionContribution`)
    // go first, so the file written is the one they produce.
    if let Some(language) = parser.as_ref().map(IncrementalParser::language)
        && let Some(edited) = syntax::apply_save_actions(language, &save_options.save_actions, &old_text)
    {
        doc.buffer.replace(Rope::from_str(&edited));
        doc.lsp_version += 1;
        doc.lsp_sync_pending = true;
    }
    if let Err(err) = doc.save(save_options) {
        crate::errors::report(last_error, msg::failed_to_save(&err.to_string()));
    }
    let new_text = doc.buffer.to_string();
    if new_text == old_text {
        return;
    }
    crate::widgets::editor::follow_save(ctx, &doc.path, &old_text, &new_text);
    if let Some(parser) = parser.as_mut() {
        let edit = syntax::diff_edit(&old_text, &new_text);
        crate::widgets::editor::move_breakpoints(doc, &old_text, &new_text, &edit);
        parser.reparse(&new_text, edit);
        doc.diagnostics = syntax::errors_to_mark(parser.tree().expect("just reparsed"), &new_text, parser.language());
    }
}

/// Saves `index`'s document by tab index — the lookup `Ctrl+S`/File > Save/
/// the close-confirmation modal all need before they can call
/// `save_document`.
pub(super) fn save_tab(
    ctx: &egui::Context,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    index: usize,
    last_error: &mut Option<String>,
    save_options: &fg_core::SaveOptions,
) {
    let Some(doc) = state.open_tabs.get_mut(index) else {
        return;
    };
    let Some(parser) = parsers.get_mut(index) else {
        return;
    };
    save_document(ctx, doc, parser, last_error, save_options);
}

/// Saves the active tab's document, if any. Shared by `Ctrl+S` here and the
/// menu bar's File > Save.
pub fn save_active_tab(
    ctx: &egui::Context,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    last_error: &mut Option<String>,
    save_options: &fg_core::SaveOptions,
) {
    if let Some(active) = state.active_tab {
        save_tab(ctx, state, parsers, active, last_error, save_options);
        format_saved(&mut state.open_tabs[active], save_options);
    }
}

/// Has `doc`, which the user just saved, formatted if they want that. Not for
/// the saves the editor makes by itself (auto-save, before a run): those would
/// change the text while the user is somewhere else.
pub(crate) fn format_saved(doc: &mut Document, save_options: &fg_core::SaveOptions) {
    if save_options.format_on_save && !doc.is_dirty() {
        doc.format_request = Some(FormatRequest::Saved);
    }
}

/// File > Save All: every tab with unsaved changes. No conflict set, since the
/// user just asked for everything to be saved, unlike auto-save, which skips a
/// tab whose file changed on disk rather than silently picking a winner.
pub fn save_all_tabs(
    ctx: &egui::Context,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    last_error: &mut Option<String>,
    save_options: &fg_core::SaveOptions,
) {
    let dirty: Vec<usize> = (0..state.open_tabs.len()).filter(|index| state.open_tabs[*index].is_dirty()).collect();
    save_all_dirty_tabs(ctx, state, parsers, last_error, &HashSet::new(), save_options);
    for index in dirty {
        format_saved(&mut state.open_tabs[index], save_options);
    }
}

/// Saves every dirty open tab, in tab order, except one currently showing
/// the "changed on disk" conflict banner (`external_conflicts`) — auto-
/// saving over an unresolved conflict would silently pick "my version
/// wins" for the user instead of leaving that choice to the banner's own
/// Reload/Keep Mine (`PLAN.md` Track 6 Phase 2). Unlike `save_active_tab`,
/// not scoped to just the focused tab — auto-save's focus-loss/idle
/// triggers fire at the app level, not the tab level, so any unsaved
/// change anywhere (other than a conflicted one) should be caught.
pub fn save_all_dirty_tabs(
    ctx: &egui::Context,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    last_error: &mut Option<String>,
    external_conflicts: &HashSet<PathBuf>,
    save_options: &fg_core::SaveOptions,
) {
    for index in 0..state.open_tabs.len() {
        if state.open_tabs[index].is_dirty() && !external_conflicts.contains(state.open_tabs[index].path()) {
            save_tab(ctx, state, parsers, index, last_error, save_options);
        }
    }
}
