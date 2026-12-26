//! Shared `WorkspaceEdit` application (`PLAN.md` Track 20 Phase 7 /
//! Track 15 Phase 1): rewriting every file a `WorkspaceEdit` names — an
//! open tab's own live buffer for one that's open, straight to disk for
//! one that isn't. `crate::rename::RenameState`'s own decoded
//! `textDocument/rename` reply and `widgets::editor::code_action::
//! CodeActionGutter`'s own picked quick-fix edit both funnel through this
//! one primitive (`apply`) rather than duplicating the per-file/
//! `TextEdit`-application logic twice — this module started as
//! `rename.rs`'s own private half, extracted once a second caller
//! (Track 15) needed the exact same thing.

use std::path::{Path, PathBuf};

use fg_core::EditorState;
use ropey::Rope;

use crate::lsp_state::{uri_to_path, utf16_range_to_bytes};
use crate::panels::tabs;
use syntax::IncrementalParser;

/// Applies every file `edit` names, returning the number of files changed
/// (`0` for a real edit with nothing in it — not an error). See
/// `edits_by_file`'s own doc comment for the `document_changes`-vs-
/// `changes` precedence and what's silently skipped; `Err` only for a real
/// failure applying an edit the server *did* send (a file that couldn't be
/// read or written, or a range that no longer fits the file's current
/// text), for the caller to surface through `last_error`.
pub(crate) fn apply(
    ctx: &egui::Context,
    edit: lsp_types::WorkspaceEdit,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
) -> Result<usize, String> {
    let per_file = edits_by_file(&edit);
    let changed = per_file.len();
    for (path, edits) in per_file {
        apply_file_edits(ctx, &path, &edits, state, parsers)?;
    }
    Ok(changed)
}

/// Collects a `WorkspaceEdit`'s own per-file edit lists — `document_
/// changes` (`DocumentChanges::Edits` only; a `ResourceOp` — create/
/// rename/delete a file outright — is a real, if rare, shape a reply could
/// carry, but no server this app talks to has ever been observed sending
/// one for a plain symbol rename or quick fix, so it's skipped rather than
/// handled) takes precedence when present, per the LSP spec's own stated
/// preference; `changes` is the fallback for a server that only ever fills
/// that field. A location this app can't resolve a real path for
/// (`uri_to_path` returning `None`) is dropped, same best-effort degrade
/// every other LSP decode path here already has.
fn edits_by_file(edit: &lsp_types::WorkspaceEdit) -> Vec<(PathBuf, Vec<lsp_types::TextEdit>)> {
    if let Some(lsp_types::DocumentChanges::Edits(document_edits)) = &edit.document_changes {
        return document_edits
            .iter()
            .filter_map(|document_edit| {
                let path = uri_to_path(&document_edit.text_document.uri)?;
                let edits = document_edit.edits.iter().map(as_text_edit).collect();
                Some((path, edits))
            })
            .collect();
    }
    let Some(changes) = &edit.changes else {
        return Vec::new();
    };
    changes
        .iter()
        .filter_map(|(uri, edits)| Some((uri_to_path(uri)?, edits.clone())))
        .collect()
}

/// Every text `edit` would write, whichever file it goes to.
pub(crate) fn inserted_texts(edit: &lsp_types::WorkspaceEdit) -> Vec<String> {
    edits_by_file(edit)
        .into_iter()
        .flat_map(|(_, edits)| edits)
        .map(|edit| edit.new_text)
        .collect()
}

fn as_text_edit(edit: &lsp_types::OneOf<lsp_types::TextEdit, lsp_types::AnnotatedTextEdit>) -> lsp_types::TextEdit {
    match edit {
        lsp_types::OneOf::Left(edit) => edit.clone(),
        lsp_types::OneOf::Right(annotated) => annotated.text_edit.clone(),
    }
}

/// Applies `edits` to `path`'s own current text — its open tab's live
/// buffer if it has one (`EditorState::find_tab`), read from disk
/// otherwise — and writes the result back the matching way: into the open
/// tab (bumping `lsp_version`/`lsp_sync_pending` and getting a fresh
/// parser, the same "content changed by something other than typing"
/// sequence `app.rs`'s own `reload_tab_from_disk` already uses, though —
/// unlike that function — `saved_buffer` is deliberately left alone: this
/// is a real edit the user asked for (by confirming a rename, or picking a
/// quick fix), not a transparent resync with what's already on disk, so it
/// needs to show up as dirty, same as if they'd typed it themselves) or
/// straight to disk for a file with no open tab.
fn apply_file_edits(
    ctx: &egui::Context,
    path: &Path,
    edits: &[lsp_types::TextEdit],
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
) -> Result<(), String> {
    rewrite_file(ctx, path, state, parsers, |text| apply_text_edits(text, edits)).map(|_| ())
}

