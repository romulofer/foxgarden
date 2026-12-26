//! Shared cache-key hashing. Pulled out of `render.rs` so
//! `widget.rs`'s own per-frame caches (highlight spans, fold ranges, …) can
//! key on the same buffer/hidden-range hashes `render.rs`'s `cached_row_
//! counts` already computes, instead of each call site rolling its own.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

/// Identifies "which text is this?" for a cache key, without hashing the
/// whole document to find out.
///
/// The common case is a buffer the app owns: `fg_core::TextBuffer` already
/// tracks a revision that changes on every mutation, so an unchanged
/// document is recognized by comparing two integers. The exception is a
/// buffer built *inside* one frame from just-edited text (`shell::show`'s
/// post-edit reshape), which has no revision of its own: it gets a number no
/// other text has, as the next frame knows it by the revision it has by then.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ContentKey {
    revision: u64,
    /// 0 for the buffer itself.
    edit: u64,
}

impl ContentKey {
    /// For text that is exactly what a `TextBuffer` currently holds.
    pub fn revision(revision: u64) -> Self {
        Self {
            revision,
            edit: 0,
        }
    }

    /// For a within-frame edited copy of the buffer at `revision`.
    pub fn edited(revision: u64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self { revision, edit: NEXT.fetch_add(1, Ordering::Relaxed) }
    }
}

pub fn hash_hidden(hidden: &[Range<usize>]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for range in hidden {
        range.start.hash(&mut hasher);
        range.end.hash(&mut hasher);
    }
    hasher.finish()
}
