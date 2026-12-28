//! The virtualized editor's **undo/redo stack** (`PLAN.md` Track 19) — state the
//! private `egui::TextEdit` used to own, now ours (which also simplifies the
//! Ctrl+Z/menu-item plumbing: undo is a direct call, no synthesized key event).
//! Pure and frame-free, so the coalescing rule is table-tested.
//!
//! Coalescing: a *run* of same-kind edits (typing char after char, or
//! backspacing char after char) collapses to a single undo step, matching what
//! every editor does — one Ctrl+Z undoes the whole word you just typed, not one
//! letter. Any other edit kind, a caret move, or a switch between typing and
//! deleting starts a fresh step.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use super::input::Caret;

/// A restorable editor state — the buffer text plus where the caret was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub text: String,
    pub caret: Caret,
}

/// What kind of edit produced a checkpoint, for coalescing. Consecutive
/// `Typing` (or consecutive `Deleting`) checkpoints merge into one undo step;
/// `Other` (paste, multi-line transform, a caret move between edits) never
/// coalesces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Deleting,
    Other,
}

/// Snapshots, the newest on top. Only the top one is kept whole: of each other
/// the text that differs from the one above it is. Whole copies would cost the
/// size of the file at every step.
#[derive(Clone, Default)]
struct Stack {
    top: Option<(Arc<str>, Caret)>,
    /// A `VecDeque` for dropping the oldest one in no time.
    below: VecDeque<Below>,
}

/// A snapshot as what it has in place of `replaced` of the text above it.
#[derive(Clone)]
struct Below {
    replaced: Range<usize>,
    text: Arc<str>,
    caret: Caret,
}

impl Stack {
    fn push(&mut self, snapshot: Snapshot) {
        if let Some((text, caret)) = self.top.take() {
            let edit = syntax::diff_edit(&snapshot.text, &text);
            self.below.push_back(Below {
                replaced: edit.start_byte..edit.old_end_byte,
                text: text[edit.start_byte..edit.new_end_byte].into(),
                caret,
            });
        }
        self.top = Some((snapshot.text.into(), snapshot.caret));
    }

    fn pop(&mut self) -> Option<Snapshot> {
        let (text, caret) = self.top.take()?;
        self.top = self.below.pop_back().map(|below| {
            let (start, end) = (&text[..below.replaced.start], &text[below.replaced.end..]);
            ([start, &below.text, end].concat().into(), below.caret)
        });
        Some(Snapshot { text: text.to_string(), caret })
    }

    fn len(&self) -> usize {
        self.below.len() + usize::from(self.top.is_some())
    }
}

#[derive(Clone)]
pub struct History {
    // Behind `Arc`s, since the `ShellState` that holds this is cloned every
    // frame: only a frame that changes the history copies the stacks.
    past: Arc<Stack>,
    future: Arc<Stack>,
    /// Kind of the most recent checkpoint's run, for the coalescing decision;
    /// cleared by undo/redo so the next edit always starts a fresh step.
    last_kind: Option<EditKind>,
    cap: usize,
}

impl Default for History {
    fn default() -> Self {
        Self {
            past: Arc::default(),
            future: Arc::default(),
            last_kind: None,
            cap: 500,
        }
    }
}

impl History {
    /// Records the pre-edit state as a potential undo target, unless it
    /// coalesces with the previous same-kind run. Call **before** applying the
    /// edit, passing the state as it stands right now (which is what undo will
    /// restore to). Clears the redo stack — a new edit forks history.
    pub fn checkpoint(&mut self, before: Snapshot, kind: EditKind) {
        let coalesce = kind != EditKind::Other && self.last_kind == Some(kind);
        if !coalesce {
            let past = Arc::make_mut(&mut self.past);
            past.push(before);
            if past.len() > self.cap {
                past.below.pop_front();
            }
        }
        if self.future.len() > 0 {
            self.future = Arc::default();
        }
        self.last_kind = Some(kind);
    }

    /// Undoes one step: returns the state to restore to, and stashes `current`
    /// for redo. `None` when there's nothing to undo.
    pub fn undo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let restored = Arc::make_mut(&mut self.past).pop()?;
        Arc::make_mut(&mut self.future).push(current);
        self.last_kind = None; // next edit starts a fresh run
        Some(restored)
    }

    /// Redoes one step: returns the state to restore to, and stashes `current`
    /// back onto the undo stack. `None` when there's nothing to redo.
    pub fn redo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let restored = Arc::make_mut(&mut self.future).pop()?;
        Arc::make_mut(&mut self.past).push(current);
        self.last_kind = None;
        Some(restored)
    }

    /// Forces the next `checkpoint` to start a fresh (non-coalesced) step —
    /// call on a caret move or selection change between edits, so typing after
    /// clicking elsewhere doesn't merge into the previous run.
    pub fn break_run(&mut self) {
        self.last_kind = None;
    }
}

#[cfg(test)]
mod history_test;
