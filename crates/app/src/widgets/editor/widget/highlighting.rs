//! Highlight spans of the lines around those on screen, kept from frame to
//! frame.

use std::ops::Range;
use std::sync::Arc;

use egui::FontId;
use fg_core::Document;
use syntax::IncrementalParser;

use crate::style::theme;
use crate::widgets::editor::text_area;
use crate::widgets::editor::text_area::HighlightSpan;

#[derive(Clone, PartialEq)]
struct HighlightSpansKey {
    revision: u64,
    /// Which slice of the document these spans cover — see
    /// `highlight_window`. Part of the key because scrolling into
    /// un-highlighted text changes the answer without changing the text.
    byte_range: Range<usize>,
    dark_mode: bool,
}

#[derive(Clone)]
pub(super) struct CachedHighlightSpans {
    key: HighlightSpansKey,
    pub(super) spans: Arc<Vec<HighlightSpan>>,
}

/// Cache-checking wrapper around
/// `compute_highlight_spans`, keyed on `(doc.buffer.revision(),
/// dark_mode)` — spans are theme-dependent, so a dark/light toggle with no
/// text change still needs a recompute. Mirrors `text_area/render.rs`'s
/// `cached_row_counts` exact key/store/invalidate shape: without this, the
/// full tree-sitter query re-ran every single frame, idle cursor-blink
/// frames included, even though the result only ever changes on an actual
/// edit or theme switch.
pub(super) fn highlight_spans_for(
    ui: &egui::Ui,
    widget_id: egui::Id,
    parser: Option<&IncrementalParser>,
    revision: u64,
    source: &str,
    byte_range: Range<usize>,
    dark_mode: bool,
) -> Arc<Vec<HighlightSpan>> {
    let cache_id = egui::Id::new(("widget_highlight_spans", widget_id));
    let key = HighlightSpansKey {
        revision,
        byte_range: byte_range.clone(),
        dark_mode,
    };

    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedHighlightSpans>(cache_id))
        && cached.key == key
    {
        return cached.spans;
    }

    let spans = Arc::new(compute_highlight_spans(parser, source, byte_range, dark_mode));
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedHighlightSpans {
                key,
                spans: spans.clone(),
            },
        )
    });
    spans
}

/// Resolves the syntax-highlighting spans for the widget's shape pass —
/// `syntax::highlight_spans` over the reparsed tree, each `Scope` resolved
/// to a concrete `Color32` via `theme::color_for_scope` right here (rather
/// than inside `text_area`, which stays decoupled from both tree-sitter and
/// theming — see `text_area::HighlightSpan`'s doc comment). Empty for a
/// language-less file or one with no tree yet, which `text_area` already
/// treats as "no highlighting, everything falls through to the plain text
/// color."
fn compute_highlight_spans(
    parser: Option<&IncrementalParser>,
    source: &str,
    byte_range: Range<usize>,
    dark_mode: bool,
) -> Vec<HighlightSpan> {
    let Some((tree, language)) = parser.and_then(|p| p.tree().map(|t| (t, p.language()))) else {
        return Vec::new();
    };
    syntax::highlight_spans_in(tree, source, language, byte_range)
        .into_iter()
        .map(|(range, scope)| HighlightSpan {
            range,
            color: theme::color_for_scope(scope, dark_mode),
        })
        .collect()
}

/// How many lines of already-highlighted text to keep on each side of the
/// viewport, so a small scroll doesn't immediately land on un-highlighted
/// text while the next query runs.
const HIGHLIGHT_MARGIN_LINES: usize = 100;

/// Line granularity the highlight window snaps to. Without it, every pixel
/// of scrolling would produce a slightly different range — a different
/// cache key, and so a fresh query per frame while dragging the scrollbar.
/// Snapping means scrolling within a block is free, and crossing one costs
/// a single query over a bounded slice. Small, since every edit costs one too.
const HIGHLIGHT_BLOCK_LINES: usize = 100;

/// The lines that `highlight_spans_for` should highlight this frame, and the
/// bytes they are at: the visible lines, widened by `HIGHLIGHT_MARGIN_LINES` and snapped outward
/// to `HIGHLIGHT_BLOCK_LINES` boundaries. Falls back to the whole document
/// when the viewport can't be estimated (see `text_area::
/// visible_line_window`), which is exactly the old behavior.
pub(super) fn highlight_window(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &Document,
    font_id: &FontId,
    word_wrap: bool,
    hidden: &[Range<usize>],
    source: &str,
) -> (Range<usize>, Range<usize>) {
    let total_lines = doc.buffer.len_lines().max(1);
    let Some(lines) = text_area::visible_line_window(ui, widget_id, font_id, word_wrap, hidden, total_lines) else {
        return (0..total_lines, 0..source.len());
    };

    let first = lines.start.saturating_sub(HIGHLIGHT_MARGIN_LINES) / HIGHLIGHT_BLOCK_LINES * HIGHLIGHT_BLOCK_LINES;
    let last = (lines.end + HIGHLIGHT_MARGIN_LINES)
        .div_ceil(HIGHLIGHT_BLOCK_LINES)
        .saturating_mul(HIGHLIGHT_BLOCK_LINES)
        .min(total_lines);

    let start = doc.buffer.line_to_byte(first.min(total_lines));
    let end = if last >= total_lines {
        source.len()
    } else {
        doc.buffer.line_to_byte(last)
    };
    (first..last, start..end.max(start))
}
