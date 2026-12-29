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

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::collections::btree_map::Entry;
use std::path::{Path, PathBuf};

use fg_core::{EditorState, LineEnding};
use fg_i18n::t;
use ropey::Rope;

use crate::lsp_state::{file_uri, uri_to_path, utf16_range_to_bytes};
use crate::panels::tabs;
use syntax::IncrementalParser;

/// Applies every file `edit` names, returning the number of files changed
/// (`0` for a real edit with nothing in it — not an error). See
/// `edits_by_file`'s own doc comment for the `document_changes`-vs-
/// `changes` precedence and what's silently skipped; `Err` only for a real
/// failure applying an edit the server *did* send (a file that couldn't be
/// read or written, or a range that no longer fits the file's current
/// text), for the caller to surface through `last_error`. Nothing is changed
/// then: a symbol renamed in half of its files is worse than one not renamed.
pub(crate) fn apply(
    ctx: &egui::Context,
    edit: lsp_types::WorkspaceEdit,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
) -> Result<usize, String> {
    if moves_files(&edit) {
        return Err(t().errors.edit_moves_files.to_string());
    }
    let mut planned: BTreeMap<PathBuf, Planned> = BTreeMap::new();
    for (path, edits) in edits_by_file(&edit) {
        let path = as_opened(path, state);
        let of_file = |err: String| format!("{}: {err}", path.display());
        let plan = match planned.entry(path.clone()) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(free) => free.insert(Planned::read(&path, state).map_err(of_file)?),
        };
        plan.new = apply_text_edits(&plan.new, &edits).map_err(of_file)?;
    }
    write_planned(ctx, planned, state, parsers)
}

/// A file's text as it was read, and what is to become of it.
#[derive(Debug, Clone)]
pub(crate) struct Change {
    pub path: PathBuf,
    pub old: String,
    pub new: String,
}

/// Whether each file still has the text that its change was made from.
pub(crate) fn check_unchanged(changes: &[Change], state: &EditorState) -> Result<(), String> {
    for change in changes {
        let now = Planned::read(&change.path, state).map_err(|err| format!("{}: {err}", change.path.display()))?;
        if now.old != change.old {
            return Err(t().errors.rename_text_changed.to_string());
        }
    }
    Ok(())
}

/// Writes all `changes`, or none.
pub(crate) fn write_all(ctx: &egui::Context, changes: &[Change], state: &mut EditorState, parsers: &mut [Option<IncrementalParser>]) -> Result<usize, String> {
    let mut planned = BTreeMap::new();
    for change in changes {
        let plan = Planned::read(&change.path, state).map_err(|err| format!("{}: {err}", change.path.display()))?;
        planned.insert(change.path.clone(), Planned { new: change.new.clone(), ..plan });
    }
    write_planned(ctx, planned, state, parsers)
}

fn write_planned(
    ctx: &egui::Context,
    planned: BTreeMap<PathBuf, Planned>,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
) -> Result<usize, String> {
    // The files on disk first: writing one may fail, a tab cannot.
    let (in_tabs, on_disk): (Vec<_>, Vec<_>) = planned.iter().partition(|(path, _)| state.find_tab(path).is_some());
    for (done, (path, plan)) in on_disk.iter().enumerate() {
        if let Err(err) = plan.write(path, &plan.new) {
            for (path, plan) in &on_disk[..done] {
                let _ = plan.write(path, &plan.old);
            }
            return Err(format!("{}: {err}", path.display()));
        }
    }
    for (path, plan) in in_tabs {
        rewrite_file(ctx, path, state, parsers, |_| Ok(plan.new.clone()))?;
    }
    Ok(planned.len())
}

/// What is to become of a file.
struct Planned {
    old: String,
    new: String,
    /// What to end the lines of a file on disk with; `None` for one that ends
    /// them in both ways, whose text is left as it is.
    line_ending: Option<LineEnding>,
}

