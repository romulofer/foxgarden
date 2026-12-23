//! The edits a server only gives for an accepted completion item when asked
//! (`completionItem/resolve`): typescript-language-server's `import` for a
//! name from another file. The item goes into the buffer at once; its edits
//! follow when the reply lands, with whatever was typed meanwhile left alone.
//! Several may be waited for: the ones still to come are counted from a text
//! without the edits that landed first, so they are moved along.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::lsp_client::ResponseError;

/// How many replies are waited for at once: some are for a file whose tab has
/// been closed since, which nobody will ask for.
const MOST_PENDING: usize = 16;

/// The `completionItem/resolve` requests in flight, in the order their items
/// were accepted.
#[derive(Default)]
pub struct PendingResolves(Vec<PendingResolve>);

/// A `completionItem/resolve` in flight.
pub struct PendingResolve {
    path: PathBuf,
    /// The buffer up to the accepted word, as the server knew it when asked:
    /// it counts its edits from there.
    asked_before_word: String,
    /// The same part with the other items' edits that went in since. The
    /// reply is only good while the buffer still starts with it.
    before_word: String,
    /// Those edits, each counted from the text the one before it left.
    applied_since: Vec<Splice>,
    rx: Receiver<Result<serde_json::Value, ResponseError>>,
}

/// `text` in place of the bytes in `range`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Splice {
    range: Range<usize>,
    text: String,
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
            asked_before_word: before_word.to_string(),
            before_word: before_word.to_string(),
            applied_since: Vec::new(),
            rx,
        }
    }

    /// The edits `reply` asks for, counted from `text`, in the order they are
    /// to be applied. `None` when they no longer fit it.
    fn splices(&self, reply: serde_json::Value, text: &str) -> Option<Vec<Splice>> {
        let item: lsp_types::CompletionItem = serde_json::from_value(reply).ok()?;
        if !text.starts_with(&self.before_word) {
            return None;
        }
        let mut splices = Vec::new();
        for edit in item.additional_text_edits? {
            let mut splice = Splice {
                range: crate::lsp_state::utf16_range_to_bytes(&self.asked_before_word, edit.range)?,
                text: edit.new_text,
            };
            // The same import, accepted twice, goes in once.
            let mut is_there = false;
            for applied in &self.applied_since {
                is_there |= *applied == splice;
                splice.range = after(&splice.range, applied)?;
            }
            if !is_there {
                splices.push(splice);
            }
        }
        // Furthest first, so that none moves the next. Of several inserts at
        // one place, the last listed goes in first and ends up last.
        splices.reverse();
        splices.sort_by_key(|splice| std::cmp::Reverse(splice.range.start));
        (!splices.is_empty()).then_some(splices)
    }

    /// Takes note of `splice`, which another item just made to the buffer.
    fn follow(&mut self, splice: &Splice) {
        // Past the word, or across its start, which the next look at the
        // buffer finds out.
        if splice.range.end <= self.before_word.len() {
            self.before_word.replace_range(splice.range.clone(), &splice.text);
            self.applied_since.push(splice.clone());
        }
    }
}

/// Where `range` is once `applied` is in the text, or `None` when that
/// replaced some of it. What goes in at the same place goes after it.
fn after(range: &Range<usize>, applied: &Splice) -> Option<Range<usize>> {
    if applied.range.end <= range.start {
        let moved = |at: usize| at - applied.range.len() + applied.text.len();
        return Some(moved(range.start)..moved(range.end));
    }
    (range.end <= applied.range.start).then(|| range.clone())
}

impl PendingResolves {
    pub fn push(&mut self, pending: PendingResolve) {
        if self.0.len() == MOST_PENDING {
            self.0.remove(0);
        }
        self.0.push(pending);
    }

    /// Takes out the first reply for `path` that has landed and still has
    /// something to apply, as an edit of `text` (that file's buffer now). One
    /// without is dropped: no edits, an edit past the accepted word, or text
    /// before the word that has changed since. The replies still awaited are
    /// brought in line with the edit, which the caller must apply.
    pub fn take_resolved(&mut self, path: &Path, text: &str) -> Option<ResolvedEdit> {
        let mut index = 0;
        while index < self.0.len() {
            let pending = &self.0[index];
            if pending.path != path {
                index += 1;
                continue;
            }
            let reply = match pending.rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => None,
                Ok(reply) => reply.ok(),
            };
            let pending = self.0.remove(index);
            if let Some(splices) = reply.and_then(|reply| pending.splices(reply, text)) {
                return Some(self.apply(path, text, &splices));
            }
        }
        None
    }

    fn apply(&mut self, path: &Path, text: &str, splices: &[Splice]) -> ResolvedEdit {
        let mut new_text = text.to_string();
        for splice in splices {
            new_text.replace_range(splice.range.clone(), &splice.text);
            for other in self.0.iter_mut().filter(|other| other.path == path) {
                other.follow(splice);
            }
        }
        let edits_end = splices.iter().map(|splice| splice.range.end).max().unwrap_or(0);
        ResolvedEdit {
            edits_end: text[..edits_end].chars().count(),
            added: new_text.chars().count() as isize - text.chars().count() as isize,
            new_text,
        }
    }
}

#[cfg(test)]
#[path = "completion_resolve_test.rs"]
mod completion_resolve_test;