/// Rewrites `path` with what `change` makes of its current text: its open
/// tab's buffer (an undo step, left dirty) if it has one, else the file on
/// disk. `Ok(false)` when `change` left the text as it was. Find in files'
/// replace goes through here too.
pub(crate) fn rewrite_file(
    ctx: &egui::Context,
    path: &Path,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    change: impl FnOnce(&str) -> Result<String, String>,
) -> Result<bool, String> {
    if let Some(index) = state.find_tab(path) {
        let text = state.open_tabs[index].buffer.to_string();
        let new_text = change(&text)?;
        if new_text == text {
            return Ok(false);
        }
        // An undo step, like any edit the user makes: Ctrl+Z after a
        // rename or a quick fix puts this file's text back.
        crate::widgets::editor::record_undo_step(ctx, path, &text);
        let doc = &mut state.open_tabs[index];
        crate::widgets::editor::move_breakpoints(doc, &text, &new_text, &syntax::diff_edit(&text, &new_text));
        doc.buffer.replace(Rope::from_str(&new_text));
        crate::widgets::editor::follow_rewrite(ctx, doc, &text, &new_text);
        doc.lsp_version += 1;
        doc.lsp_sync_pending = true;
        parsers[index] = tabs::open_parser_for(doc);
    } else {
        let text = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
        let new_text = change(&text)?;
        if new_text == text {
            return Ok(false);
        }
        std::fs::write(path, new_text).map_err(|err| err.to_string())?;
    }
    Ok(true)
}

/// What `apply_project_fix` did to the project's file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProjectFixOutcome {
    /// It no longer needed the fix.
    Unchanged,
    Saved,
    /// Changed in a tab that already held unsaved edits, which are the
    /// user's to save.
    LeftUnsaved,
}

/// Applies an extension's quick fix to the project files it names (a
/// dependency added to `pom.xml`). The build and the servers read that file
/// from disk, so an open tab without other edits is saved as well.
pub(crate) fn apply_project_fix(
    ctx: &egui::Context,
    fix: &syntax::ProjectFix,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    last_error: &mut Option<String>,
    save_options: &fg_core::SaveOptions,
) -> Result<ProjectFixOutcome, String> {
    let Some(file) = &fix.file else {
        return Ok(ProjectFixOutcome::Unchanged);
    };
    let mut left_unsaved = false;
    for also in &fix.also {
        let part = syntax::ProjectFix { file: Some(also.clone()), also: Vec::new(), ..fix.clone() };
        let outcome = apply_project_fix(ctx, &part, state, parsers, last_error, save_options)?;
        left_unsaved |= outcome == ProjectFixOutcome::LeftUnsaved;
    }
    let open = state.find_tab(file);
    let had_edits = open.is_some_and(|index| state.open_tabs[index].is_dirty());
    let changed = rewrite_file(ctx, file, state, parsers, |text| {
        Ok(syntax::apply_project_fix(fix, text).unwrap_or_else(|| text.to_string()))
    })?;
    if !changed {
        return Ok(ProjectFixOutcome::Unchanged);
    }
    let Some(index) = open else {
        return Ok(ProjectFixOutcome::Saved);
    };
    if !had_edits {
        tabs::save_document(ctx, &mut state.open_tabs[index], &mut parsers[index], last_error, save_options);
    }
    Ok(if left_unsaved || state.open_tabs[index].is_dirty() {
        ProjectFixOutcome::LeftUnsaved
    } else {
        ProjectFixOutcome::Saved
    })
}

/// Imports `fix.import`, if it has one, into the file the problem is in. Left
/// unsaved, like any other quick fix's edit.
pub(crate) fn add_import_of(
    ctx: &egui::Context,
    fix: &syntax::ProjectFix,
    source_file: &Path,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
) -> Result<(), String> {
    let Some(name) = &fix.import else { return Ok(()) };
    let Some(index) = state.find_tab(source_file) else { return Ok(()) };
    let text = state.open_tabs[index].buffer.to_string();
    let edit = state.open_tabs[index].language.zip(parsers[index].as_ref().and_then(|parser| parser.tree()));
    let Some(edit) = edit.and_then(|(language, tree)| syntax::import_edit(tree, &text, language, name)) else {
        return Ok(());
    };
    rewrite_file(ctx, source_file, state, parsers, |text| {
        let mut text = text.to_string();
        text.insert_str(edit.byte, &edit.text);
        Ok(text)
    })
    .map(|_| ())
}

/// Applies every edit in `edits` to `text`, returning the result. Converts
/// each `TextEdit`'s own UTF-16 `Range` to a byte range against `text`
/// first, then applies furthest-in-the-file-first (`sort_by` descending on
/// `range.start`) so an earlier edit's own byte offsets never shift out
/// from under a later one still waiting to apply — the same reasoning a
/// `Vec::remove`-in-a-loop needs to go back-to-front. `TextDocumentEdit`'s
/// own doc comment (in `lsp-types` itself) already guarantees a real
/// server's edits for one file never overlap, so this never needs to
/// reconcile two edits touching the same range.
///
/// Several inserts at the *same* position are allowed, though, and LSP says
/// their order in the array is the order their text appears in. Among those
/// the later one is applied first, so each earlier one then lands in front
/// of it — a plain stable sort on the start alone would reverse them.
pub(crate) fn apply_text_edits(text: &str, edits: &[lsp_types::TextEdit]) -> Result<String, String> {
    let mut ranges: Vec<(usize, std::ops::Range<usize>, &str)> = edits
        .iter()
        .enumerate()
        .map(|(order, edit)| {
            utf16_range_to_bytes(text, edit.range)
                .map(|range| (order, range, edit.new_text.as_str()))
                .ok_or_else(|| "an edit's own range fell outside the file's current text".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    ranges.sort_by_key(|(order, range, _)| std::cmp::Reverse((range.start, *order)));
    let mut result = text.to_string();
    for (_, range, new_text) in ranges {
        result.replace_range(range, new_text);
    }
    Ok(result)
}

#[cfg(test)]
#[path = "workspace_edit_test.rs"]
mod workspace_edit_test;