impl Planned {
    fn read(path: &Path, state: &EditorState) -> Result<Self, String> {
        let (old, line_ending) = match state.find_tab(path) {
            Some(index) => (state.open_tabs[index].buffer.to_string(), None),
            None => read_closed(path)?,
        };
        Ok(Self { new: old.clone(), old, line_ending })
    }

    fn write(&self, path: &Path, text: &str) -> std::io::Result<()> {
        write_closed(path, text, self.line_ending)
    }
}

/// The text of a file without a tab, and what its lines end with where they
/// all end alike.
pub(crate) fn read_closed(path: &Path) -> Result<(String, Option<LineEnding>), String> {
    let text = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    Ok(match LineEnding::of_all(&text) {
        Some(line_ending) => (fg_core::with_lf(text), Some(line_ending)),
        None => (text, None),
    })
}

fn write_closed(path: &Path, text: &str, line_ending: Option<LineEnding>) -> std::io::Result<()> {
    let text = line_ending.map_or(Cow::Borrowed(text), |line_ending| line_ending.written(text));
    fg_core::write_atomically(path, text.as_bytes())
}

/// Whether `edit` also creates, renames or deletes files, which we do not
/// tell servers that we can.
fn moves_files(edit: &lsp_types::WorkspaceEdit) -> bool {
    let Some(lsp_types::DocumentChanges::Operations(operations)) = &edit.document_changes else { return false };
    operations.iter().any(|operation| matches!(operation, lsp_types::DocumentChangeOperation::Op(_)))
}

/// Collects a `WorkspaceEdit`'s own per-file edit lists — `document_
/// changes` takes precedence when present, per the LSP spec's own stated
/// preference; `changes` is the fallback for a server that only ever fills
/// that field. A location this app can't resolve a real path for
/// (`uri_to_path` returning `None`) is dropped, same best-effort degrade
/// every other LSP decode path here already has.
fn edits_by_file(edit: &lsp_types::WorkspaceEdit) -> Vec<(PathBuf, Vec<lsp_types::TextEdit>)> {
    let document_edits: Option<Vec<&lsp_types::TextDocumentEdit>> = match &edit.document_changes {
        Some(lsp_types::DocumentChanges::Edits(edits)) => Some(edits.iter().collect()),
        Some(lsp_types::DocumentChanges::Operations(operations)) => {
            let edits = operations.iter().filter_map(|operation| match operation {
                lsp_types::DocumentChangeOperation::Edit(edit) => Some(edit),
                lsp_types::DocumentChangeOperation::Op(_) => None,
            });
            Some(edits.collect())
        }
        None => None,
    };
    if let Some(document_edits) = document_edits {
        return document_edits
            .into_iter()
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

/// The files whose text `edit` changes, those with a tab by the tab's path.
pub(crate) fn files_of(edit: &lsp_types::WorkspaceEdit, state: &EditorState) -> HashSet<PathBuf> {
    edits_by_file(edit).into_iter().map(|(path, _)| as_opened(path, state)).collect()
}

/// The path of the tab that shows the file at `path`, else `path`. A server
/// names the real path, and the project may be open through a link or, on
/// Windows, a short name (`RUNNER~1`): changed under its tab, the file would
/// not be what the tab shows.
fn as_opened(path: PathBuf, state: &EditorState) -> PathBuf {
    if state.find_tab(&path).is_some() {
        return path;
    }
    let is_it = |tab: &Path| file_uri(tab).ok().and_then(|uri| uri_to_path(&uri)).as_ref() == Some(&path);
    let tab = state.open_tabs.iter().find(|doc| is_it(&doc.path)).map(|doc| doc.path.clone());
    tab.unwrap_or(path)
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

/// Rewrites `path` with what `change` makes of its current text: its open
/// tab's buffer (an undo step, left dirty like anything the user types) if it
/// has one, else the file on disk. `Ok(false)` when `change` left the text as it was. Find in files'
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
        let (text, line_ending) = read_closed(path)?;
        let new_text = change(&text)?;
        if new_text == text {
            return Ok(false);
        }
        write_closed(path, &new_text, line_ending).map_err(|err| err.to_string())?;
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
