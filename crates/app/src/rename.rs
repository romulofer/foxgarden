//! Rename symbol (`PLAN.md` Track 20 Phase 7): once `widgets::editor::
//! rename::RenameBox` hands a confirmed `(char_offset, new_name)` back to
//! `app.rs`, this module fires `textDocument/rename`, decodes the
//! server's reply (a `WorkspaceEdit`), and rewrites every file it names —
//! an open tab's own live buffer for one that's open, straight to disk
//! for one that isn't (the actual per-file application is `crate::
//! workspace_edit::apply`, shared with `widgets::editor::code_action`'s
//! own picked quick-fix edit — Track 15). No UI of its own; `app.rs`
//! surfaces a failure through its existing `last_error` the same way
//! every other fallible background op here already does.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::{Document, EditorState};
use fg_i18n::t;

use crate::lsp_client::ResponseError;
use crate::lsp_state::LspState;
use syntax::IncrementalParser;

/// The rename that waits for its reply. One slot, not one per tab: it is asked
/// for where the caret is in the focused tab.
#[derive(Default)]
pub struct RenameState {
    asked: Option<Asked>,
}

struct Asked {
    /// `None` where no server could be asked.
    rx: Option<Receiver<Result<serde_json::Value, ResponseError>>>,
    /// The open tabs' texts, by their versions, that the reply's positions are in.
    versions: HashMap<PathBuf, i32>,
}

impl RenameState {
    /// Whether a reply, which comes on another thread, is waited for.
    pub fn wants_repaint(&self) -> bool {
        self.asked.is_some()
    }

    /// Asks for the name at `char_offset` of tab `index` to be changed to
    /// `new_name`, in place of what was asked before.
    pub fn request(&mut self, state: &mut EditorState, index: usize, char_offset: usize, new_name: &str, lsp: &mut LspState) {
        let doc = &mut state.open_tabs[index];
        let byte_offset = doc.buffer.char_to_byte(char_offset);
        let rx = lsp.request_rename(doc, byte_offset, new_name);
        let versions = state.open_tabs.iter().map(|doc| (doc.path.clone(), doc.lsp_version)).collect();
        self.asked = Some(Asked { rx, versions });
    }

    /// Applies the reply to every file it names once it is there. `Some` only
    /// then: `Ok` with the number of files changed, `Err` with why none was.
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        parsers: &mut [Option<IncrementalParser>],
    ) -> Option<Result<usize, String>> {
        let asked = self.asked.as_ref()?;
        let reply = match asked.rx.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return None,
            Some(Ok(reply)) => reply.map_err(|err| err.message),
            None | Some(Err(TryRecvError::Disconnected)) => Err(t().errors.rename_no_server.to_string()),
        };
        let versions = self.asked.take()?.versions;
        Some(reply.and_then(|value| apply_reply(ctx, value, &versions, state, parsers)))
    }
}

/// Applies a raw `textDocument/rename` reply, unless one of the files it
/// changes was edited since: its positions are those of the text before.
fn apply_reply(
    ctx: &egui::Context,
    value: serde_json::Value,
    versions: &HashMap<PathBuf, i32>,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
) -> Result<usize, String> {
    let edit: Option<lsp_types::WorkspaceEdit> = serde_json::from_value(value).map_err(|err| err.to_string())?;
    let edit = edit.unwrap_or_default();
    let is_as_asked = |doc: &Document| match versions.get(&doc.path) {
        Some(version) => *version == doc.lsp_version,
        // Opened since: the server went by the file on disk.
        None => !doc.is_dirty(),
    };
    let files = crate::workspace_edit::files_of(&edit, state);
    if !state.open_tabs.iter().filter(|doc| files.contains(&doc.path)).all(is_as_asked) {
        return Err(t().errors.rename_text_changed.to_string());
    }
    match crate::workspace_edit::apply(ctx, edit, state, parsers)? {
        0 => Err(t().errors.rename_nothing.to_string()),
        changed => Ok(changed),
    }
}

#[cfg(test)]
#[path = "rename_test.rs"]
mod rename_test;
