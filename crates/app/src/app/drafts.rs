//! Drafts of unsaved work, written now and then and offered after a crash.

use std::path::PathBuf;

use fg_core::EditorState;
use fg_i18n::{msg, t};
use ropey::Rope;
use syntax::IncrementalParser;

use super::FoxGardenApp;
use crate::panels::tabs;
use crate::widgets::modal::show_modal;

/// How often unsaved buffers are copied into `.foxgarden/drafts/`. Short
/// enough that a crash costs seconds of typing rather than an afternoon,
/// long enough that a burst of keystrokes doesn't turn into a burst of
/// writes — the drafts are a safety net, not a second save path.
pub(super) const DRAFT_INTERVAL_SECONDS: f64 = 5.0;

/// Opens `path` in a new tab (or focuses its existing tab, via
/// `EditorState::open_tab`'s own dedup), surfacing any failure through
/// `last_error`. Shared by the side panel's "open a file from the tree"
/// outcome and the recent-files quick switcher (`Ctrl+E`) — both just want
/// "open this path, tell the user if it didn't work," identically. Also
/// kicks off a `git diff` for the newly-opened tab (`PLAN.md` Track 9 Phase
/// 1's "on open" trigger) — a no-op when `diff_root` is `None` (no project
/// open). Deliberately unconditional, even when `open_tab` just focused an
/// *already*-open tab rather than truly opening a new one: cheap enough to
/// re-run, and simpler than threading a "was this actually new" flag out of
/// `EditorState::open_tab`'s own dedup just to skip it.
/// Opens `path` in a tab and hands back its index — the piece of
/// `open_path` a draft restore needs (it has to write into the buffer
/// afterwards) without the diff/error plumbing that isn't relevant when the
/// file is about to be overwritten from a draft anyway.
fn open_path_for_draft(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    path: PathBuf,
) -> Option<usize> {
    let index = state.open_tab(path).ok()?;
    if index == parsers.len() {
        let parser = tabs::open_parser_for(&mut state.open_tabs[index]);
        parsers.push(parser);
    }
    Some(index)
}

impl FoxGardenApp {
    /// What the status bar reports about the active tab: where the caret
    /// is, what the file is, how it indents, and how many problems it has.
    ///
    /// The caret lives in the editor widget's own persisted state (it is
    /// the widget, not the document, that owns a cursor), so this reads it
    /// back through `text_area::peek_caret` rather than duplicating it on
    /// `Document`. `None` when no tab is open — the bar then shows only
    /// background activity, as it always did.
    /// Performs a command picked from the palette.
    ///
    /// Anything the menus already raise as a request is routed through
    /// `menu_outcome` rather than reimplemented here, so a palette command
    /// and its menu item can't drift apart — they are literally the same
    /// code path from this point on. Only the actions that are plain state
    /// flips (panel toggles, theme) or direct calls are handled inline.
    /// Copies every unsaved buffer into `.foxgarden/drafts/`, and clears
    /// the draft of anything that now matches disk.
    ///
    /// Best-effort throughout: a read-only `.foxgarden/`, a full disk, a
    /// file outside the project — none of that is worth interrupting the
    /// user over, since the buffer they're typing into is unaffected. The
    /// worst case is the safety net not being there, which is where this
    /// app already was.
    pub(super) fn write_drafts(&mut self) {
        self.drafted.clear();
        for doc in &self.state.open_tabs {
            let Some(root) = &doc.project_root else {
                continue;
            };
            // A draft still waiting on the restore prompt is the only copy
            // of that work; its tab being clean is no reason to discard it.
            if self.pending_drafts.iter().any(|draft| draft.file_path == doc.path()) {
                continue;
            }
            if doc.is_dirty() {
                let _ = fg_core::write_draft(root, doc.path(), &doc.buffer.to_string());
                self.drafted.push((root.clone(), doc.path().to_path_buf()));
            } else {
                let _ = fg_core::discard_draft(root, doc.path());
            }
        }
    }

    /// Deletes the draft of whatever is no longer unsaved in a tab. Left to
    /// the next `write_drafts`, it would outlive an editor closed right after
    /// saving, and be offered in place of the newer file.
    pub(super) fn discard_settled_drafts(&mut self) {
        let open_tabs = &self.state.open_tabs;
        self.drafted.retain(|(root, path)| {
            let is_unsaved = open_tabs.iter().any(|doc| doc.path() == path.as_path() && doc.is_dirty());
            if !is_unsaved {
                let _ = fg_core::discard_draft(root, path);
            }
            is_unsaved
        });
    }

    /// Offers to restore whatever unsaved work the last session left
    /// behind. One prompt for all of them, not one per file: they were all
    /// lost by the same event, and answering the same question six times
    /// is its own annoyance.
    ///
    /// Restoring opens each file and puts the draft's text into its buffer
    /// *without saving* — the result is exactly the dirty tab the user had,
    /// not a decision made on their behalf about what belongs on disk.
    pub(super) fn show_draft_restore_prompt(&mut self, ui: &egui::Ui) {
        if self.pending_drafts.is_empty() {
            return;
        }
        let names: Vec<String> = self
            .pending_drafts
            .iter()
            .filter_map(|draft| draft.file_path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();

        let outcome = show_modal(ui, "restore_drafts", Some(names.len()), |ui, _| {
            ui.label(msg::unsaved_work_found(names.len()));
            ui.weak(names.join("\n"));
            ui.horizontal(|ui| {
                (
                    ui.button(t().common.restore).clicked(),
                    ui.button(t().tabs.discard).clicked(),
                )
            })
            .inner
        });

        let Some(((restore, discard), escaped)) = outcome else {
            return;
        };
        if !restore && !discard && !escaped {
            return;
        }
        let drafts = std::mem::take(&mut self.pending_drafts);
        for draft in drafts {
            let root = self.state.project.as_ref().map(|project| project.root.clone());
            if restore {
                match open_path_for_draft(&mut self.state, &mut self.parsers, draft.file_path.clone()) {
                    Some(index) => {
                        let doc = &mut self.state.open_tabs[index];
                        doc.buffer.replace(Rope::from_str(&draft.content));
                        doc.lsp_version += 1;
                        doc.lsp_sync_pending = true;
                        self.parsers[index] = tabs::open_parser_for(doc);
                        self.drafted.extend(root.map(|root| (root, draft.file_path)));
                    }
                    None => continue,
                }
            } else if let Some(root) = root {
                // Declined (or dismissed): the draft has served its
                // purpose and must not be offered again next launch.
                let _ = fg_core::discard_draft(&root, &draft.file_path);
            }
        }
    }
}
