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
    /// Has every unsaved buffer copied into `.foxgarden/drafts/`, and the
    /// draft of anything that now matches disk deleted.
    ///
    /// Best-effort throughout: a read-only `.foxgarden/`, a full disk, a
    /// file outside the project — none of that is worth interrupting the
    /// user over, since the buffer they're typing into is unaffected. The
    /// worst case is the safety net not being there, which is where this
    /// app already was.
    pub(super) fn write_drafts(&mut self) {
        for doc in self.state.open_tabs.iter().filter(|doc| doc.is_dirty()) {
            // A draft still waiting on the restore prompt is the only copy
            // of that work.
            let is_offered = self.pending_drafts.iter().any(|draft| draft.file_path == doc.path());
            if let Some(root) = doc.project_root.as_ref().filter(|_| !is_offered) {
                self.drafts.write(root, doc.path(), &doc.buffer);
            }
        }
        self.discard_settled_drafts();
    }

    /// Deletes the draft of whatever is no longer unsaved in a tab. Left to
    /// the next `write_drafts`, it would outlive an editor closed right after
    /// saving, and be offered in place of the newer file.
    pub(super) fn discard_settled_drafts(&mut self) {
        let open_tabs = &self.state.open_tabs;
        self.drafts.keep_only(|path| open_tabs.iter().any(|doc| doc.path() == path && doc.is_dirty()));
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

        let outcome = show_modal(ui, "restore_drafts", &msg::unsaved_work_found(names.len()), Some(()), |ui, ()| {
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
        // Dismissed without an answer: nothing is lost, and it is asked again
        // the next time the project is opened.
        if !restore && !discard {
            return;
        }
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
                        if let Some(root) = root {
                            self.drafts.restored(root, draft.file_path);
                        }
                    }
                    None => continue,
                }
            } else if let Some(root) = root {
                // Declined: the draft has served its
                // purpose and must not be offered again next launch.
                let _ = fg_core::discard_draft(&root, &draft.file_path);
            }
        }
    }
}
