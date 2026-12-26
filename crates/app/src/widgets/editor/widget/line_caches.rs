//! What is worked out for each line of a file (folds, run markers, counterparts)
//! and the occurrences of a word, kept from frame to frame.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use syntax::IncrementalParser;

use crate::widgets::editor::multi_cursor;

#[derive(Clone)]
pub(super) struct CachedFolds {
    revision: u64,
    lines: Option<Range<usize>>,
    pub(super) folds: Arc<Vec<syntax::FoldRange>>,
    has_any: bool,
}

/// What can be folded on the lines of `window` (and the bytes they are at), or
/// in the whole file without one, and whether the file has anything to fold at
/// all. Cache-checking wrapper around `syntax::foldable_ranges_in`, keyed on
/// the buffer revision and those lines — folding isn't theme-dependent, unlike `highlight_spans_for`'s
/// cache. Sits *upstream* of `folding::hidden_ranges`, which further narrows
/// this against the per-tab `folded_lines` set every frame — that narrowing
/// stays uncached (small-set filtering, not a tree walk, so it was never the
/// expensive part).
pub(super) fn foldable_ranges_for(
    ui: &egui::Ui,
    widget_id: egui::Id,
    parser: Option<&IncrementalParser>,
    revision: u64,
    source: &str,
    window: Option<&(Range<usize>, Range<usize>)>,
) -> (Arc<Vec<syntax::FoldRange>>, bool) {
    let cache_id = egui::Id::new(("widget_foldable_ranges", widget_id));

    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedFolds>(cache_id))
        && cached.revision == revision
        && cached.lines.as_ref() == window.map(|(lines, _)| lines)
    {
        return (cached.folds, cached.has_any);
    }

    let parsed = parser.and_then(|p| Some((p.tree()?, p.language())));
    let all = || parsed.map(|(tree, language)| syntax::foldable_ranges(tree, source, language)).unwrap_or_default();
    let folds = Arc::new(match (window, parsed) {
        (Some((lines, bytes)), Some((tree, language))) => {
            syntax::foldable_ranges_in(tree, source, language, lines.clone(), bytes.clone())
        }
        _ => all(),
    });
    // Few files have a screen, and a hundred lines around it, without any.
    let has_any = !folds.is_empty() || (window.is_some() && !all().is_empty());
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedFolds {
                revision,
                lines: window.map(|(lines, _)| lines.clone()),
                folds: folds.clone(),
                has_any,
            },
        )
    });
    (folds, has_any)
}

#[derive(Clone)]
struct CachedMainEntries {
    revision: u64,
    entries: Arc<Vec<syntax::RunMarker>>,
}

/// Cache-checking wrapper around `syntax::main_entries` and
/// `syntax::task_markers`, keyed on the
/// buffer revision alone — same shape and same reason as
/// `foldable_ranges_for` above: it's a whole-tree walk, its answer only
/// changes when the text does, and it's read on every frame the gutter is
/// painted (which is every frame the file is on screen).
pub(super) fn main_entries_for(
    ui: &egui::Ui,
    widget_id: egui::Id,
    parser: Option<&IncrementalParser>,
    revision: u64,
    source: &str,
    path: &Path,
) -> Arc<Vec<syntax::RunMarker>> {
    let cache_id = egui::Id::new(("widget_main_entries", widget_id));

    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedMainEntries>(cache_id))
        && cached.revision == revision
    {
        return cached.entries;
    }

    // The path, not the text, says what a file compiles into (a Kotlin
    // top-level `main` in `Main.kt` is `MainKt`) and what to run.
    let mut entries = parser
        .and_then(|p| {
            p.tree()
                .map(|tree| syntax::main_entries(tree, source, p.language(), path))
        })
        .unwrap_or_default();
    entries.extend(syntax::task_markers(source, path));
    let entries = Arc::new(entries);
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedMainEntries {
                revision,
                entries: entries.clone(),
            },
        )
    });
    entries
}

#[derive(Clone)]
struct CachedCounterpartLines {
    revision: u64,
    lines: Arc<Vec<usize>>,
}

/// Cache-checking wrapper around `syntax::counterpart_lines`, keyed on the
/// buffer revision alone like `main_entries_for`: a scan of the text that
/// only changes when the text does, read on every frame the gutter is painted.
pub(super) fn counterpart_lines_for(ui: &egui::Ui, widget_id: egui::Id, revision: u64, source: &str) -> Arc<Vec<usize>> {
    let cache_id = egui::Id::new(("widget_counterpart_lines", widget_id));

    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedCounterpartLines>(cache_id))
        && cached.revision == revision
    {
        return cached.lines;
    }

    let lines = Arc::new(syntax::counterpart_lines(source));
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedCounterpartLines {
                revision,
                lines: lines.clone(),
            },
        )
    });
    lines
}

#[derive(Clone, PartialEq)]
struct OccurrenceHighlightKey {
    word: String,
    revision: u64,
}

#[derive(Clone)]
pub(super) struct CachedOccurrenceHighlights {
    key: OccurrenceHighlightKey,
    pub(super) occurrences: Arc<Vec<Range<usize>>>,
}

/// Cache-checking wrapper around
/// `multi_cursor::find_all_occurrences`, keyed on `(word, hash_rope_content(
/// &doc.buffer))` — a tighter, per-word key rather than the whole-buffer
/// cache shape §4/§5 use, since the occurrence set only ever needs
/// recomputing when either the touched word or the buffer itself changes,
/// not on every frame the cursor merely sits still on the same word (idle
/// blink frames included). `word_range_at` still runs every frame to learn
/// `word` in the first place — cheap relative to `find_all_occurrences`'
/// whole-buffer multi-match scan, and unavoidable without already knowing
/// whether the cursor moved, which is exactly what this cache is for.
pub(super) fn occurrences_for(
    ui: &egui::Ui,
    widget_id: egui::Id,
    revision: u64,
    text: &str,
    word: &str,
) -> Arc<Vec<Range<usize>>> {
    let cache_id = egui::Id::new(("widget_occurrence_highlights", widget_id));
    let key = OccurrenceHighlightKey {
        word: word.to_owned(),
        revision,
    };

    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedOccurrenceHighlights>(cache_id))
        && cached.key == key
    {
        return cached.occurrences;
    }

    let occurrences = Arc::new(multi_cursor::find_all_occurrences(text, word, true));
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedOccurrenceHighlights {
                key,
                occurrences: occurrences.clone(),
            },
        )
    });
    occurrences
}
