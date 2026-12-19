//! The edits a server only gives for an accepted completion item when asked
//! (`completionItem/resolve`): typescript-language-server's `import` for a
//! name from another file. The item goes into the buffer at once; its edits
//! follow when the reply lands, with whatever was typed meanwhile left alone.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::lsp_client::ResponseError;

/// A `completionItem/resolve` in flight.
pub struct PendingResolve {
    path: PathBuf,
    /// The buffer up to the accepted word. The server counts its edits from
    /// the text it knew, so they are only good while this part is unchanged.
    before_word: String,
    rx: Receiver<Result<serde_json::Value, ResponseError>>,
}

/// A buffer with an accepted item's late edits in it.
#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedEdit {
    pub new_text: String,
    /// Where the edits end in the old text, and how many characters they add
    /// to it (negative when they remove some).
    edits_end: usize,
    added: isize,
}

impl ResolvedEdit {
    /// Where char `offset` of the old text is in the new one.
    pub fn map_offset(&self, offset: usize) -> usize {
        if offset >= self.edits_end { offset.saturating_add_signed(self.added) } else { offset }
    }
}

impl PendingResolve {
    pub fn new(path: &Path, before_word: &str, rx: Receiver<Result<serde_json::Value, ResponseError>>) -> Self {
        Self {
            path: path.to_path_buf(),
            before_word: before_word.to_string(),
            rx,
        }
    }
}

/// Takes the reply out of `pending` once it has landed, if it is for `path`,
/// as an edit of `text` (that file's buffer now). `None` while there is no
/// reply, and for one with nothing to apply: no edits, an edit past the
/// accepted word, or text before the word that has changed since.
pub fn take_resolved(pending: &mut Option<PendingResolve>, path: &Path, text: &str) -> Option<ResolvedEdit> {
    let reply = match pending.as_ref().filter(|p| p.path == path)?.rx.try_recv() {
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err(()),
        Ok(reply) => reply.map_err(|_| ()),
    };
    let PendingResolve { before_word, .. } = pending.take()?;
    let item: lsp_types::CompletionItem = serde_json::from_value(reply.ok()?).ok()?;
    let edits = item.additional_text_edits.filter(|edits| !edits.is_empty())?;
    if !text.starts_with(&before_word) {
        return None;
    }
    let mut edits_end = 0;
    for edit in &edits {
        edits_end = edits_end.max(crate::lsp_state::utf16_range_to_bytes(text, edit.range)?.end);
    }
    if edits_end > before_word.len() {
        return None;
    }
    let new_text = crate::workspace_edit::apply_text_edits(text, &edits).ok()?;
    Some(ResolvedEdit {
        edits_end: text[..edits_end].chars().count(),
        added: new_text.chars().count() as isize - text.chars().count() as isize,
        new_text,
    })
}

#[cfg(test)]
#[path = "completion_resolve_test.rs"]
mod completion_resolve_test;
