use fg_i18n::{msg, t};
use std::cell::{OnceCell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Event, FontId, Key};
use fg_core::{Diagnostic, Document, Language, Project};
use fg_extension::{CallTarget, TypeLibrary};
use ropey::Rope;
use syntax::{FreeMember, GivenValue, IncrementalParser, MemberKind, MemberStep, MemberView, ReceiverType, StepKind, Tree, TypeMember, Visibility};

use super::auto_edit::{
    CaseConversion, apply_auto_indent, apply_auto_pair, apply_auto_pair_delete, convert_selection_case,
    current_line_range, duplicate_line, indent_selected_lines, is_pairable, join_lines, out_of_arguments, move_lines_down, move_lines_up,
    smart_home_target, sort_lines, toggle_line_comments, unique_lines, wrap_selection,
};
use super::breakpoint_gutter;
use super::code_action::{self, CodeActionGutter};
use super::codegen::{
    self, AccessorKind, GenerateAccessorsDialog, GenerateMethodDialog, GenerateMethodKind, OverrideMethodDialog,
    generate_accessors, insert_at_class_end, insert_doc_stubs,
};
use super::completion::{CompletionItem, CompletionKind, CompletionState, insert_completion};
use super::name_completion::Names;
use super::context_menu;
#[cfg(test)]
use super::context_menu::synthetic_shortcut;
use super::coverage_gutter;
use super::diff_gutter;
use super::folding;
use super::function_types::FunctionTypes;
use super::hover::HoverState;
use super::multi_cursor::{self, MultiEditOp};
use super::parameter_info::{self, ParameterInfoState};
use super::painting::{
    paint_blame_annotation, paint_bracket_match, paint_diagnostic_ruler, paint_diagnostics, paint_extra_selections,
    paint_indent_guides, paint_line_numbers, paint_occurrence_highlights, paint_paused_line_highlight,
    paint_sticky_scroll, paint_whitespace,
};
use super::peek::PeekState;
use super::references::FindReferencesState;
use super::rename::RenameBox;
use super::counterpart_gutter;
use super::run_gutter::{self, RunRequest};
use super::import_completion;
use super::config_completion;
use super::path_completion;
use super::templates::{self, UserTemplates, expand, find_expansion, word_before_cursor};
use super::text_area::{self, Caret, HighlightSpan};
use super::text_offset::{byte_to_char, char_to_byte};
use crate::shortcut;
use crate::free_members::FreeMembers;
use crate::goto_definition::GotoDefinitionState;
use crate::style::fonts::EditorFont;
use crate::style::indent::IndentSettings;
use crate::style::theme;
use crate::style::view::ViewSettings;

/// The one-shot "the user asked for this on the frame it was clicked"
/// requests the Tools/Edit menus raise for the editor to act on.
///
/// A struct rather than five positional parameters (`Option<CaseConversion>`
/// followed by four bare `bool`s) because that run of same-typed arguments
/// was silently mis-threadable: swapping "sort lines" for "unique lines" at
/// any of the ~50 call sites — production or test — compiles cleanly and
/// runs the wrong transform. Named fields make the mistake impossible, and
/// `Default` means a caller that wants none of them says so once.
#[derive(Clone, Copy, Default)]
pub struct EditorRequests {
    pub case_conversion: Option<CaseConversion>,
    pub sort_lines: bool,
    pub unique_lines: bool,
    /// Tools > Generate Doc Comment.
    pub doc_comment: bool,
    pub fold_all: bool,
    pub expand_all: bool,
    /// Tools > Find… / Replace…: opens the find bar, which `panels::tabs`
    /// draws before `show`; `show` itself ignores it.
    pub find: Option<super::find::FindMode>,
}

/// Persisted (via `egui::Context`'s per-frame-surviving temp storage, same
/// mechanism `CachedLayout` above uses) across `Ctrl+W`/`Ctrl+Shift+W`
/// presses: `history` is every selection expand has grown *from*, most
/// recent last, so shrink can restore exactly the one expand just grew out
/// of rather than independently recomputing a smaller node (which could
/// land on a different, same-size candidate than where the user just was).
/// `last_applied` is whichever selection expand/shrink itself last set —
/// compared against the actual current selection each press to detect an
/// unrelated change in between (a click, an edit, arrow-key navigation)
/// that should invalidate `history` rather than let a stale shrink target
/// silently apply.
#[derive(Clone, Default)]
struct SelectionExpandState {
    history: Vec<Range<usize>>,
    last_applied: Option<Range<usize>>,
}

/// Horizontal breathing room on each side of the line-number gutter's
/// digits, so they don't crowd the window edge or the text they precede.
const GUTTER_PADDING: f32 = 8.0;

/// Most enclosing scopes sticky scroll pins at once — matches VSCode's default
/// `stickyScroll.maxLineCount`. Deep nesting keeps the *outermost* scopes,
/// since losing the outer context (which class/method am I in) is more
/// disorienting than losing an inner block header.
const STICKY_MAX_DEPTH: usize = 5;

/// Given the enclosing-scope header line indices (outermost-first, as
/// `syntax::enclosing_scope_starts` returns them once mapped from bytes to
/// lines) and the current top visible line, picks which headers sticky scroll
/// actually pins: only those **strictly above** the viewport top — a scope
/// whose own header is still on screen doesn't need pinning — capped at
/// `max_depth`, keeping the outermost (the front of the list). Pure and
/// tree-free so it's unit-testable without a frame, the same split
/// `selection.rs` uses to test its Range bookkeeping apart from the tree walk.
fn sticky_headers_to_pin(scope_lines: &[usize], top_line: usize, max_depth: usize) -> Vec<usize> {
    scope_lines
        .iter()
        .copied()
        .filter(|&line| line < top_line)
        .take(max_depth)
        .collect()
}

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
struct CachedHighlightSpans {
    key: HighlightSpansKey,
    spans: Arc<Vec<HighlightSpan>>,
}

/// Cache-checking wrapper around
/// `compute_highlight_spans`, keyed on `(doc.buffer.revision(),
/// dark_mode)` — spans are theme-dependent, so a dark/light toggle with no
/// text change still needs a recompute. Mirrors `text_area/render.rs`'s
/// `cached_row_counts` exact key/store/invalidate shape: without this, the
/// full tree-sitter query re-ran every single frame, idle cursor-blink
/// frames included, even though the result only ever changes on an actual
/// edit or theme switch.
fn highlight_spans_for(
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

/// The byte offset of the diagnostic after (or, `forward = false`, before)
/// `caret_byte`, wrapping around the ends so repeated presses cycle rather
/// than stopping at the last one. `None` only when there are no
/// diagnostics at all.
fn neighbouring_diagnostic(diagnostics: &[&Diagnostic], caret_byte: usize, forward: bool) -> Option<usize> {
    let mut starts: Vec<usize> = diagnostics.iter().map(|d| d.range.start).collect();
    starts.sort_unstable();
    starts.dedup();
    if forward {
        starts
            .iter()
            .copied()
            .find(|&start| start > caret_byte)
            .or_else(|| starts.first().copied())
    } else {
        starts
            .iter()
            .rev()
            .copied()
            .find(|&start| start < caret_byte)
            .or_else(|| starts.last().copied())
    }
}

/// How many lines of already-highlighted text to keep on each side of the
/// viewport, so a small scroll doesn't immediately land on un-highlighted
/// text while the next query runs.
const HIGHLIGHT_MARGIN_LINES: usize = 200;

/// Line granularity the highlight window snaps to. Without it, every pixel
/// of scrolling would produce a slightly different range — a different
/// cache key, and so a fresh query per frame while dragging the scrollbar.
/// Snapping means scrolling within a block is free, and crossing one costs
/// a single query over a bounded slice.
const HIGHLIGHT_BLOCK_LINES: usize = 500;

/// The byte range `highlight_spans_for` should highlight this frame: the
/// visible lines, widened by `HIGHLIGHT_MARGIN_LINES` and snapped outward
/// to `HIGHLIGHT_BLOCK_LINES` boundaries. Falls back to the whole document
/// when the viewport can't be estimated (see `text_area::
/// visible_line_window`), which is exactly the old behavior.
fn highlight_window(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &Document,
    font_id: &FontId,
    word_wrap: bool,
    hidden: &[Range<usize>],
    source: &str,
) -> Range<usize> {
    let total_lines = doc.buffer.len_lines().max(1);
    let Some(lines) = text_area::visible_line_window(ui, widget_id, font_id, word_wrap, hidden, total_lines) else {
        return 0..source.len();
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
    start..end.max(start)
}

#[derive(Clone)]
struct CachedFolds {
    revision: u64,
    folds: Arc<Vec<syntax::FoldRange>>,
}

/// Cache-checking wrapper around
/// `syntax::foldable_ranges`, keyed on `hash_rope_content(&doc.buffer)`
/// alone — folding isn't theme-dependent, unlike `highlight_spans_for`'s
/// cache. Sits *upstream* of `folding::hidden_ranges`, which further narrows
/// this against the per-tab `folded_lines` set every frame — that narrowing
/// stays uncached (small-set filtering, not a tree walk, so it was never the
/// expensive part).
fn foldable_ranges_for(
    ui: &egui::Ui,
    widget_id: egui::Id,
    parser: Option<&IncrementalParser>,
    revision: u64,
    source: &str,
) -> Arc<Vec<syntax::FoldRange>> {
    let cache_id = egui::Id::new(("widget_foldable_ranges", widget_id));

    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedFolds>(cache_id))
        && cached.revision == revision
    {
        return cached.folds;
    }

    let folds = parser
        .and_then(|p| p.tree().map(|tree| syntax::foldable_ranges(tree, source, p.language())))
        .unwrap_or_default();
    let folds = Arc::new(folds);
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedFolds {
                revision,
                folds: folds.clone(),
            },
        )
    });
    folds
}

#[derive(Clone)]
struct CachedMainEntries {
    revision: u64,
    entries: Arc<Vec<syntax::RunMarker>>,
}

/// Cache-checking wrapper around `syntax::main_entries`, keyed on the
/// buffer revision alone — same shape and same reason as
/// `foldable_ranges_for` above: it's a whole-tree walk, its answer only
/// changes when the text does, and it's read on every frame the gutter is
/// painted (which is every frame the file is on screen).
fn main_entries_for(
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
    let entries = parser
        .and_then(|p| {
            p.tree()
                .map(|tree| syntax::main_entries(tree, source, p.language(), path))
        })
        .unwrap_or_default();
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
fn counterpart_lines_for(ui: &egui::Ui, widget_id: egui::Id, revision: u64, source: &str) -> Arc<Vec<usize>> {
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
struct CachedOccurrenceHighlights {
    key: OccurrenceHighlightKey,
    occurrences: Arc<Vec<Range<usize>>>,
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
fn occurrences_for(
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

/// Commits `new_text` as `doc`'s buffer and brings `parser` (if any) back in
/// sync with it via the incremental diff-and-reparse path: compute the edit
/// between `old_text` and `new_text`, reparse, refresh diagnostics from the
/// result. Every path in `show` that produces a new full-text snapshot from
/// an old one — multi-cursor edits, plain typing, `Ctrl+J`, wrap-selection —
/// needs this exact sequence, so it's centralized here rather than repeated
/// at each call site (repetition that's exactly how a future edit path
/// could forget the reparse step and silently drift out of sync, the same
/// bug `save_tab` in `panels::tabs` had before it started reusing this
/// pattern too).
///
/// Also records `old_text` as an undo step on the editor `widget_id`
/// (`text_area::record_edit`): these edits are made here rather than by the
/// text area's own input handling, so its undo history would otherwise never
/// hear of them and Ctrl+Z would skip straight past a comment toggle, a
/// joined line or a moved line to whatever was typed before it. The one
/// caller that must not record is the text area's own output, which it has
/// already checkpointed itself (`write_edit`).
pub(super) fn apply_edit(
    ctx: &egui::Context,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &str,
    new_text: &str,
) {
    if old_text != new_text {
        text_area::record_edit(ctx, widget_id, old_text);
    }
    write_edit(doc, parser, old_text, new_text);
}

/// `apply_edit` without the undo step, for an edit the text area already
/// recorded: the text it produced from typed input, undo and redo included.
fn write_edit(doc: &mut Document, parser: &mut Option<IncrementalParser>, old_text: &str, new_text: &str) {
    doc.buffer.replace(Rope::from_str(new_text));
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    if let Some(parser) = parser.as_mut() {
        let edit = syntax::diff_edit(old_text, new_text);
        breakpoint_gutter::move_breakpoints(doc, old_text, new_text, &edit);
        parser.reparse(new_text, edit);
        doc.diagnostics = syntax::syntax_errors(parser.tree().expect("just reparsed"));
    }
}

/// Whether `event` could mutate the buffer if left in the queue — either via
/// egui's own built-in `TextEdit` editing (typed text, paste, cut,
/// `Backspace`/`Delete`/`Tab`/`Enter`, the emacs-style `Ctrl+H`/`K`/`U`
/// deletions, undo/redo on `Z`/`Y`) or via one of this file's own
/// shortcut-triggered edits (`Ctrl+J` join, `Ctrl+Shift+G` generate,
/// `Ctrl+Shift+U`/`L` case conversion, `Ctrl+/` comment toggle, `Alt+↑`/`↓`
/// move/duplicate line). Deliberately an allowlist of *keys* that get
/// blocked outright rather than an attempt to replicate every modifier
/// condition each mutating path actually checks — simpler to keep correct
/// as new shortcuts are added, and none of these keys are needed for
/// read-only navigation (arrows, Home/End, PageUp/Down, Escape, and
/// pointer/scroll events are untouched, since they're not `Event::Key` at
/// all).
///
/// `Key::W` is deliberately *not* in this list even though bare `Ctrl+W` is
/// also one of egui's built-in emacs-style deletions (`check_for_mutating_
/// key_press`'s "delete previous word") — `show`'s own `Ctrl+W`/`Ctrl+Shift+
/// W` semantic-selection expand/shrink always consumes that event itself
/// before `TextEdit::show()` ever sees it (regardless of `doc.read_only`,
/// the same as `Ctrl+D` staying available on a read-only file), so it never
/// reaches egui's mutating handling to strip in the first place.
fn is_mutating_event(event: &Event) -> bool {
    match event {
        Event::Text(_) | Event::Paste(_) | Event::Cut => true,
        Event::Key {
            key: Key::ArrowUp | Key::ArrowDown,
            pressed: true,
            modifiers,
            ..
        } if modifiers.alt => true,
        Event::Key { key, pressed: true, .. } => matches!(
            key,
            Key::Backspace
                | Key::Delete
                | Key::Tab
                | Key::Enter
                | Key::H
                | Key::K
                | Key::U
                | Key::L
                | Key::Y
                | Key::Z
                | Key::J
                | Key::G
                | Key::Slash
        ),
        _ => false,
    }
}

/// Drops every mutating event (`is_mutating_event`) from this frame's queue
/// — `doc.read_only`'s entire enforcement mechanism, see `show`'s call site.
fn strip_mutating_events(ui: &egui::Ui) {
    ui.input_mut(|i| i.events.retain(|e| !is_mutating_event(e)));
}

/// Renders `doc`'s buffer as an editable text area, keeping `parser`'s
/// incremental tree in sync with edits.
/// `parser` is `None` for files with no recognized language (anything other
/// than `.java`/`.kt`) — such files still open and edit normally, they just
/// get plain rendering and no diagnostics; auto-pair/auto-indent/multi-cursor
/// are language-agnostic and keep working regardless.
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is independently threaded editor-frame state, not a bundle waiting to be a struct — see TECHNICAL_DEBT.md #5 (the 'splitting widget.rs further' entry) for why bundling into a struct isn't a clear win here, and context_menu::show_context_menu's own allowance for the same shape"
)]
pub fn show(
    ui: &mut egui::Ui,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    // Which editor pane this render is for (`PLAN.md` Track 11): `0` is the
    // only pane when unsplit and the left pane when split; `1` is the right
    // pane. Folded into the widget id so the same file open in both panes gets
    // independent caret/scroll/undo state instead of sharing one.
    pane: usize,
    editor_font: EditorFont,
    font_size: f32,
    indent_settings: IndentSettings,
    view_settings: ViewSettings,
    generate_request: Option<AccessorKind>,
    generate_dialog: &mut Option<GenerateAccessorsDialog>,
    generate_method_request: Option<GenerateMethodKind>,
    generate_method_dialog: &mut Option<GenerateMethodDialog>,
    project: Option<&Project>,
    override_method_request: bool,
    override_method_dialog: &mut Option<OverrideMethodDialog>,
    completion: &mut Option<CompletionState>,
    hover: &mut HoverState,
    parameter_info: &mut ParameterInfoState,
    goto_definition: &mut GotoDefinitionState,
    peek: &mut PeekState,
    requests: EditorRequests,
    last_error: &mut Option<String>,
    pending_input: &mut Vec<Event>,
    cached_clipboard_text: &mut Option<String>,
    custom_templates: &UserTemplates,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    lsp: &mut crate::lsp_state::LspState,
    find_references: &mut FindReferencesState,
    rename_box: &mut RenameBox,
    code_action_gutter: &mut CodeActionGutter,
    debug_state: &crate::debug_state::DebugState,
    save_options: &fg_core::SaveOptions,
    // Set to the entry point whose ▶ was clicked this frame, for the caller
    // to turn into a real run — an out-parameter for the same reason
    // `last_error` is one: this function already returns nothing and has
    // several other "tell the caller what the user did" channels of exactly
    // this shape.
    run_request: &mut Option<RunRequest>,
    // Set to the 0-based line whose expect/actual marker was clicked this
    // frame, for the caller to jump from.
    counterpart_request: &mut Option<usize>,
) {
    // Undo/Redo/Select All from the right-click menu (below) can't be
    // driven directly — they're handled entirely *inside* egui's own
    // `TextEdit::show()`, in response to real input events, and that
    // widget's undo history is private state with no other API to trigger
    // it. A click queues the matching key event into `pending_input`
    // instead; since a fresh `InputState` is rebuilt from the platform's
    // raw input every frame (nothing pushed into it survives on its own),
    // draining the queue back in *before* `TextEdit::show()` runs below —
    // right here, at the top of the very next frame after the click — is
    // what makes the queued event arrive as genuine input for that frame,
    // one frame later than a click on anything else in the menu. That's
    // imperceptible, and it means Ctrl+Z and the menu item share the exact
    // same undo stack instead of risking two that quietly disagree.
    // Every shortcut this function intercepts acts on this editor's persisted
    // caret, which exists whether or not the editor has keyboard focus. So
    // while it doesn't, this frame's keyboard events are set aside for the
    // whole call and handed back when it returns (`KeyboardStash`'s drop):
    // without that, Tab typed into the terminal indented the open file,
    // Alt+Up there swapped its lines, and a read-only editor's stripping
    // below swallowed the keystrokes before the terminal ever saw them.
    let _keyboard_stash = KeyboardStash::unless_focused(ui, egui::Id::new(editor_id_salt(&doc.path, pane)));

    if !pending_input.is_empty() {
        let events = std::mem::take(pending_input);
        ui.ctx().input_mut(|i| i.events.extend(events));
    }

    // `doc.read_only` blocks every edit path below in one place, rather than
    // adding an individual guard at each of them: stripping the mutating
    // events out of this frame's queue up front means every one of this
    // file's own shortcut interceptions (which all key off specific events
    // still being present in that queue) and `TextEdit::show()`'s own
    // built-in editing both simply find nothing to act on. Read-only
    // navigation — arrow keys, Home/End, PageUp/Down, Escape, click-to-
    // position, drag-to-select, scrolling, Copy, Ctrl+D occurrence select —
    // is untouched, since none of those events are in the blocked set.
    // Deliberately not done via `TextEdit::interactive(false)`: that egui
    // builtin also disables selection entirely ("you cannot interact with
    // the text (neither edit or select it)"), which would break exactly the
    // read-only browsing this feature is meant to still allow.
    if doc.read_only {
        strip_mutating_events(ui);
        // A read-only file can't accept the popup's own insertion anyway
        // — same "no point offering an edit this file can't take" reasoning
        // `generate_request`/`override_method_request` already apply below.
        *completion = None;
    }
    let generate_request = if doc.read_only { None } else { generate_request };
    let generate_method_request = if doc.read_only { None } else { generate_method_request };
    let override_method_request = !doc.read_only && override_method_request;
    let case_conversion_request = if doc.read_only { None } else { requests.case_conversion };
    let sort_lines_request = requests.sort_lines;
    let unique_lines_request = requests.unique_lines;
    let doc_comment_request = !doc.read_only && requests.doc_comment;
    let fold_all_request = requests.fold_all;
    let expand_all_request = requests.expand_all;

    // Mutable: the wrap-selection interception below may replace it with an
    // already-edited version *before* `TextEdit::show()` ever runs, so
    // everything downstream (the layouter's highlighting, the
    // `response.changed()` diff) sees the post-wrap text as its baseline
    // rather than redoing (or fighting with) the edit egui would otherwise
    // apply on its own. Every interception below that produces a new text
    // reassigns this same binding (never a separate copy — a review found
    // two `String`s kept in permanent lockstep here, one of them dead
    // weight), so it's always this frame's current buffer content by the
    // time anything downstream reads it.
    let mut old_text = doc.buffer.to_string();
    // A stable id (rather than the default position-based auto id) keeps
    // this widget's identity — and thus its cursor/selection state — tied
    // to the document, not to where `show` happens to be called from in the
    // ui tree; it also lets tests request focus deterministically. Set via
    // `.id(widget_id)` below, not `.id_salt(id_salt)`: the latter still
    // combines the salt with whichever `Ui` calls `.show()`
    // (`ui.make_persistent_id`), so it silently changes if `show`'s
    // internals end up calling the builder through a different nested
    // `Ui` than before (as happened when the line-number gutter moved the
    // `TextEdit` inside a `ui.horizontal` one level deeper) — the opposite
    // of the position-independence this comment claims. `Id::new` is a
    // pure hash of the salt with no `Ui` involved, so it actually holds.
    // Pane 0 keeps the bare-path id so `jump_to`/`set_caret` (which target the
    // primary pane) still resolve to it and a single-pane editor's persisted
    // caret is byte-for-byte unchanged; a second pane on the same file gets a
    // distinct id (a NUL separator can't collide with any real path byte) so
    // the two panes don't share one caret/scroll/undo history.
    let id_salt = editor_id_salt(&doc.path, pane);
    let widget_id = egui::Id::new(&id_salt);

    // A click outside the editor ends multi-cursor mode only once it is over
    // and left no menu open (see where the flag is set below): a menu command
    // must still see the carets it was chosen for. Generate Doc Comment is the
    // one that acts on all of them; the others act on the primary alone.
    let collapse_after_click = widget_id.with("collapse_after_click");
    if ui.data(|d| d.get_temp::<bool>(collapse_after_click)).is_some() {
        let click_is_over = !egui::Popup::is_any_open(ui.ctx()) && !ui.input(|i| i.pointer.any_down());
        let single_cursor_command = generate_request.is_some()
            || generate_method_request.is_some()
            || override_method_request
            || case_conversion_request.is_some()
            || sort_lines_request
            || unique_lines_request;
        if !doc_comment_request && (click_is_over || single_cursor_command) {
            doc.extra_selections.clear();
        }
        if doc_comment_request || doc.extra_selections.is_empty() {
            ui.data_mut(|d| d.remove::<bool>(collapse_after_click));
        }
    }

    let multi_cursor_active_at_start = !doc.extra_selections.is_empty();

    // `text_area::set_caret` only takes effect on the *next* `show`, so
    // every path below that wants to override the widget's post-frame
    // caret/selection just records the target here, and a single
    // `set_caret` call happens at the very end — the same "collect, apply
    // once" shape `TextEditState::store`'s once-per-frame constraint used
    // to force.
    let mut manual_caret: Option<Caret> = None;

    // The imports of completion items accepted a moment ago, when their server
    // only gives them on request. Applied ahead of everything else this frame,
    // with every caret moved along, so typing goes on where it was.
    while !doc.read_only
        && let Some(resolved) = lsp.take_resolved_completion(&doc.path, &old_text)
    {
        apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &resolved.new_text);
        for pane in 0..2 {
            text_area::map_caret(ui.ctx(), editor_id(&doc.path, pane), |offset| resolved.map_offset(offset));
        }
        for selection in &mut doc.extra_selections {
            *selection = resolved.map_offset(selection.start)..resolved.map_offset(selection.end);
        }
        // A popup opened since counts from the old text; the next character
        // typed opens it again.
        *completion = None;
        old_text = resolved.new_text;
    }

    // `Ctrl+Space` force-opens word-completion regardless of how many
    // identifier characters are already typed — for
    // suggestions after just one character, or after moving the cursor back
    // into an existing word. Anchored at `word_before_cursor`'s *start*,
    // not the raw cursor position, so whatever's already been typed of the
    // current word still acts as the initial filter prefix instead of every
    // candidate showing unfiltered.
    if !multi_cursor_active_at_start && !doc.read_only {
        let ctrl_space_pressed = ui.input(|i| shortcut::pressed(i, Key::Space, |held| held.command && !held.shift));
        let ctrl_space_caret = ctrl_space_pressed
            .then(|| text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.primary))
            .flatten()
            .filter(|&cursor_char| {
                let cursor_byte = char_to_byte(&old_text, cursor_char);
                completion.as_ref().is_none_or(|state| state.is_only_waiting(&old_text, cursor_byte))
            });
        // Inside an import's path string the folder's entries are what
        // makes sense, not the buffer's words.
        let path_popup = ctrl_space_caret.and_then(|cursor_char| {
            let tree = parser.as_ref().and_then(|p| p.tree())?;
            path_completion::popup_at(doc.language?, tree, &old_text, char_to_byte(&old_text, cursor_char), &doc.path)
        });
        if let Some(popup) = path_popup {
            *completion = popup;
        } else if let Some(cursor_char) = ctrl_space_caret {
            let cursor_byte = char_to_byte(&old_text, cursor_char);
            let site = completion_site_at(doc.language, parser, &old_text, cursor_byte);
            *completion = site
                .filter(|site| site.server_only)
                .and_then(|site| server_popup(doc, lsp, site.word_start, cursor_byte))
                .or_else(|| {
                    let anchor_byte = completion_word_start(site, &old_text, cursor_char);
                    let current_run = &old_text[anchor_byte..cursor_byte];
                    let mut state = word_popup(&old_text, anchor_byte, current_run, doc.language, parser, custom_templates);
                    state.ask_server(doc, lsp, cursor_byte, crate::lsp_state::CompletionTrigger::Typing);
                    follow_names(&mut state, doc, parser, project, lsp, config_properties, &old_text, cursor_byte);
                    Some(state)
                });
        }
    }

    // Escape closes the completion popup first when both are open.
    if completion.is_none()
        && parameter_info.is_visible_in(widget_id)
        && take_event(ui, |e| matches!(e, Event::Key { key: Key::Escape, pressed: true, .. })).is_some()
    {
        parameter_info.clear();
    }
    let mut opens_parameter_info =
        !multi_cursor_active_at_start && ui.input(|i| shortcut::pressed(i, Key::Space, |held| held.command && held.shift));

    // The keys of the open quick-fix picker, before anything else sees them.
    if code_action_gutter.is_picking() {
        let is_picker_key = |e: &Event| {
            let Event::Key { key, pressed: true, modifiers, .. } = e else { return false };
            modifiers.is_none() && matches!(key, Key::ArrowUp | Key::ArrowDown | Key::Enter | Key::Tab | Key::Escape)
        };
        if let Some(Event::Key { key, .. }) = take_event(ui, is_picker_key) {
            code_action_gutter.press(key);
        }
    }

    // Completion popup lifecycle: while open, Enter/Tab/
    // ArrowUp/ArrowDown/Escape must be consumed here, before `text_area::
    // show_interactive` runs (and before every other Tab-consuming block
    // below it, in particular the live-template interception at
    // `widget.rs:586-610`-ish) — same "intercept before the widget's own
    // default" shape that block already establishes for Tab specifically,
    // just running earlier so this popup always wins the same keystroke.
    if !multi_cursor_active_at_start
        && let Some(state) = completion.as_mut()
        && let Some(cursor_char) = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.primary)
    {
        let cursor_byte = char_to_byte(&old_text, cursor_char);

        // Cursor backed up before the anchor (backspacing past the `.`/
        // word-start that opened the popup, or a left-arrow) — the popup's
        // own filter slice would go out of range, so this closes it rather
        // than let anything below try to read `old_text[anchor..cursor]`
        // with `cursor < anchor`. A cursor that's moved *forward* off the
        // anchor's line entirely (e.g. an unrelated click) is a known,
        // narrow gap this simple check doesn't catch — see the
        // "moved off the thing being edited" close rule, which this
        // approximates rather than fully implements.
        //
        // A popup still waiting for its server shows nothing, so the keys
        // meant for a list go on to the editor; Escape closes it all the same.
        let is_escape = |e: &Event| matches!(e, Event::Key { key: Key::Escape, pressed: true, .. });
        let is_popup_key = |e: &Event| {
            is_escape(e) || matches!(e, Event::Key { key: Key::ArrowUp | Key::ArrowDown, pressed: true, .. })
        };
        let left_the_word = cursor_byte < state.anchor_byte();
        let shows_nothing = !left_the_word
            && ui.input(|i| i.events.iter().any(is_popup_key))
            && state.visible(&old_text, cursor_byte).is_empty();
        let closed_by_anchor_or_escape = left_the_word
            || if shows_nothing { ui.input(|i| i.events.iter().any(is_escape)) } else { take_event(ui, is_escape).is_some() };

        if closed_by_anchor_or_escape {
            *completion = None;
        } else if !shows_nothing {
            let arrow_key = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    Event::Key {
                        key: key @ (Key::ArrowUp | Key::ArrowDown),
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.is_none() => Some(*key),
                    _ => None,
                })
            });

            if let Some(key) = arrow_key {
                let removed = take_event(
                    ui,
                    |e| matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.is_none()),
                );
                if removed.is_some() {
                    let visible_len = state.visible(&old_text, cursor_byte).len();
                    state.move_selection(if key == Key::ArrowDown { 1 } else { -1 }, visible_len);
                }
            } else {
                let accept_key = ui.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        Event::Key {
                            key: key @ (Key::Enter | Key::Tab),
                            pressed: true,
                            modifiers,
                            ..
                        } if modifiers.is_none() => Some(*key),
                        _ => None,
                    })
                });

                if let Some(key) = accept_key {
                    let mut reopened = None;
                    let anchor_byte = state.anchor_byte();
                    let selected_item = state
                        .visible(&old_text, cursor_byte)
                        .get(state.selected())
                        .map(|item| (*item).clone());

                    if let Some(item) = selected_item {
                        let anchor_char = byte_to_char(&old_text, anchor_byte);
                        let cursor_char = byte_to_char(&old_text, cursor_byte);

                        // `Template` candidates don't go through
                        // `insert_completion` at all — they call
                        // `templates::expand` directly, exactly like the
                        // Tab-trigger path below, since that function
                        // already handles multi-line bodies and the
                        // `${cursor}` marker. A trigger
                        // whose body has since disappeared (a custom
                        // template edited away mid-session) is a silent
                        // no-op rather than an error.
                        let expansion = if item.kind == CompletionKind::Template {
                            let (language_templates, language_custom) =
                                language_template_tables(doc.language, custom_templates);
                            let global = templates::global_templates();
                            find_expansion(
                                &[language_custom, &custom_templates.global],
                                &[&language_templates, &global],
                                &item.label,
                            )
                            .map(|body| expand(&old_text, anchor_char..cursor_char, body))
                        } else if item.import.is_some() {
                            // Accepting an annotation, or a function that
                            // extends the type, also inserts a
                            // matching `import`, if the file doesn't
                            // already have one — computed against the
                            // *pre*-completion `old_text`/`tree` (see
                            // `apply_with_import`'s own doc comment for why
                            // that's the safe coordinate space to splice
                            // against).
                            let (completed_text, cursor_after_label) =
                                insert_completion(&old_text, anchor_char, cursor_char, &item);
                            match (doc.language, parser.as_ref().and_then(|p| p.tree())) {
                                (Some(language), Some(tree)) => Some(import_completion::apply_with_import(
                                    &old_text,
                                    tree,
                                    language,
                                    &item,
                                    anchor_byte,
                                    completed_text,
                                    cursor_after_label,
                                )),
                                _ => Some((completed_text, cursor_after_label)),
                            }
                        } else {
                            if let Some(unresolved) = state.unresolved(&item) {
                                lsp.resolve_completion(doc, unresolved, &old_text[..anchor_byte]);
                            }
                            Some(state.accept(&old_text, cursor_byte, &item))
                        };
                        let asks_again = state.asks_again(&item);
                        // Enter on a word typed in full is a new line, unless
                        // the server may still send its import.
                        let changes_nothing = expansion.as_ref().is_some_and(|(text, caret)| *text == old_text && *caret == cursor_char);
                        let may_import = item.kind != CompletionKind::Keyword && state.unresolved(&item).is_some();
                        if key == Key::Tab || !changes_nothing || asks_again || may_import {
                            take_event(
                                ui,
                                |e| matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.is_none()),
                            );
                        }

                        if let Some((new_text, new_cursor_char)) = expansion {
                            apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &new_text);
                            manual_caret = Some(Caret::at(new_cursor_char));
                            old_text = new_text;
                            // A function accepted: its arguments come next.
                            opens_parameter_info |= old_text[..char_to_byte(&old_text, new_cursor_char)].ends_with('(');
                            // A folder accepted in a path string goes on to
                            // list what is inside it.
                            if item.kind == CompletionKind::Folder {
                                reopened = parser.as_ref().and_then(|p| p.tree()).zip(doc.language).and_then(
                                    |(tree, language)| {
                                        path_completion::popup_at(
                                            language,
                                            tree,
                                            &old_text,
                                            char_to_byte(&old_text, new_cursor_char),
                                            &doc.path,
                                        )
                                        .flatten()
                                    },
                                );
                            } else if asks_again {
                                // An attribute or a property just inserted:
                                // go on to its values.
                                let cursor_byte = char_to_byte(&old_text, new_cursor_char);
                                let word_start = completion_site_at(doc.language, parser, &old_text, cursor_byte)
                                    .map_or(cursor_byte, |site| site.word_start);
                                reopened = server_popup(doc, lsp, word_start, cursor_byte);
                            }
                        }
                    }
                    // Either way — accepted, or nothing left to accept
                    // (the filtered list emptied out since the last
                    // frame's paint) — Enter/Tab is done with the popup.
                    *completion = reopened;
                }
            }
        }
    }

    // While extra (Ctrl+D) cursors are active, an editing keystroke must
    // land at every active cursor at once, not just the one the widget's own
    // single-cursor editing would edit alone. This reads the *persisted*
    // selection and applies the edit manually *before* the widget's own
    // `show` runs — the same pre-apply timing wrap-selection and the indent
    // interception below use — so this frame already renders the fully
    // multi-edited result instead of a stale one needing a follow-up
    // `request_repaint()`. (A previous version of this function applied the
    // edit *after* `show()`, off the post-frame cursor, and ate a stale
    // frame; see the resolved entry in `TECHNICAL_DEBT.md` for why that was
    // debt worth fixing rather than a style difference from wrap-selection.)
    // `doc.extra_selections` only ever becomes non-empty via a prior
    // `Ctrl+D` frame, so by the time `multi_cursor_active_at_start` is true
    // here, a persisted caret from that prior frame is always expected to
    // exist.
    if multi_cursor_active_at_start {
        let primary_range = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range());

        if let Some(primary_range) = primary_range {
            let intercepted_events = ui.input_mut(|i| {
                let matched: Vec<Event> = i.events.iter().filter(|e| is_multi_edit_event(e)).cloned().collect();
                i.events.retain(|e| !is_multi_edit_event(e));
                matched
            });

            if !intercepted_events.is_empty() {
                let op = multi_edit_op_from_events(&intercepted_events);
                let mut selections = Vec::with_capacity(1 + doc.extra_selections.len());
                selections.push(primary_range.start..primary_range.end);
                selections.extend(doc.extra_selections.iter().cloned());

                let (new_text, new_cursors) = multi_cursor::apply_multi_edit(&old_text, &selections, &op);

                apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &new_text);
                manual_caret = Some(Caret::at(new_cursors[0]));
                // A cursor folded into another selection comes back sharing
                // its position; keep one cursor per position.
                let mut extras: Vec<usize> = new_cursors[1..].iter().copied().filter(|&c| c != new_cursors[0]).collect();
                extras.sort_unstable();
                extras.dedup();
                doc.extra_selections = extras.into_iter().map(|c| c..c).collect();
                old_text = new_text;
            }
        }
    }

    // Typing a bracket/quote while a selection is active should wrap the
    // selected text in it, not replace it the way egui's `TextEdit` does by
    // default. That default has already happened by the time a post-edit
    // diff could see it (the same technique `apply_auto_pair`/
    // `apply_auto_indent` use below) — the selected text egui deleted is
    // just gone from `text` at that point. So this reads the *persisted*
    // selection from before this frame's `TextEdit::show()` call instead,
    // and — if it's non-empty and the next queued keystroke is a single
    // pairable character — intercepts that event and applies the wrap
    // manually, the same "pull it out of the queue before `TextEdit` sees
    // it" approach the multi-cursor interception above uses. Skipped
    // whenever multi-cursor is active: wrapping is a single-selection
    // concept, and the primary selection's meaning while `Ctrl+D` extras
    // exist is already spoken for by the multi-edit path above.
    if !multi_cursor_active_at_start {
        // Cheap check first: only load the persisted caret (a `ctx.data`
        // mutex lock + hashmap probe + struct clone) on the frames where
        // there's actually a candidate keystroke queued — not on every
        // idle/mouse-only/arrow-key frame the editor is visible.
        let has_candidate_keystroke = ui.input(|i| i.events.iter().any(|e| single_pairable_char(e).is_some()));

        if has_candidate_keystroke {
            let prior_selection = text_area::peek_caret(ui.ctx(), widget_id)
                .map(|c| c.range())
                .filter(|range| !range.is_empty());

            if let Some(range) = prior_selection {
                let opener = take_event(ui, |e| single_pairable_char(e).is_some())
                    .map(|e| single_pairable_char(&e).expect("matched above"));

                if let Some(opener) = opener
                    && let Some((wrapped, sel_start, sel_end)) =
                        wrap_selection(&old_text, range.start, range.end, opener)
                {
                    apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &wrapped);
                    manual_caret = Some(Caret {
                        primary: sel_end,
                        anchor: sel_start,
                    });
                    old_text = wrapped;
                }
            }
        }
    }

    // Tab/Shift+Tab while a selection is active should indent/dedent every
    // line the selection touches, not replace the selection the way egui's
    // `TextEdit` does by default (see `indent_selected_lines`'s doc comment:
    // egui deletes the *entire* selection first, then for Shift+Tab dedents
    // only the single line the resulting cursor lands on). Same
    // pull-it-out-of-the-queue-before-`TextEdit`-sees-it approach as the
    // wrap-selection interception above, and skipped for the same reason
    // whenever multi-cursor is active.
    //
    // Plain Tab with *no* selection is handled here too, for two things:
    // live-template expansion (a trigger word like "sout" completing into
    // its snippet), and — in "spaces" mode — indentation. egui's own
    // `TextEdit` (a `.code_editor()`, which sets `lock_focus`) inserts a
    // literal `\t` for a bare Tab keypress, which would silently ignore
    // both a matched template and an `indent_settings.use_tabs == false`
    // choice. A template match is checked (and, if found, wins) regardless
    // of `use_tabs` — expansion is orthogonal to indentation style — so
    // only the *indentation* half of this is skipped once `use_tabs` is
    // set (a literal tab already *is* that setting's unit, so egui's
    // default is exactly right there and needs no interception). Shift+Tab
    // with no selection dedents just the current line (below), via
    // `indent_selected_lines`'s existing collapsed-range support — this
    // used to be left to "egui's own no-selection handling," but egui has
    // none, so it was silently a no-op until fixed here.
    if !multi_cursor_active_at_start {
        let tab_pressed = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Key {
                        key: Key::Tab,
                        pressed: true,
                        ..
                    }
                )
            })
        });

        if tab_pressed {
            let prior_selection = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range());
            let dedent = ui.input(|i| shortcut::pressed(i, Key::Tab, |held| held.shift));

            if let Some(range) = prior_selection {
                if !range.is_empty() {
                    let removed = take_event(ui, |e| {
                        matches!(
                            e,
                            Event::Key {
                                key: Key::Tab,
                                pressed: true,
                                ..
                            }
                        )
                    });

                    if removed.is_some() {
                        let (indented, sel_start, sel_end) =
                            indent_selected_lines(&old_text, range.start, range.end, dedent, indent_settings);
                        apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &indented);
                        manual_caret = Some(Caret {
                            primary: sel_end,
                            anchor: sel_start,
                        });
                        old_text = indented;
                    }
                } else if dedent {
                    let removed = take_event(ui, |e| {
                        matches!(
                            e,
                            Event::Key {
                                key: Key::Tab,
                                pressed: true,
                                ..
                            }
                        )
                    });

                    if removed.is_some() {
                        let (dedented, _, new_cursor) =
                            indent_selected_lines(&old_text, range.start, range.start, true, indent_settings);
                        apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &dedented);
                        manual_caret = Some(Caret::at(new_cursor));
                        old_text = dedented;
                    }
                } else {
                    let word_range = word_before_cursor(&old_text, range.start);
                    let word_start_byte = char_to_byte(&old_text, word_range.start);
                    let word_end_byte = char_to_byte(&old_text, word_range.end);
                    let (language_templates, language_custom) =
                        language_template_tables(doc.language, custom_templates);
                    // `templates::global_templates`/`custom_templates.global` are
                    // included unconditionally, even for a file with no
                    // recognized language at all — a global trigger like `pipe`
                    // expands the same way everywhere, language-specific tables
                    // included or not.
                    let global = templates::global_templates();
                    let template_body = find_expansion(
                        &[language_custom, &custom_templates.global],
                        &[&language_templates, &global],
                        &old_text[word_start_byte..word_end_byte],
                    );

                    let into_lambda = if template_body.is_none() { out_of_arguments(&old_text, range.start) } else { None };
                    if into_lambda.is_some() || template_body.is_some() || !indent_settings.use_tabs {
                        let removed = take_event(ui, |e| {
                            matches!(
                                e,
                                Event::Key {
                                    key: Key::Tab,
                                    pressed: true,
                                    ..
                                }
                            )
                        });

                        if removed.is_some() {
                            let (new_full_text, new_cursor) = if let Some(body) = template_body {
                                expand(&old_text, word_range, body)
                            } else if let Some(into_lambda) = into_lambda {
                                into_lambda
                            } else {
                                let unit = indent_settings.unit();
                                let byte = char_to_byte(&old_text, range.start);
                                let inserted = format!("{}{unit}{}", &old_text[..byte], &old_text[byte..]);
                                (inserted, range.start + unit.chars().count())
                            };
                            apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &new_full_text);
                            manual_caret = Some(Caret::at(new_cursor));
                            old_text = new_full_text;
                        }
                    }
                }
            }
        }
    }

    // Alt+ArrowUp/Down move the selected lines (the current one, when nothing
    // is selected) up/down; Alt+Shift+ArrowUp/Down duplicate the current line
    // (inserted below, cursor landing on the original for Up or the duplicate
    // for Down — matching a widely-used editor convention). Pre-apply, same interception shape as Tab above: egui's
    // own `TextEdit` would otherwise also move/extend-select the cursor
    // via its native arrow-key handling this same frame, competing with
    // this transform.
    if !multi_cursor_active_at_start {
        let alt_arrow = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key {
                    key: key @ (Key::ArrowUp | Key::ArrowDown),
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.alt => Some((*key, modifiers.shift)),
                _ => None,
            })
        });

        if let Some((key, shift)) = alt_arrow
            && let Some(Caret { primary, anchor }) = text_area::peek_caret(ui.ctx(), widget_id)
        {
            let removed = take_event(
                ui,
                |e| matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.alt && modifiers.shift == shift),
            );

            if removed.is_some() {
                let outcome = match (key, shift) {
                    (Key::ArrowUp, false) => move_lines_up(&old_text, anchor, primary),
                    (Key::ArrowDown, false) => move_lines_down(&old_text, anchor, primary),
                    (Key::ArrowUp, true) => {
                        let (duplicated, _) = duplicate_line(&old_text, primary);
                        Some((duplicated, primary, primary))
                    }
                    (Key::ArrowDown, true) => {
                        let (duplicated, cursor_on_duplicate) = duplicate_line(&old_text, primary);
                        Some((duplicated, cursor_on_duplicate, cursor_on_duplicate))
                    }
                    _ => None,
                };
                if let Some((new_full_text, anchor, primary)) = outcome {
                    apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &new_full_text);
                    manual_caret = Some(Caret { primary, anchor });
                    old_text = new_full_text;
                }
            }
        }
    }

    // Home/Shift+Home: "smart home" — jump to the line's first non-
    // whitespace character, or column 0 if the cursor is already there
    // (see `smart_home_target`'s doc comment for the exact toggle rule).
    // Pre-apply, same interception shape as Tab/Alt+Arrow above: egui's own
    // `TextEdit` would otherwise move the cursor to column 0 unconditionally
    // via its native Home handling, which this needs to override. Doesn't
    // call `apply_edit` — Home never changes the buffer, only where the
    // cursor points into it. Deliberately skipped for Ctrl+Home
    // (`modifiers.command`): that's "go to the very start of the document,"
    // not "go to this line's start," and must fall through untouched to
    // `text_area::shell`'s own `Key::Home` handling, which is what actually
    // knows how to do that.
    if !multi_cursor_active_at_start && !ui.input(|i| shortcut::pressed(i, Key::Home, |held| held.command)) {
        let home_pressed = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Key {
                        key: Key::Home,
                        pressed: true,
                        ..
                    }
                )
            })
        });

        if home_pressed {
            let prior_caret = text_area::peek_caret(ui.ctx(), widget_id);

            if let Some(caret) = prior_caret {
                let shift = ui.input(|i| shortcut::pressed(i, Key::Home, |held| held.shift));
                let removed = take_event(ui, |e| {
                    matches!(
                        e,
                        Event::Key {
                            key: Key::Home,
                            pressed: true,
                            ..
                        }
                    )
                });

                if removed.is_some() {
                    let target = smart_home_target(&old_text, caret.primary);
                    manual_caret = Some(if shift {
                        Caret {
                            primary: target,
                            anchor: caret.anchor,
                        }
                    } else {
                        Caret::at(target)
                    });
                }
            }
        }
    }

    // Ctrl+/: toggle the language's comment marker on every line the
    // selection touches (or just the cursor's line, for a collapsed
    // selection); nothing happens in a language without comments.
    // Pre-apply, same interception shape as Tab/Alt+Arrow above — and for
    // an extra reason beyond "the widget's own handling would otherwise
    // compete with it": reading the *persisted* selection from before this
    // frame's `show` call is what makes an externally set/dragged selection
    // actually usable here. `shell_out.caret` (the post-frame value simpler
    // shortcuts like Ctrl+D/Ctrl+J read) doesn't reliably agree with it —
    // the same class of caveat `focused_frame_with_selection`'s doc comment
    // already documents for a different case.
    if !multi_cursor_active_at_start {
        let ctrl_slash_pressed = ui.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, Event::Key { key: Key::Slash, pressed: true, modifiers, .. } if modifiers.command))
        });

        if ctrl_slash_pressed {
            let prior_selection = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range());

            if let Some(range) = prior_selection {
                let removed = take_event(
                    ui,
                    |e| matches!(e, Event::Key { key: Key::Slash, pressed: true, modifiers, .. } if modifiers.command),
                );

                let comments = parser.as_ref().map(|p| syntax::comment_tokens(p.language())).unwrap_or_default();
                if removed.is_some()
                    && let Some((toggled, sel_start, sel_end)) =
                        toggle_line_comments(&old_text, range.start, range.end, &comments)
                {
                    apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &toggled);
                    manual_caret = Some(Caret {
                        primary: sel_end,
                        anchor: sel_start,
                    });
                    old_text = toggled;
                }
            }
        }
    }

    // Ctrl+Shift+U/L (uppercase/lowercase — the two most commonly wanted)
    // or a Tools menu click (`case_conversion_request`, which also offers
    // Title Case) convert the selected text's case. Same pre-apply,
    // persisted-selection-reading shape as Ctrl+/ above, and for the same
    // reason. Unlike every other transform in this file, there's no
    // sensible fallback to "the cursor's line" — case conversion needs an
    // actual selection — so a request with nothing (or an empty range)
    // selected reports that through `last_error` instead of silently
    // doing nothing.
    if !multi_cursor_active_at_start {
        let command_shift = |key| ui.input(|i| shortcut::pressed(i, key, |held| held.command && held.shift));
        let keyboard_case_request = if command_shift(Key::U) {
            Some(CaseConversion::Upper)
        } else if command_shift(Key::L) {
            Some(CaseConversion::Lower)
        } else {
            None
        };

        if let Some(case) = case_conversion_request.or(keyboard_case_request) {
            let prior_selection = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range());

            match prior_selection {
                Some(range) if !range.is_empty() => {
                    if let Some(key) =
                        keyboard_case_request.map(|_| if case == CaseConversion::Upper { Key::U } else { Key::L })
                    {
                        take_event(
                            ui,
                            |e| matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.command && modifiers.shift),
                        );
                    }
                    if let Some((converted, sel_start, sel_end)) =
                        convert_selection_case(&old_text, range.start, range.end, case)
                    {
                        apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &converted);
                        manual_caret = Some(Caret {
                            primary: sel_end,
                            anchor: sel_start,
                        });
                        old_text = converted;
                    }
                }
                _ => {
                    crate::errors::report(last_error, t().errors.select_text_first.to_string());
                }
            }
        }
    }

    // A Tools menu click (`sort_lines_request`/`unique_lines_request`) sorts
    // or dedupes the lines the selection touches (or just the cursor's
    // line, for a collapsed selection — trivially a no-op for both, unlike
    // case conversion above, so unlike that block there's no "select
    // something first" error case to report). Same pre-apply,
    // persisted-selection-reading shape as Ctrl+/ and case conversion
    // above, and for the same reason. Neither request is keyboard-driven
    // (no shortcut, Tools menu only, like Generate Getters/Setters), so
    // `doc.read_only` needs an explicit check here — the raw-event
    // stripping above only blocks *keyboard* paths, and these two are
    // plain `bool` parameters instead.
    if !multi_cursor_active_at_start && !doc.read_only && (sort_lines_request || unique_lines_request) {
        let prior_selection = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range());

        if let Some(range) = prior_selection {
            let (transformed, sel_start, sel_end) = if sort_lines_request {
                sort_lines(&old_text, range.start, range.end)
            } else {
                unique_lines(&old_text, range.start, range.end)
            };
            apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &transformed);
            manual_caret = Some(Caret {
                primary: sel_end,
                anchor: sel_start,
            });
            old_text = transformed;
        }
    }

    // A Tools menu click (`doc_comment_request`) inserts the extension's doc
    // comment skeleton above the declaration at each caret. Same pre-apply,
    // persisted-caret-reading shape as sort/unique lines above; nothing to
    // insert (no declaration, already documented, a language no extension
    // documents) is reported rather than silently ignored.
    let mut take_focus = false;
    if doc_comment_request {
        let mut stubs = Vec::new();
        if let Some((language, tree)) = doc.language.zip(parser.as_ref().and_then(|p| p.tree())) {
            let primary = text_area::peek_caret(ui.ctx(), widget_id).map(|caret| caret.primary);
            let carets = primary.into_iter().chain(doc.extra_selections.iter().map(|range| range.end));
            stubs.extend(
                carets.filter_map(|caret| syntax::doc_stub(tree, &old_text, language, char_to_byte(&old_text, caret))),
            );
        }
        let (transformed, summaries) = insert_doc_stubs(&old_text, &stubs);
        if let Some((&first, rest)) = summaries.split_first() {
            apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &transformed);
            old_text = transformed;
            // One caret on the empty summary line of each new comment, ready
            // to type into.
            manual_caret = Some(Caret::at(first));
            let mut extras: Vec<usize> = rest.iter().copied().filter(|&caret| caret != first).collect();
            extras.sort_unstable();
            extras.dedup();
            doc.extra_selections = extras.into_iter().map(|caret| caret..caret).collect();
            take_focus = true;
        } else {
            crate::errors::report(last_error, t().errors.no_doc_target.to_string());
        }
    }

    // Ctrl+W/Ctrl+Shift+W: expand/shrink the selection by syntax node
    // ("semantic selection"). Intercepted before `TextEdit::show()` runs —
    // same pre-apply shape as Ctrl+/ above — even though neither mutates
    // the buffer: bare Ctrl+W is otherwise egui's own emacs-style "delete
    // previous word" (`check_for_mutating_key_press`'s `Key::W` arm;
    // `Ctrl+Backspace` already covers deleting the previous word
    // redundantly), so this needs to consume the event itself to keep it
    // from falling through to that unrelated, destructive default.
    // Critically, the event is consumed *unconditionally* on every
    // `Ctrl+W`/`Ctrl+Shift+W` press, not just when a tree exists to act on
    // — `is_mutating_event` deliberately excludes `Key::W` from what
    // `doc.read_only` strips (see that function's doc comment), on exactly
    // this assumption: if a file with no parsed tree (no Java/Kotlin) let
    // the event fall through un-consumed here, it would still reach egui's
    // own mutating handling below and silently break read-only protection
    // for that file. So this only *acts* on the selection when a tree
    // exists (a no-op otherwise, same as bracket-pair highlighting above),
    // but always eats the keystroke either way. Non-mutating, so unlike
    // sort/unique lines above this isn't gated on `doc.read_only` beyond
    // that: it's pure navigation, the same as Ctrl+D staying available on
    // a read-only file.
    if !multi_cursor_active_at_start {
        let w_pressed = ui.input(|i| shortcut::pressed(i, Key::W, |held| held.command));

        if w_pressed {
            let shrink = ui.input(|i| shortcut::pressed(i, Key::W, |held| held.command && held.shift));
            take_event(
                ui,
                |e| matches!(e, Event::Key { key: Key::W, pressed: true, modifiers, .. } if modifiers.command),
            );

            if let Some(tree) = parser.as_ref().and_then(|p| p.tree())
                && let Some(prior_range) = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range())
            {
                let history_id = egui::Id::new(("selection_expand_history", id_salt.as_str()));
                let mut expand_state = ui
                    .ctx()
                    .data(|d| d.get_temp::<SelectionExpandState>(history_id))
                    .unwrap_or_default();

                let current = prior_range;
                if expand_state.last_applied.as_ref() != Some(&current) {
                    expand_state.history.clear();
                }

                let new_range = if shrink {
                    expand_state.history.pop()
                } else {
                    // A collapsed cursor starts from the word touching it
                    // (`Ctrl+D`'s own starting point) rather than jumping
                    // straight to the smallest AST node — a bare keyword/
                    // punctuation token under the cursor would otherwise
                    // make the very first press jump much further than
                    // "select the word here."
                    let probe = if current.is_empty() {
                        let word = multi_cursor::word_range_at(&old_text, current.start);
                        if word.is_empty() { current.clone() } else { word }
                    } else {
                        current.clone()
                    };
                    let probe_start = char_to_byte(&old_text, probe.start);
                    let probe_end = char_to_byte(&old_text, probe.end);
                    syntax::expand_selection(tree, probe_start, probe_end)
                        .map(|r| byte_to_char(&old_text, r.start)..byte_to_char(&old_text, r.end))
                };

                if let Some(new_range) = new_range {
                    if !shrink {
                        expand_state.history.push(current);
                    }
                    expand_state.last_applied = Some(new_range.clone());
                    manual_caret = Some(Caret {
                        primary: new_range.end,
                        anchor: new_range.start,
                    });
                }

                ui.ctx().data_mut(|d| d.insert_temp(history_id, expand_state));
            }
        }
    }

    // Code folding (`PLAN.md` Track 10): recomputed fresh every frame from the
    // live tree — cheap, and it means an edit that changes the tree's shape
    // needs no separate reconciliation pass, see `Document::folded_lines`'s
    // doc comment — then narrowed to just the currently-collapsed ones as
    // the line-space hidden-range list `text_area`'s `FoldMap` skips.
    let folds = foldable_ranges_for(ui, widget_id, parser.as_ref(), doc.buffer.revision(), &old_text);
    if fold_all_request {
        folding::fold_all(&folds, &mut doc.folded_lines);
    }
    if expand_all_request {
        folding::expand_all(&mut doc.folded_lines);
    }
    let hidden = folding::hidden_ranges(&doc.buffer, &folds, &doc.folded_lines);

    // Sized to the widest line number the buffer currently has, so a
    // 9-line file gets a narrow gutter and a 10,000-line one gets a wider
    // one rather than every file paying for a fixed worst-case width. An
    // extra `FOLD_GUTTER_WIDTH` is reserved only when the file actually has
    // foldable regions, so a plain-text file's gutter stays exactly as
    // narrow as before this feature existed.
    let gutter_font_id = FontId::new(font_size, editor_font.family());
    let digit_width = ui.fonts_mut(|f| f.glyph_width(&gutter_font_id, '0'));
    let line_count = doc.buffer.len_lines().max(1);
    // Unlike every other gutter column here, this one is reserved whenever
    // the document is debuggable at all (`PLAN.md` Track 23 Phase 2), not
    // only once a breakpoint already exists — its whole point is to give
    // the user somewhere to click to create the first one. Which
    // languages are debuggable is the extensions' call
    // (`Contributions::debug_adapters`), so a gutter that can never
    // actually pause anything isn't drawn.
    let breakpoint_gutter_width = if doc.language.is_some_and(syntax::is_debuggable) {
        breakpoint_gutter::BREAKPOINT_GUTTER_WIDTH
    } else {
        0.0
    };
    let fold_gutter_width = if folds.is_empty() {
        0.0
    } else {
        folding::FOLD_GUTTER_WIDTH
    };
    // Same "only reserve it when there's something to show" rule as the
    // fold column above — a file with no diff hunks (untracked, unchanged,
    // or no project open at all) keeps exactly the gutter width it had
    // before Track 9 Phase 1 existed.
    let diff_gutter_width = if doc.diff_hunks.is_empty() {
        0.0
    } else {
        diff_gutter::DIFF_GUTTER_WIDTH
    };
    // Same "only reserve it when there's something to show" rule again —
    // a file with no coverage data (never run "Run with Coverage", or a
    // Gradle project, `PLAN.md` Track 13 Phase 1 is Maven-only) keeps
    // exactly the gutter width it had before this feature existed.
    let coverage_gutter_width = if doc.coverage_lines.is_empty() {
        0.0
    } else {
        coverage_gutter::COVERAGE_GUTTER_WIDTH
    };
    // Reserved whenever a language server or a linter serves this document, not only on
    // the caret line that has an offer: the lightbulb comes and goes as the
    // caret moves and as diagnostics resolve, and a column that came and went
    // with it shifted the whole text sideways each time. The cost is one blank
    // column in a file a server is attached to, the same trade the breakpoint
    // column makes.
    let code_action_width = if lsp.serves(doc) || doc.is_linted { code_action::GUTTER_WIDTH } else { 0.0 };
    // Same "only reserve it when there's something to show" rule again: a
    // file with no `main` in it — the overwhelming majority of a project's
    // files — keeps exactly the gutter width it had before the run marker
    // existed.
    let main_entries = main_entries_for(
        ui,
        widget_id,
        parser.as_ref(),
        doc.buffer.revision(),
        &old_text,
        &doc.path,
    );
    let run_gutter_width = if main_entries.is_empty() {
        0.0
    } else {
        run_gutter::RUN_GUTTER_WIDTH
    };
    let counterpart_lines = counterpart_lines_for(ui, widget_id, doc.buffer.revision(), &old_text);
    let counterpart_gutter_width = if counterpart_lines.is_empty() {
        0.0
    } else {
        counterpart_gutter::COUNTERPART_GUTTER_WIDTH
    };
    let gutter_width = digit_width * line_count.to_string().len() as f32
        + GUTTER_PADDING * 2.0
        + breakpoint_gutter_width
        + code_action_width
        + run_gutter_width
        + counterpart_gutter_width
        + fold_gutter_width
        + diff_gutter_width
        + coverage_gutter_width;

    // `text_area` shapes with real per-token colors (`HighlightSpan`) instead
    // of egui's own `layouter` closure — resolved here (against `old_text`'s
    // *not-yet-reparsed-this-frame* tree, the same timing the old layouter
    // read `parser` at, since it ran inside the same `TextEdit::show()` call
    // that any of this frame's own edits land in too) rather than inside
    // `text_area`, which stays decoupled from `syntax`/`theme` on purpose.
    let dark_mode = ui.visuals().dark_mode;
    let font_id = FontId::new(font_size, editor_font.family());
    // Only the visible window is highlighted (see `highlight_window`) —
    // the query is the expensive part of a keystroke on a large file, and
    // the rows outside the viewport are never shaped, so their colors
    // aren't needed.
    let highlight_range = highlight_window(
        ui,
        widget_id,
        doc,
        &font_id,
        view_settings.word_wrap,
        &hidden,
        &old_text,
    );
    let spans = highlight_spans_for(
        ui,
        widget_id,
        parser.as_ref(),
        doc.buffer.revision(),
        &old_text,
        highlight_range,
        dark_mode,
    );
    let text_color = theme::default_text(dark_mode);

    // Alt+Click adds a bare secondary cursor at the click position without
    // disturbing the primary one — captured here, *before* the widget's own
    // `show` runs, since that call's own internal click handling
    // unconditionally moves the primary cursor to wherever was just
    // clicked (Alt held or not — it doesn't know the difference). Holding
    // onto the primary selection as it stood right before that happens is
    // what lets the block below restore it afterward. `i.pointer.
    // primary_clicked()` is the cheap pre-check (mirrors `wrap_selection`'s
    // `has_candidate_keystroke` above: don't pay for a persisted-caret load
    // on every idle/non-click frame) — the actual click position comes from
    // `shell_out.base.response.interact_pointer_pos()` once it exists, below.
    let alt_click_prior_primary = if ui.input(|i| i.modifiers.alt && i.pointer.primary_clicked()) {
        text_area::peek_caret(ui.ctx(), widget_id)
    } else {
        None
    };

    // The gutter and the text field are laid out side by side, in that
    // order, inside one `horizontal` — that's what shifts the editor right
    // to make room, and what gives `paint_line_numbers` (called once
    // `shell_out` is available, alongside the other overlay painting below)
    // the gutter's left edge to right-align digits against. Both live
    // inside the *same* `ScrollArea` call site (`panels::tabs::show`), so
    // they scroll together as one unit rather than independently.
    // Quick-fix keyboard trigger ("clicking it, or a keyboard shortcut
    // with the cursor on that line"): Alt+Enter opens the
    // same picker the gutter lightbulb does — IntelliJ's own intention-action
    // key. The Enter event is pulled out of this frame's queue here, *before*
    // `text_area::show_interactive` below would otherwise insert a newline
    // for it (`is_mutating_event`'s Enter arm deliberately ignores modifiers,
    // so an un-stripped Alt+Enter would drop a blank line in). Whether the
    // caret line actually has an offer to show is decided later, once
    // `code_action_gutter.update` has run — the same one-frame lifecycle the
    // lightbulb itself has; the popup is opened there (`open_picker`).
    let alt_enter_quickfix = ui.input_mut(|i| {
        if !i.modifiers.alt {
            return false;
        }
        let Some(pos) = i.events.iter().position(|e| {
            matches!(
                e,
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                }
            )
        }) else {
            return false;
        };
        i.events.remove(pos);
        true
    });

    let horizontal_response = ui.horizontal(|ui| {
        let gutter_left = ui.cursor().left();
        ui.add_space(gutter_width);
        let out = text_area::show_interactive(
            ui,
            widget_id,
            &doc.buffer,
            doc.buffer.revision(),
            &old_text,
            font_id,
            text_color,
            doc.read_only,
            &spans,
            &hidden,
            view_settings.word_wrap,
            view_settings.cursor_blink,
        );
        (out, gutter_left)
    });
    // The bounding rect of the whole gutter+text row, captured before
    // `shell_out` is destructured further below — used to redraw the
    // focus-aware border `egui::TextEdit` painted around itself for free,
    // lost when this widget replaced it (`PLAN.md` Track 19) with the
    // virtualized `text_area::show_interactive` shell, which paints only
    // rows/caret and never a frame.
    let editor_rect = horizontal_response.response.rect;
    // What of the editor is on screen, which is where its popups must fit. The
    // text's own rect ends with the last line of a short file and goes on past
    // the screen in a long one.
    let pane_rect = ui.clip_rect();
    let (mut shell_out, gutter_left) = horizontal_response.inner;

    let text_changed_this_frame = shell_out.new_text.is_some();
    if let Some(raw_new_text) = shell_out.new_text.take() {
        if multi_cursor_active_at_start {
            // A mutating event that wasn't applied by the multi-cursor block
            // above — Tab, undo/redo, an IME commit, or (in principle, never
            // observed in practice — see that block's comment) no persisted
            // selection yet to apply against — reached the widget's own
            // single-cursor editing. `doc.extra_selections` is now stale
            // relative to `text`, so rather than paint/edit at wrong offsets
            // next frame, treat this as an implicit collapse back to
            // single-cursor mode.
            doc.extra_selections.clear();
        }

        let cursor_char = shell_out.caret.map(|c| c.primary);
        // Auto-indent and auto-pair react to a character just *typed*, and
        // only see a ±1-char difference — which an undo/redo, a one-char
        // paste or an IME commit produce too. Run on those, undoing a deleted
        // `{` added a second `}`, and undoing a deleted newline re-indented
        // the restored text.
        let typed = !ui.input(|i| i.events.iter().any(is_restoring_or_pasting_event));
        let (text_after_indent, indent_cursor) = if typed {
            apply_auto_indent(&old_text, &raw_new_text, cursor_char, indent_settings)
        } else {
            (std::borrow::Cow::Borrowed(raw_new_text.as_str()), None)
        };
        let corrected = if !typed {
            raw_new_text.clone()
        } else if indent_cursor.is_some() {
            manual_caret = indent_cursor.map(Caret::at);
            text_after_indent.into_owned()
        } else {
            let paired = apply_auto_pair(&old_text, &raw_new_text, cursor_char);
            apply_auto_pair_delete(&old_text, &paired, cursor_char)
        };

        write_edit(doc, parser, &old_text, &corrected);
        old_text = corrected;

        // A `>` or `</` just typed closes its tag, in a language that has
        // them. An edit of its own, so one undo takes back only the end tag.
        if typed
            && !multi_cursor_active_at_start
            && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == ">" || s == "/")))
            && let Some(cursor_char) = cursor_char
            && let Some(language) = doc.language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
            && let byte = char_to_byte(&old_text, cursor_char)
            && let Some(close) = syntax::closing_tag(tree, &old_text, language, byte)
        {
            let mut closed = old_text.clone();
            closed.replace_range(close.range, &close.text);
            apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &closed);
            manual_caret = Some(Caret::at(byte_to_char(&closed, close.caret)));
            old_text = closed;
        }
    }

    // Close a completion popup whose filtered list has just gone empty,
    // *before* the word-/dot-completion triggers below (not only at paint
    // time, the old timing) — otherwise a stale-but-not-yet-closed popup
    // blocks the very trigger that should fire on the same keystroke: e.g.
    // finishing "super" then typing "." both empties the old popup and
    // should open dot-completion; the old timing missed that, requiring an
    // erase-and-retype to get a clean frame.
    //
    // `may_still_fill` (`PLAN.md` Track 20 Phase 5) guards this the same
    // way it guards the later paint-time check below: a popup with no local
    // candidates, waiting on the language server's reply or on the server
    // itself to be ready, is empty until then. A reply that has landed is
    // taken in first, so it counts here and one that was incomplete is
    // followed up on this same frame.
    //
    // A `.` or an `@` ends the word such a popup waits on, so the reply can no
    // longer show anything: left open, it kept their own popups from opening.
    let ends_the_word = text_changed_this_frame
        && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == "." || s == "@")));
    if let Some(state) = completion.as_mut() {
        state.poll_lsp();
        let cursor_byte = shell_out.caret.map_or(0, |c| char_to_byte(&old_text, c.primary));
        follow_names(state, doc, parser, project, lsp, config_properties, &old_text, cursor_byte);
        let has_a_use = !state.visible(&old_text, cursor_byte).is_empty()
            || (!ends_the_word && state.may_still_fill(&old_text, cursor_byte, lsp.completion_server(doc)));
        if !has_a_use {
            *completion = None;
        } else if !multi_cursor_active_at_start && !doc.read_only {
            state.follow_server(doc, lsp, cursor_byte);
        }
    }
    // Whether a trigger below may open its popup: none is open, or one that
    // only waits for the server, in whose place the new one goes on waiting.
    let is_free = |completion: &Option<CompletionState>, text: &str| {
        completion.as_ref().is_none_or(|state| {
            let cursor_byte = shell_out.caret.map_or(0, |c| char_to_byte(text, c.primary));
            state.is_only_waiting(text, cursor_byte)
        })
    };

    // Word-completion's own trigger: once a just-typed
    // identifier character extends the run ending at the cursor to 2+
    // characters, open the popup with the real candidate source
    // (`word_completion_candidates`) — `Ctrl+Space` above covers the
    // shorter-run/force-open case; this is the always-on fallback. Checked
    // here, after the edit above lands, so `old_text`/`shell_out.caret`
    // reflect this frame's actual insertion rather than last frame's (a
    // multi-cursor edit's own trigger isn't handled — same "single-cursor
    // only" scope every other post-typing feature in this file already
    // has). `text_changed_this_frame` (captured before `.take()` above)
    // rules out a frame with no edit at all — e.g. the popup already open,
    // consuming its own Enter/Tab this same frame — that wouldn't have a
    // real character to react to here regardless.
    let is_config_file_language = matches!(doc.language, Some(Language::Properties) | Some(Language::Yaml));

    // Path completion inside an import's string (`from '../'`): a `/` lists
    // the folder it ends, replacing whatever popup was open; any other
    // character typed there with no popup open lists it again, filtered by
    // the segment being typed. Inside such a string the word and dot
    // triggers below stay quiet: a path is neither.
    let mut in_module_path = false;
    if !multi_cursor_active_at_start && !doc.read_only && text_changed_this_frame {
        let typed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Text(s) if s.chars().count() == 1 => s.chars().next().filter(|c| !c.is_whitespace()),
                _ => None,
            })
        });
        if let Some(typed) = typed
            && (typed == '/' || is_free(completion, &old_text))
            && let Some(cursor_char) = shell_out.caret.map(|c| c.primary)
            && let Some(language) = doc.language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
            && let Some(popup) =
                path_completion::popup_at(language, tree, &old_text, char_to_byte(&old_text, cursor_char), &doc.path)
        {
            in_module_path = true;
            if popup.is_some() || typed == '/' {
                *completion = popup;
            }
        }
    }

    // A tag, an attribute or its value: the server alone knows what fits, and
    // one character is enough to ask. A `<`, `=`, quote or `/` starts another
    // name, replacing whatever popup was open. With no server running the
    // word trigger below takes over.
    if !multi_cursor_active_at_start && !doc.read_only && text_changed_this_frame && !in_module_path {
        let typed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Text(s) if s.chars().count() == 1 => s.chars().next().filter(|c| !c.is_whitespace()),
                _ => None,
            })
        });
        if let Some(typed) = typed
            && (is_free(completion, &old_text) || matches!(typed, '<' | '=' | '"' | '\'' | '/'))
            && let Some(cursor_byte) = shell_out.caret.map(|c| char_to_byte(&old_text, c.primary))
            && let Some(site) = completion_site_at(doc.language, parser, &old_text, cursor_byte)
            && site.server_only
            && let Some(popup) = server_popup(doc, lsp, site.word_start, cursor_byte)
        {
            *completion = Some(popup);
        }
    }

    if !multi_cursor_active_at_start
        && !doc.read_only
        && text_changed_this_frame
        && is_free(completion, &old_text)
        && !is_config_file_language
        && !in_module_path
    {
        let typed_identifier_char = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, Event::Text(s) if s.chars().count() == 1
                    && s.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_'))
            })
        });

        if typed_identifier_char && let Some(cursor_char) = shell_out.caret.map(|c| c.primary) {
            let cursor_byte = char_to_byte(&old_text, cursor_char);
            let site = completion_site_at(doc.language, parser, &old_text, cursor_byte);
            let anchor_byte = completion_word_start(site, &old_text, cursor_char);
            let current_run = &old_text[anchor_byte..cursor_byte];
            if current_run.chars().count() >= 2 {
                let mut state = word_popup(&old_text, anchor_byte, current_run, doc.language, parser, custom_templates);
                // The server knows what the buffer does not: types and
                // members from other files and libraries, each with the
                // `import` it needs. Without one, `follow_names` finds the
                // types.
                state.ask_server(doc, lsp, cursor_byte, crate::lsp_state::CompletionTrigger::Typing);
                follow_names(&mut state, doc, parser, project, lsp, config_properties, &old_text, cursor_byte);
                *completion = Some(state);
            }
        }
    }

    // Config property completion (`PLAN.md` Track 12): a dedicated
    // trigger for `.properties`/`.yml` rather than routing through
    // `word_completion_candidates` above (guarded out of that block just
    // above) — dots and dashes are both real, common characters inside a
    // Spring property key segment (`context-path`, `pool-name`, real names
    // straight out of a captured `spring-configuration-metadata.json`, see
    // `the extension's config metadata`'s own tests), neither of which
    // `word_before_cursor`'s plain alnum-or-underscore definition treats as
    // part of the same run, and a `.properties` key's dots specifically
    // must stay part of one filterable prefix (`server.po` should match
    // `server.port`), which only this dedicated path's own anchor choice —
    // whole-line for `.properties`, single-segment for `.yml` (the
    // hierarchical-drill-down design, see `config_completion`'s own
    // module doc) — gets right.
    if !multi_cursor_active_at_start
        && !doc.read_only
        && completion.is_none()
        && text_changed_this_frame
        && is_config_file_language
        && let Some(cursor_char) = shell_out.caret.map(|c| c.primary)
    {
        let typed_key_char = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, Event::Text(s) if s.chars().count() == 1
                    && s.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-'))
            })
        });

        if typed_key_char {
            let cursor_byte = char_to_byte(&old_text, cursor_char);
            let line_start_byte = old_text[..cursor_byte].rfind('\n').map_or(0, |i| i + 1);
            let line_before_cursor = &old_text[line_start_byte..cursor_byte];
            // Key position only: once a `=`/`:` delimiter has been typed on
            // this line, everything after it is a value, not a key — no
            // completions there.
            let in_key_position = !line_before_cursor.contains('=') && !line_before_cursor.contains(':');

            if in_key_position {
                if let Some(project) = project {
                    config_properties.ensure_scanning(&project.root);
                }
                let properties = config_properties.properties();

                match doc.language {
                    Some(Language::Properties) => {
                        let indent = line_before_cursor.len() - line_before_cursor.trim_start().len();
                        if line_before_cursor.trim().chars().count() >= 2 {
                            let anchor_byte = line_start_byte + indent;
                            let candidates = config_completion::properties_completion_candidates(properties);
                            *completion = Some(CompletionState::open(anchor_byte, candidates));
                        }
                    }
                    Some(Language::Yaml) => {
                        let segment_range = config_completion::key_segment_before_cursor(&old_text, cursor_char);
                        if segment_range.len() >= 2 {
                            let anchor_byte = char_to_byte(&old_text, segment_range.start);
                            let current_line = old_text[..line_start_byte].matches('\n').count();
                            let indent = line_before_cursor.len() - line_before_cursor.trim_start().len();
                            let ancestor =
                                config_completion::yaml_ancestor_path(&old_text, current_line, indent);
                            let candidates =
                                config_completion::yaml_completion_candidates(properties, &ancestor);
                            *completion = Some(CompletionState::open(anchor_byte, candidates));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Before a `.` is typed, so that it finds the library open.
    if text_changed_this_frame
        && !doc.read_only
        && let Some(language) = doc.language
    {
        let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
        config_properties.type_library.ensure_opened(language, has_no_server);
        if let Some(project) = project {
            config_properties.free_members.refresh(language, project, !lsp.completion_server(doc).knows_the_project());
        }
    }

    super::missing_imports::mark(ui.ctx(), doc, parser.as_ref(), project, lsp, config_properties, &old_text);

    // Dot-completion's own trigger: typing `.` right after something with
    // members (`ends_a_receiver`) opens the popup anchored at the cursor
    // (right after the dot — nothing typed yet, so every resolved member
    // shows unfiltered), same "checked after this frame's edit lands"
    // timing as the word-completion trigger just above (`parser`'s tree is
    // already reparsed to include the just-typed `.` by this point,
    // `apply_edit` having run synchronously earlier this frame). Resolving
    // the receiver's type and failing to find an in-project source file
    // for it (`dot_completion_candidates` returning `None`) no longer ends
    // the story on its own (`PLAN.md` Track 20 Phase 5): a real language
    // server has no such limitation (a JDK/stdlib-typed receiver like
    // `array.`/`list.` resolves for it fine), so the popup still opens as
    // long as *either* source has something, and an LSP-only response gets
    // merged in asynchronously once it lands (`CompletionState::poll_lsp`,
    // above). Only when neither source is available at all (LSP off/not
    // `Ready`, non-Java/Kotlin, *and* no local candidates) does the popup
    // stay closed, same "degrade gracefully" fallback to word-completion's
    // own trigger above already documents.
    if !multi_cursor_active_at_start
        && !doc.read_only
        && completion.is_none()
        && text_changed_this_frame
        && !in_module_path
    {
        let typed_dot = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == ".")));
        if typed_dot
            && let Some(cursor_char) = shell_out.caret.map(|c| c.primary)
            && let Some(language) = doc.language
            && let Some(parser) = parser.as_mut()
        {
            let anchor_byte = char_to_byte(&old_text, cursor_char);
            let receiver_end = anchor_byte.saturating_sub(1);
            if ends_a_receiver(&old_text[..receiver_end]) {
                let word_range = word_before_cursor(&old_text, cursor_char.saturating_sub(1));
                let receiver = old_text[char_to_byte(&old_text, word_range.start)..receiver_end].to_string();
                let (tree, completed) = with_a_member_named(parser, &old_text, anchor_byte);
                let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
                config_properties.type_library.refresh(language, has_no_server);
                let library = config_properties.type_library.library();
                let free_members = config_properties.free_members.found();
                let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
                let local_candidates = dot_completion_candidates(language, &tree, &completed, receiver_end, &receiver, known);
                let has_local_candidates = local_candidates.is_some();
                let mut state = CompletionState::open(anchor_byte, local_candidates.unwrap_or_default());
                state.ask_server(doc, lsp, anchor_byte, crate::lsp_state::CompletionTrigger::Character("."));
                // A server still starting is waited for.
                if has_local_candidates || state.may_still_fill(&old_text, anchor_byte, lsp.completion_server(doc)) {
                    *completion = Some(state);
                }
            }
        }
    }

    // Annotation completion: typing `@` in a language with annotations an
    // extension knows opens the popup unfiltered, anchored right after the `@` — same "open
    // immediately, let the ordinary prefix filter narrow it as more is
    // typed" shape dot-completion's own trigger just above uses. Guarded
    // against firing inside a comment/string (a stray `@` in `// see
    // user@example.com`, say) via the same real `syntax::highlight_spans`
    // scope data the editor's own syntax highlighting already computes
    // from the tree — recomputed fresh here rather than reusing the
    // frame's cached, already-color-resolved `HighlightSpan`s (those threw
    // away which `Scope` each span was, only keeping the resolved paint
    // color), but this only runs the one frame `@` is actually typed, not
    // every frame, so the extra pass is cheap.
    if !multi_cursor_active_at_start && !doc.read_only && completion.is_none() && text_changed_this_frame {
        let typed_at = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == "@")));
        if typed_at
            && let Some(cursor_char) = shell_out.caret.map(|c| c.primary)
            && let Some(language) = doc.language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let anchor_byte = char_to_byte(&old_text, cursor_char);
            let at_byte = anchor_byte.saturating_sub(1);
            if !import_completion::in_comment_or_string(&old_text, tree, language, at_byte) {
                let candidates = import_completion::import_candidates(language);
                if !candidates.is_empty() {
                    let mut state = CompletionState::open(anchor_byte, candidates);
                    // The server adds the annotations of the project and of
                    // its other libraries.
                    state.ask_server_from_the_next_character(doc, lsp);
                    *completion = Some(state);
                }
            }
        }
    }

    // An annotation typed to its end, then `(`, a space or a new line, gets
    // the import it would have got from the popup. An edit of its own, so one
    // undo takes back only the import.
    let after_annotation = (!multi_cursor_active_at_start && !doc.read_only && text_changed_this_frame)
        .then(|| {
            ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    Event::Text(s) if s == "(" => Some('('),
                    Event::Text(s) if s == " " => Some(' '),
                    Event::Key { key: Key::Enter, pressed: true, .. } => Some('\n'),
                    _ => None,
                })
            })
        })
        .flatten();
    if let Some(typed) = after_annotation
        // A new line may have been indented, which moved the caret on.
        && let indented = manual_caret.as_ref().filter(|_| typed == '\n')
        && let Some(cursor_char) = indented.or(shell_out.caret.as_ref()).map(|c| c.primary)
        && let Some(language) = doc.language
        && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        && let Some(name_end) = old_text[..char_to_byte(&old_text, cursor_char)].rfind(typed)
        && let Some(edit) =
            import_completion::import_of_typed_annotation(&old_text, tree, language, &doc.path, name_end)
    {
        let mut imported = old_text.clone();
        imported.insert_str(edit.byte, &edit.text);
        apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &imported);
        manual_caret = Some(Caret::at(cursor_char + edit.text.chars().count()));
        old_text = imported;
        *completion = None;
    }

    // Completes the Alt+Click interception begun above `shell_out`: place a
    // bare secondary cursor at the click position, then restore the
    // primary cursor to `alt_click_prior_primary` (undoing the move the
    // widget's own click handling just made) — same `manual_caret` override
    // mechanism every other post-frame cursor adjustment in this file uses.
    // `interact_pointer_pos()` is `None` if `alt_click_prior_primary` was
    // captured but the click actually landed outside the widget's own
    // bounds (the gutter, say), which correctly no-ops this rather than
    // adding a caret at a stale/wrong position.
    if let Some(prior_primary) = alt_click_prior_primary
        && let Some(click_pos) = shell_out.base.response.interact_pointer_pos()
    {
        let click_char = text_area::char_offset_for_pos(&shell_out.base, &doc.buffer, click_pos);

        if !doc.extra_selections.contains(&(click_char..click_char)) {
            doc.extra_selections.push(click_char..click_char);
        }
        manual_caret = Some(prior_primary);

        // The multi-cursor collapse check further below leaves a press with
        // Alt held alone (`multi_cursor_ending_press`). It is still removed
        // from the queue so nothing else this frame acts on it.
        take_event(ui, |e| {
            matches!(
                e,
                Event::PointerButton {
                    pressed: true,
                    button: egui::PointerButton::Primary,
                    ..
                }
            )
        });
    }

    let ctrl_d_pressed = ui.input(|i| shortcut::pressed(i, Key::D, |held| held.command));
    if ctrl_d_pressed && let Some(primary_caret) = shell_out.caret {
        if primary_caret.is_collapsed() {
            let word = multi_cursor::word_range_at(&doc.buffer.to_string(), primary_caret.primary);
            if !word.is_empty() {
                manual_caret = Some(Caret {
                    primary: word.end,
                    anchor: word.start,
                });
            }
        } else {
            let text_now = doc.buffer.to_string();
            let needle_range = primary_caret.range();
            let needle = text_now
                [char_to_byte(&text_now, needle_range.start)..char_to_byte(&text_now, needle_range.end)]
                .to_string();

            let mut claimed = doc.extra_selections.clone();
            claimed.push(needle_range.clone());

            let case_sensitive = ui.input(|i| shortcut::pressed(i, Key::D, |held| held.command && held.shift));
            if let Some(found) = multi_cursor::find_next_unclaimed_occurrence(
                &text_now,
                &needle,
                needle_range.end,
                &claimed,
                case_sensitive,
            ) {
                doc.extra_selections.push(needle_range);
                manual_caret = Some(Caret {
                    primary: found.end,
                    anchor: found.start,
                });
            }
        }
    }

    let ctrl_j_pressed = ui.input(|i| shortcut::pressed(i, Key::J, |held| held.command));
    if ctrl_j_pressed && let Some(primary_caret) = shell_out.caret {
        let text_now = doc.buffer.to_string();
        if let Some((joined, new_cursor)) = join_lines(&text_now, primary_caret.primary) {
            apply_edit(ui.ctx(), widget_id, doc, parser, &text_now, &joined);
            // Everything later this frame (occurrences, bracket match,
            // diagnostic painting) reads `old_text` as the buffer's text.
            old_text = joined;
            manual_caret = Some(Caret::at(new_cursor));
        }
    }

    // Double-click selects the word under the (second) click; triple-click
    // selects the whole line. Neither is egui's `TextEdit` own behavior —
    // it has no click-count awareness at all (every click, regardless of
    // `i.pointer.button_double_clicked`/`_triple_clicked`, just collapses
    // the cursor to that position) — so both are applied here, purely as a
    // post-frame *selection* override: `show_interactive` already ran this
    // same frame and positioned `shell_out.caret` at the click (both clicks
    // of a double-click land the primary cursor at the same spot), so there
    // is no click position of our own to compute — same "read the caret
    // `show_interactive` already produced" timing every other post-frame
    // block here uses, just turning a collapsed cursor into a selection
    // instead of moving it. Triple-click is checked first since egui counts
    // a third click as *both* triple and double (each click within the
    // window bumps the running count, so `_triple_clicked` and `_double_
    // clicked` can be true the same frame) — line selection is what a
    // third click means, not word selection.
    if let Some(primary_caret) = shell_out.caret {
        let triple_clicked = ui.input(|i| i.pointer.button_triple_clicked(egui::PointerButton::Primary));
        let double_clicked = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));

        if triple_clicked {
            let chars: Vec<char> = old_text.chars().collect();
            let (line_start, line_end) = current_line_range(&chars, primary_caret.primary);
            manual_caret = Some(Caret {
                primary: line_end,
                anchor: line_start,
            });
        } else if double_clicked {
            let word = multi_cursor::word_range_at(&old_text, primary_caret.primary);
            if !word.is_empty() {
                manual_caret = Some(Caret {
                    primary: word.end,
                    anchor: word.start,
                });
            }
        }
    }

    // Ctrl+Shift+G (always `Both`) or a Tools menu click (`generate_request`,
    // already narrowed to `Getters`/`Setters`/`Both`) generate accessors for
    // the file's classes — for whichever languages an extension generates
    // code for (`syntax::generates_code`), in that extension's own idiom.
    // Every non-applicable case sets `last_error` instead of silently doing
    // nothing — a request that visibly changes nothing (wrong file type, no
    // matching fields) is easy to mistake for "the shortcut doesn't work"
    // otherwise. A single eligible class generates immediately for every
    // one of its fields; more than one opens `generate_dialog` so the user
    // picks which class (then which fields) — see
    // `codegen::GenerateAccessorsDialog`.
    let keyboard_requested_accessors =
        ui.input(|i| shortcut::pressed(i, Key::G, |held| held.command && held.shift)).then_some(AccessorKind::Both);
    if let Some(kind) = generate_request.or(keyboard_requested_accessors) {
        let language = doc.language.filter(|&language| syntax::generates_code(language));
        if let Some(language) = language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let text_now = doc.buffer.to_string();
            let classes = codegen::generation_targets(syntax::types_with_fields(tree, &text_now, language));
            match classes.len() {
                0 => crate::errors::report(last_error, t().errors.no_class_fields.to_string()),
                1 => {
                    let generated = generate_accessors(language, &classes[0].fields, &indent_settings.unit(), kind);
                    if generated.is_empty() {
                        // Only reachable for `AccessorKind::Setters` when
                        // every field found is `final`.
                        crate::errors::report(last_error, t().errors.every_field_is_final.to_string());
                    } else {
                        let (inserted, new_cursor) =
                            insert_at_class_end(&text_now, classes[0].insertion_byte, &generated);
                        apply_edit(ui.ctx(), widget_id, doc, parser, &text_now, &inserted);
                        old_text = inserted;
                        manual_caret = Some(Caret::at(new_cursor));
                    }
                }
                _ => *generate_dialog = Some(GenerateAccessorsDialog::new(language, classes, kind)),
            }
        } else if language.is_none() {
            crate::errors::report(last_error, t().errors.accessors_unsupported.to_string());
        } else {
            crate::errors::report(last_error, t().errors.accessors_no_tree.to_string());
        }
    }

    // Gated on `generate_dialog` already being open, not just deferred to
    // `codegen::show_generate_accessors_dialog`'s own internal check —
    // every other frame (the overwhelming majority: the dialog is only
    // open right after a multi-class Generate request) would otherwise pay
    // for cloning the whole buffer into `doc_text_for_dialog` just to
    // immediately discover there was nothing to show.
    if generate_dialog.is_some() {
        let doc_text_for_dialog = doc.buffer.to_string();
        if let Some(outcome) =
            codegen::show_generate_accessors_dialog(ui, generate_dialog, &doc_text_for_dialog, &indent_settings.unit())
        {
            match outcome {
                Ok((inserted, new_cursor)) => {
                    apply_edit(ui.ctx(), widget_id, doc, parser, &doc_text_for_dialog, &inserted);
                    old_text = inserted;
                    manual_caret = Some(Caret::at(new_cursor));
                }
                Err(message) => crate::errors::report(last_error, message),
            }
        }
    }

    // A Tools menu click (`generate_method_request` — Constructor/
    // toString/equals+hashCode; no keyboard shortcut, same as Generate
    // Getters/Setters alone) generates a whole-method-body template for
    // the file's classes — same language gating and single-vs-multi-class
    // picker shape as accessor generation above, just never hitting the
    // "nothing to generate" case (every template is valid with zero fields
    // selected).
    if let Some(kind) = generate_method_request {
        let language = doc.language.filter(|&language| syntax::generates_code(language));
        if let Some(language) = language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let text_now = doc.buffer.to_string();
            let classes = codegen::generation_targets(syntax::types_with_fields(tree, &text_now, language));
            match classes.len() {
                0 => crate::errors::report(last_error, t().errors.no_class_fields.to_string()),
                1 => {
                    let generated = codegen::generate_method(
                        language,
                        &classes[0].name,
                        &classes[0].fields,
                        &indent_settings.unit(),
                        kind,
                    );
                    let (inserted, new_cursor) = insert_at_class_end(&text_now, classes[0].insertion_byte, &generated);
                    apply_edit(ui.ctx(), widget_id, doc, parser, &text_now, &inserted);
                    old_text = inserted;
                    manual_caret = Some(Caret::at(new_cursor));
                }
                _ => *generate_method_dialog = Some(GenerateMethodDialog::new(language, classes, kind)),
            }
        } else if language.is_none() {
            crate::errors::report(last_error, t().errors.generate_unsupported.to_string());
        } else {
            crate::errors::report(last_error, t().errors.generate_no_tree.to_string());
        }
    }

    if generate_method_dialog.is_some() {
        let doc_text_for_dialog = doc.buffer.to_string();
        if let Some((inserted, new_cursor)) = codegen::show_generate_method_dialog(
            ui,
            generate_method_dialog,
            &doc_text_for_dialog,
            &indent_settings.unit(),
        ) {
            apply_edit(ui.ctx(), widget_id, doc, parser, &doc_text_for_dialog, &inserted);
            old_text = inserted;
            manual_caret = Some(Caret::at(new_cursor));
        }
    }

    // A Tools menu click (`override_method_request` — no keyboard shortcut,
    // same as the other Tools-only generation requests) looks up the
    // supertype of whichever type the cursor sits in (`syntax::
    // enclosing_type` + `syntax::supertype`), and offers
    // what it and its other supertypes, the project's or a library's, have that
    // is not overridden yet in a picker (`TypeLookup::overridable`). Every non-applicable step
    // reports specifically why through `last_error`, same reasoning as
    // accessor/method generation above: a silent no-op is easy to mistake
    // for "the shortcut doesn't work."
    if override_method_request {
        let language = doc.language.filter(|&language| syntax::generates_code(language));
        if let Some(language) = language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let text_now = doc.buffer.to_string();
            // Not `shell_out.caret`: the click on the menu took the focus.
            let cursor_byte = text_area::peek_caret(ui.ctx(), widget_id).map(|c| char_to_byte(&text_now, c.primary));
            let enclosing = cursor_byte
                .and_then(|c| syntax::enclosing_type(tree, &text_now, language, c))
                .and_then(|ty| Some((ty.name, ty.insertion_byte?)));

            match enclosing {
                None => crate::errors::report(last_error, t().errors.override_needs_class.to_string()),
                Some((class_name, insertion_byte)) => match syntax::supertype(tree, &text_now, language, &class_name) {
                    None => {
                        crate::errors::report(last_error, msg::no_superclass(&class_name));
                    }
                    Some(super_name) => {
                        let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
                        config_properties.type_library.ensure_opened(language, has_no_server);
                        let library = config_properties.type_library.library();
                        let free_members = config_properties.free_members.found();
                        let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
                        let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: text_now });
                        match TypeLookup::new(language, known, edited).overridable(&class_name) {
                            None => crate::errors::report(last_error, msg::superclass_not_in_project(&super_name)),
                            Some(methods) if methods.is_empty() => {
                                crate::errors::report(last_error, msg::no_overridable_methods(&super_name));
                            }
                            Some(methods) => {
                                *override_method_dialog = Some(OverrideMethodDialog::new(language, methods, insertion_byte));
                            }
                        }
                    }
                },
            }
        } else if language.is_none() {
            crate::errors::report(last_error, t().errors.override_unsupported.to_string());
        } else {
            crate::errors::report(last_error, t().errors.override_no_tree.to_string());
        }
    }

    if override_method_dialog.is_some() {
        let doc_text_for_dialog = doc.buffer.to_string();
        if let Some(outcome) = codegen::show_override_method_dialog(
            ui,
            override_method_dialog,
            &doc_text_for_dialog,
            &indent_settings.unit(),
        ) {
            match outcome {
                Ok((inserted, new_cursor)) => {
                    apply_edit(ui.ctx(), widget_id, doc, parser, &doc_text_for_dialog, &inserted);
                    old_text = inserted;
                    manual_caret = Some(Caret::at(new_cursor));
                }
                Err(message) => crate::errors::report(last_error, message),
            }
        }
    }

    // Right-click context menu: see `context_menu::show_context_menu`.
    // `shell_out.caret` is copied out before calling it so that function
    // doesn't need to borrow `shell_out` at all — `Caret` is `Copy`, so this
    // costs nothing.
    context_menu::show_context_menu(
        &shell_out.base.response,
        widget_id,
        doc,
        parser,
        shell_out.caret,
        &mut old_text,
        &mut manual_caret,
        pending_input,
        last_error,
        cached_clipboard_text,
        save_options,
    );

    if !doc.extra_selections.is_empty() && !ctrl_d_pressed {
        let presses: Vec<egui::Pos2> = ui.input(|i| i.events.iter().filter_map(multi_cursor_ending_press).collect());
        let pressed_here = presses
            .iter()
            .any(|&pos| editor_rect.contains(pos) && ui.ctx().layer_id_at(pos) == Some(ui.layer_id()));
        if pressed_here || ui.input(|i| i.events.iter().any(is_multi_cursor_collapse_key)) {
            doc.extra_selections.clear();
        } else if !presses.is_empty() {
            ui.data_mut(|d| d.insert_temp(collapse_after_click, true));
        }
    }

    // Completion popup: post-frame close check + render.
    // Reads `shell_out.caret`/`old_text` — the cursor and buffer as they
    // stand *after* this frame's own typing/edits landed, the same timing
    // the occurrence highlight below reads them at — so a keystroke that
    // narrows the filtered list to nothing closes the popup the same frame
    // it happens, rather than one frame late. `pane_rect` is what
    // `popup_position` clamps against.
    let mut popup_is_painted = false;
    let mut completion_id = None;
    if let Some(state) = completion.as_ref() {
        match shell_out.caret.map(|c| char_to_byte(&old_text, c.primary)) {
            Some(cursor_byte) if !state.visible(&old_text, cursor_byte).is_empty() => {
                let popup_id = egui::Id::new(("completion_popup", widget_id));
                state.paint(
                    ui,
                    popup_id,
                    &shell_out.base,
                    &doc.buffer,
                    &old_text,
                    cursor_byte,
                    pane_rect,
                );
                popup_is_painted = true;
                completion_id = Some(popup_id);
            }
            // Empty right now, but the server could still fill it (a
            // JDK/stdlib-typed receiver has no local candidates at all until
            // it answers) — stay open with nothing painted this frame.
            Some(cursor_byte) if state.may_still_fill(&old_text, cursor_byte, lsp.completion_server(doc)) => {}
            _ => *completion = None,
        }
    }

    // What the call at the caret takes. The caret is where it will be: an
    // accepted completion or an edit of this frame's may have moved it.
    opens_parameter_info |= !multi_cursor_active_at_start
        && !doc.read_only
        && text_changed_this_frame
        && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == "(" || s == ",")));
    if opens_parameter_info || parameter_info.is_of(widget_id) {
        let caret = manual_caret.as_ref().or(shell_out.caret.as_ref()).filter(|_| shell_out.caret.is_some());
        if let Some(caret) = caret
            && let Some(language) = doc.language
            && doc.extra_selections.is_empty()
        {
            let text = &old_text;
            let caret = parameter_info::Caret {
                editor: widget_id,
                language,
                parser: parser.as_ref(),
                text,
                byte: char_to_byte(text, caret.primary),
            };
            // A click elsewhere is about something else.
            let clicked = ui.input(|i| i.pointer.any_down());
            parameter_info.follow(&caret, doc, lsp, opens_parameter_info, clicked);
            find_signatures(parameter_info, &caret, doc, project, lsp, config_properties);
            let completion_rect = completion_id.and_then(|id| ui.ctx().memory(|memory| memory.area_rect(id)));
            parameter_info.paint(ui, &shell_out.base, doc, &caret, pane_rect, completion_rect);
        } else {
            parameter_info.clear();
        }
    }

    // Hover docs (`PLAN.md` Track 20 Phase 3): tracks the pointer's dwell
    // time over whatever identifier it's currently sitting on and fires a
    // `textDocument/hover` request once it's rested there long enough (see
    // `hover::HoverState::update`'s own doc comment). Skipped entirely
    // while the completion popup shows something — the two would otherwise
    // visually collide over the same screen area for no useful combination,
    // the same reasoning that never has both a completion popup and a
    // hover tooltip open at once for any real editor. `hover_pos()` (not
    // `interact_pointer_pos()`) is what egui's own tooltips key off too:
    // `None` while a drag (a text selection) is in progress, which is
    // exactly when a hover popup would be the most unwelcome.
    if popup_is_painted {
        hover.clear();
    } else {
        let hover_id = egui::Id::new(("hover_popup", widget_id));
        // The tooltip is anchored directly beneath the identifier the
        // pointer is on (`completion::popup_position`), so a couple of
        // pixels of downward drift puts the pointer inside the tooltip's
        // own `Order::Foreground` area — at which point egui stops
        // reporting the text area underneath as hovered at all, `update`
        // below would drop the tracked hover, and the tooltip the user was
        // reaching for would vanish and only come back after another full
        // `HOVER_DELAY`. Freezing the whole hover state while the pointer
        // is over the tooltip breaks that flicker loop. Gated on
        // `has_content` because `area_rect` keeps answering with the last
        // rect an id was shown at, which would otherwise let a stale
        // rectangle from an already-dismissed tooltip freeze this forever.
        let tooltip = ui.ctx().memory(|mem| mem.area_rect(hover_id));
        if !hover.has_pointer(ui.ctx().pointer_hover_pos(), tooltip) {
            let hovered = shell_out
                .base
                .response
                .hover_pos()
                .and_then(|pos| super::hover::hovered_span(&shell_out.base, &doc.buffer, pos));
            if hover.belongs_to(widget_id, hovered.is_some()) {
                hover.update(doc, hovered, lsp);
            }
        }
        if hover.belongs_to(widget_id, false) {
            hover.update_variable(doc, parser.as_ref(), debug_state);
            hover.paint(ui, hover_id, &shell_out.base, &doc.buffer, pane_rect, debug_state);
        }
    }

    // Quick-fix intention actions (`PLAN.md` Track 15 Phase 1): re-requests
    // whenever the caret's own line or its diagnostic changes; painting
    // (which needs the gutter's own left edge, not available yet at this
    // point in the frame) happens later, alongside the fold gutter.
    // `text_area::peek_caret` (the *persisted* caret), not `shell_out.
    // caret` — the latter is `None` exactly when the widget isn't focused
    // this exact frame (`ShellOutput::caret`'s own doc comment), which
    // clicking the lightbulb itself below causes: it's a separate `ui.
    // interact` in the same frame, and egui clears the text area's own
    // focus for any click outside its rect. Reading the persisted value
    // instead means the lightbulb survives being clicked, rather than
    // vanishing the instant it's interacted with.
    if let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id) {
        let caret_line = doc.buffer.char_to_line(caret.primary.min(doc.buffer.len_chars()));
        code_action_gutter.update(doc, caret_line, lsp);
    } else {
        code_action_gutter.clear();
    }
    // Alt+Enter (stripped from this frame's queue above) opens the picker for
    // whatever offer `update` just resolved for the caret line, if any, or else
    // for the imports of the name or the operator at the caret.
    if alt_enter_quickfix {
        *completion = None;
        if !code_action_gutter.open_picker()
            && !doc.read_only
            && !lsp.completion_server(doc).knows_the_project()
            && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
        {
            let mut name = super::multi_cursor::word_range_at(&old_text, caret.primary);
            if name.is_empty() {
                name = super::multi_cursor::operator_range_at(&old_text, caret.primary);
            }
            if !name.is_empty() {
                code_action_gutter.look_for_imports(doc, doc.buffer.char_to_line(name.start), name);
            }
        }
    }
    if let Some(name) = code_action_gutter.looked_for() {
        let word: String = old_text.chars().skip(name.start).take(name.len()).collect();
        find_imports(code_action_gutter, doc, parser, project, lsp, config_properties, &old_text, name);
        if code_action_gutter.looked_for().is_none() && !code_action_gutter.is_picking() {
            crate::errors::report(last_error, msg::no_import_found(&word));
        }
    }

    // While Ctrl is held over an identifier the Ctrl+Click below would
    // actually act on, swap the cursor to a pointing hand — the same
    // hovered-span test the click handler itself uses (`hover_pos()`, not
    // `interact_pointer_pos()`, so this reacts to the pointer just resting
    // there, no click needed), giving the same "this is clickable" cue a
    // browser gives over a real hyperlink before Ctrl+Click resolves
    // anywhere. `set_cursor_icon` only takes effect for the rest of this
    // frame — egui resets it to the default every frame — so this has to
    // run on every frame the condition holds, not just once.
    if ui.input(|i| i.modifiers.command)
        && let Some(pos) = shell_out.base.response.hover_pos()
        && super::hover::hovered_span(&shell_out.base, &doc.buffer, pos).is_some()
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // Go to definition (`PLAN.md` Track 20 Phase 4): Ctrl+Click an
    // identifier to request `textDocument/definition` and jump there via
    // `pending_navigation` (`app.rs`), the same cross-tab jump primitive
    // the HTTP route map and a clicked compiler-error row both already
    // use. Resolving *which* identifier was clicked reuses `hover`'s own
    // span logic (`hovered_span`) rather than duplicating it — the "is the
    // pointer really on a symbol, not just nearest one" problem is
    // identical either way, just against `interact_pointer_pos()` (the
    // click's own position) instead of `hover_pos()`. `goto_definition`
    // itself only tracks the async request/reply; nothing is painted here.
    if ui.input(|i| i.modifiers.command && i.pointer.primary_clicked())
        && let Some(pos) = shell_out.base.response.interact_pointer_pos()
        && let Some(span) = super::hover::hovered_span(&shell_out.base, &doc.buffer, pos)
    {
        let text = doc.buffer.to_string();
        goto_definition.request(doc, char_to_byte(&text, span.start), lsp);
    }

    // Peek definition (`PLAN.md` Track 17 Phase 1): Alt+F12 requests
    // `textDocument/definition` at the current caret and shows the result
    // inline via `peek.paint` below, rather than jumping there — unlike
    // Ctrl+Click above, this never touches `pending_navigation` or opens/
    // switches a tab, so the main editor's own tab and scroll position stay
    // completely undisturbed, exactly the point of a *peek*. `text_area::
    // peek_caret` (not `shell_out.caret`, which is only set on an edit/
    // click this exact frame) is this widget's own "read the persisted
    // caret regardless of what happened this frame" accessor — the same one
    // `alt_click_prior_primary` above already uses for the same reason.
    if ui.input(|i|shortcut::pressed(i, Key::F12, |held| held.alt))
        && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
    {
        let text = doc.buffer.to_string();
        peek.request(doc, caret.primary, char_to_byte(&text, caret.primary), lsp);
    }
    peek.update(lsp, doc, project.map(|p| p.root.as_path()));
    peek.paint(
        ui,
        egui::Id::new(("peek_popup", widget_id)),
        &shell_out.base,
        &doc.buffer,
        pane_rect,
    );

    // Find references (`PLAN.md` Track 20 Phase 6): Shift+F12 requests
    // `textDocument/references` at the current caret and lists every hit
    // in a popup (`find_references.paint` below) — same caret-source
    // reasoning as Alt+F12's own Peek definition just above.
    if ui.input(|i|shortcut::pressed(i, Key::F12, |held| held.shift))
        && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
    {
        let text = doc.buffer.to_string();
        find_references.request(doc, caret.primary, char_to_byte(&text, caret.primary), lsp);
    }
    find_references.update(lsp, doc);
    find_references.paint(
        ui,
        egui::Id::new(("find_references_popup", widget_id)),
        &shell_out.base,
        &doc.buffer,
        pane_rect,
    );

    // Rename symbol (`PLAN.md` Track 20 Phase 7): F2 opens an inline "new
    // name" box pre-filled with the identifier under the caret —
    // `rename_box.paint` below renders it and hands a confirmed Enter
    // back through `take_confirmed`, which `app.rs` polls once a frame to
    // actually fire `textDocument/rename` (`crate::rename::RenameState`,
    // an app.rs-level concern since applying the reply's `WorkspaceEdit`
    // can touch files well beyond this one tab).
    if ui.input(|i| i.key_pressed(Key::F2))
        && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
    {
        rename_box.start(doc, caret.primary);
    }
    rename_box.paint(
        ui,
        egui::Id::new(("rename_box", widget_id)),
        &shell_out.base,
        &doc.buffer,
        pane_rect,
    );

    // Passive, read-only highlight of every occurrence of the word under
    // (or touching) the cursor — distinct from `Ctrl+D`'s *active*
    // multi-cursor editing, so it only applies with a collapsed cursor and
    // no multi-cursor selections active, to avoid competing visually with
    // either. Uses `shell_out.caret` (post-frame), the same source
    // Ctrl+D/Ctrl+J already read for real, non-test usage — this is purely
    // a display concern, not an edit, so there's no interception timing to
    // get right here.
    if doc.extra_selections.is_empty()
        && let Some(primary_caret) = shell_out.caret
        && primary_caret.is_collapsed()
    {
        let word_range = multi_cursor::word_range_at(&old_text, primary_caret.primary);
        if !word_range.is_empty() {
            let word = &old_text[char_to_byte(&old_text, word_range.start)..char_to_byte(&old_text, word_range.end)];
            let occurrences = occurrences_for(ui, widget_id, doc.buffer.revision(), &old_text, word);
            paint_occurrence_highlights(ui, &shell_out.base, &doc.buffer, &occurrences);
        }
    }

    // Find in file (Ctrl+F): the bar is drawn by `panels::tabs` above this
    // editor; its matches are painted here, over the rows just shaped.
    super::find::paint_matches(ui, widget_id, &doc.buffer, &shell_out.base);

    // Bracket-pair highlighting: same collapsed-cursor gate as the
    // occurrence highlight above (a selection means there's no single
    // cursor position to check bracket-adjacency against), plus requiring
    // a parsed tree — brackets are a tree-sitter-derived concept, so a file
    // with no recognized language (no `parser`) just skips this, same as
    // every other tree-driven feature in this file.
    if doc.extra_selections.is_empty()
        && let Some(primary_caret) = shell_out.caret
        && primary_caret.is_collapsed()
        && let Some((tree, language)) = parser.as_ref().and_then(|p| p.tree().map(|t| (t, p.language())))
    {
        let cursor_byte = char_to_byte(&old_text, primary_caret.primary);
        if let Some(pair) = syntax::bracket_match(tree, &old_text, language, cursor_byte) {
            paint_bracket_match(ui, &shell_out.base, &doc.buffer, pair);
        }
    }

    if view_settings.show_indent_guides {
        paint_indent_guides(ui, &shell_out.base, &doc.buffer, indent_settings);
    }
    if view_settings.show_whitespace {
        paint_whitespace(ui, &shell_out.base, &doc.buffer);
    }

    // Several independent sources feeding one squiggle pipeline (see
    // `Document::analyzer_diagnostics`'s own doc comment for why they're
    // separate fields) — gathered into one slice here, at paint time,
    // rather than a fifth stored field, since the cost scales with this
    // one document's own diagnostic count, not project size. References,
    // not clones: this runs on *every* frame the editor is visible (idle
    // cursor-blink frames included), and a `Diagnostic` owns its message
    // `String`, so cloning meant allocating one string per diagnostic per
    // frame purely to hand the painter something it only ever reads.
    let mut all_diagnostics: Vec<&Diagnostic> = doc
        .diagnostics
        .iter()
        .chain(doc.analyzer_diagnostics.values().flatten())
        .chain(doc.lsp_diagnostics.iter())
        .collect();
    // What is painted last covers the rest, so an error must come after any
    // warning on the same text.
    all_diagnostics.sort_by_key(|diagnostic| diagnostic.severity == fg_core::Severity::Error);
    // F8 / Shift+F8 walk this file's diagnostics, in file order, wrapping
    // at the ends. Before this, reaching a problem meant scrolling until a
    // squiggle appeared — which is only possible for someone who already
    // knows there is one and roughly where.
    let next_diagnostic = ui.input(|i| shortcut::pressed(i, Key::F8, |held| !held.shift));
    let previous_diagnostic = ui.input(|i| shortcut::pressed(i, Key::F8, |held| held.shift));
    if (next_diagnostic || previous_diagnostic) && !all_diagnostics.is_empty() {
        let caret = text_area::peek_caret(ui.ctx(), widget_id).map_or(0, |caret| caret.primary);
        let caret_byte = char_to_byte(&old_text, caret);
        if let Some(target) = neighbouring_diagnostic(&all_diagnostics, caret_byte, next_diagnostic) {
            manual_caret = Some(Caret::at(byte_to_char(&old_text, target.min(old_text.len()))));
        }
    }

    paint_diagnostics(ui, &shell_out.base, &doc.buffer, &old_text, &all_diagnostics);
    paint_diagnostic_ruler(ui, &shell_out.base, &doc.buffer, &old_text, &all_diagnostics);
    paint_extra_selections(ui, &shell_out.base, &doc.buffer, &doc.extra_selections);
    // The diff bar sits flush against the text's own left edge (the
    // innermost sliver of the gutter, reserved above via `diff_gutter_
    // width`); line numbers right-align against what's left of the gutter
    // once that sliver is set aside, so their own position is unaffected by
    // whether a diff bar is present this frame or not.
    paint_line_numbers(
        ui,
        &shell_out.base,
        gutter_left + gutter_width - diff_gutter_width - coverage_gutter_width - GUTTER_PADDING,
        gutter_font_id,
        ui.visuals().dark_mode,
    );
    diff_gutter::paint_diff_gutter(
        ui,
        &shell_out.base,
        &doc.diff_hunks,
        gutter_left + gutter_width,
        dark_mode,
    );
    coverage_gutter::paint_coverage_gutter(
        ui,
        &shell_out.base,
        &doc.coverage_lines,
        gutter_left + gutter_width - diff_gutter_width,
        dark_mode,
    );
    if view_settings.show_inline_blame
        && let Some(primary_caret) = shell_out.caret
    {
        let cursor_line = doc
            .buffer
            .char_to_line(primary_caret.primary.min(doc.buffer.len_chars()));
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        paint_blame_annotation(
            ui,
            &shell_out.base,
            &doc.blame,
            cursor_line,
            now_unix,
            FontId::new(font_size, editor_font.family()),
            dark_mode,
        );
    }
    // Immediately right of the quick-fix lightbulb and left of the fold
    // column, so the run marker sits in the same "actions on this line"
    // band rather than among the line numbers.
    if run_gutter_width > 0.0
        && let Some(request) = run_gutter::show_run_gutter(
            ui,
            &shell_out.base,
            &main_entries,
            doc.language.is_some_and(syntax::is_debuggable),
            &id_salt,
            gutter_left + breakpoint_gutter_width + code_action_width,
            dark_mode,
        )
    {
        *run_request = Some(request);
    }
    if counterpart_gutter_width > 0.0
        && let Some(line) = counterpart_gutter::show_counterpart_gutter(
            ui,
            &shell_out.base,
            &counterpart_lines,
            &id_salt,
            gutter_left + breakpoint_gutter_width + code_action_width + run_gutter_width,
            dark_mode,
        )
    {
        *counterpart_request = Some(line);
    }
    folding::show_fold_gutter(
        ui,
        &shell_out.base,
        &folds,
        &mut doc.folded_lines,
        &id_salt,
        gutter_left + breakpoint_gutter_width + code_action_width + run_gutter_width + counterpart_gutter_width,
        dark_mode,
    );
    folding::paint_collapsed_markers(ui, &shell_out.base, &folds, &doc.folded_lines, dark_mode);
    let code_action_id = egui::Id::new(("code_action_popup", widget_id));
    let is_picked = code_action_gutter.paint(
        ui,
        code_action_id,
        &shell_out.base,
        &doc.buffer,
        gutter_left + breakpoint_gutter_width,
        pane_rect,
        dark_mode,
    );
    if is_picked {
        ui.memory_mut(|mem| mem.request_focus(widget_id));
    }
    if breakpoint_gutter_width > 0.0 {
        // The focused editor's alone: a file split in two panes is shown twice.
        if ui.memory(|m| m.has_focus(widget_id))
            && ui.input(|i| shortcut::pressed(i, Key::F9, |held| held.is_none()))
            && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
        {
            let at = caret.primary.min(doc.buffer.len_chars());
            breakpoint_gutter::toggle(doc, doc.buffer.char_to_line(at));
        }
        breakpoint_gutter::show_breakpoint_gutter(
            ui,
            &shell_out.base,
            doc,
            widget_id,
            gutter_left,
            dark_mode,
        );
    }
    // The debuggee's own paused line (`PLAN.md` Track 23 Phase 2) — only
    // painted for the document it's actually paused in, matching the path
    // `DebugState::paused_location` reports.
    if let Some((paused_path, paused_line)) = debug_state.paused_location()
        && paused_path == doc.path
    {
        paint_paused_line_highlight(ui, &shell_out.base, paused_line, dark_mode);
    }

    // Sticky scroll: pin the enclosing class/method header line(s) at the top
    // of the viewport while their body scrolls under them. Painted last so it
    // occludes everything else at the top edge (that's the point — the band
    // is opaque). Tree-driven (Java only today), so a no-parser file skips it
    // like every other tree feature.
    //
    // The top visible *logical* line is found by hit-testing at the
    // viewport's top edge (`char_offset_for_pos`, the same inverse the
    // Alt+Click path uses) and mapping that char to its line — not by
    // counting shaped rows. That distinction matters once Phase 4 brings
    // word-wrap back to this widget: a wrapped line spans several rows but
    // is one logical line, so a raw row count would drift and pin the wrong
    // header, where hit-testing stays wrap-correct. The enclosing scopes
    // come from the reparsed tree via `doc.buffer`, whose line indices
    // match the displayed text's (auto-indent/auto-pair only ever add
    // characters, never lines, so the two agree even if they differ by a few
    // whitespace bytes on the exact frame of such an edit).
    if view_settings.show_sticky_scroll
        && let Some((tree, language)) = parser.as_ref().and_then(|p| p.tree().map(|t| (t, p.language())))
    {
        let top_pos = egui::pos2(shell_out.base.content_origin.x, ui.clip_rect().top());
        let top_char = text_area::char_offset_for_pos(&shell_out.base, &doc.buffer, top_pos);
        let line_count = doc.buffer.len_lines();
        let top_line = doc.buffer.char_to_line(top_char.min(doc.buffer.len_chars()));
        if top_line > 0 && line_count > 0 {
            let top_byte = doc.buffer.line_to_byte(top_line.min(line_count - 1));
            let scope_lines: Vec<usize> = syntax::enclosing_scope_starts_in(tree, &old_text, top_byte, language)
                .into_iter()
                .map(|byte| doc.buffer.byte_to_line(byte))
                .collect();
            let pin_lines = sticky_headers_to_pin(&scope_lines, top_line, STICKY_MAX_DEPTH);
            if !pin_lines.is_empty() {
                let headers: Vec<String> = pin_lines
                    .iter()
                    .map(|&line| doc.buffer.line(line).chars().collect())
                    .collect();
                let sticky_font = FontId::new(font_size, editor_font.family());
                paint_sticky_scroll(ui, &shell_out.base, &headers, sticky_font, ui.visuals().dark_mode);
            }
        }
    }

    // Redraws the border `egui::TextEdit` used to paint around itself —
    // highlighted while focused, subdued otherwise — same stroke choice
    // `TextEdit`'s own frame logic makes (`ui.visuals().selection.stroke`
    // focused, `widgets.inactive.bg_stroke` otherwise), so swapping to the
    // virtualized shell didn't also silently drop this cue that the pane is
    // (or isn't) the one keystrokes go to. Painted last so it isn't drawn
    // over by sticky scroll or any other overlay above.
    if view_settings.show_editor_outline {
        let stroke = if shell_out.caret.is_some() {
            ui.visuals().selection.stroke
        } else {
            ui.visuals().widgets.inactive.bg_stroke
        };
        // `Inside`, not `Outside`: the top and left edges of `editor_rect`
        // sit exactly on the surrounding `ScrollArea`/`horizontal`'s own
        // clip rect, so a stroke drawn *outside* those edges (half past the
        // boundary) was silently clipped away there — only the bottom/right
        // edges (with slack beyond them) ever showed up.
        ui.painter().rect_stroke(
            editor_rect,
            ui.visuals().widgets.inactive.corner_radius,
            stroke,
            egui::StrokeKind::Inside,
        );
    }

    // Auto-indent inserts content *before* where the widget placed the
    // cursor (unlike auto-pair, which only ever inserts after it), so the
    // cursor needs to be pushed forward past the inserted indentation
    // manually. The multi-cursor paths above reuse the same mechanism to
    // land the primary cursor after a multi-edit or a Ctrl+D word/
    // occurrence jump.
    // Last, because a click on a menu takes the focus away from the text area
    // when it is drawn.
    if take_focus {
        ui.memory_mut(|mem| mem.request_focus(widget_id));
    }
    if let Some(caret) = manual_caret {
        text_area::set_caret(ui.ctx(), widget_id, caret);
    }
}

/// Overrides the persisted caret for the document at `path` to `char_offset`
/// and gives its widget keyboard focus — the HTTP route map's
/// jump-to-handler, and the one place outside this module
/// needs to reach into `text_area`'s otherwise-internal caret storage. Wraps
/// `text_area::set_caret`/`Caret::at` and the exact same `Id::new`
/// computation `show`'s own `widget_id` uses, so a caller (`app.rs`) never
/// needs to touch `Caret`/`text_area` — both stay `pub(super)`, reachable
/// only from within `widgets::editor` — or duplicate that `Id` computation
/// itself.
///
/// The focus request matters as much as the caret move: `shell::show`'s own
/// `has_focus` only ever becomes true from a real click/drag on the widget
/// or already having had focus last frame (see its own doc comment on read-
/// before-shape timing) — nothing about moving the persisted caret alone
/// makes a widget focused, so without this, a jump would land the cursor at
/// the right position but leave the pane looking (and behaving) unfocused,
/// e.g. no blinking caret, arrow keys not landing there. Called ahead of
/// `tabs::show`/`editor::show` in the same frame (see `app.rs`'s own call
/// site), so `ui.memory(|m| m.has_focus(id))` already sees it as focused
/// the very first time that document's widget runs this frame — no extra
/// frame of delay needed for focus, unlike the caret move itself.
pub fn jump_to(ctx: &egui::Context, path: &std::path::Path, char_offset: usize) {
    let widget_id = egui::Id::new(path.to_string_lossy().into_owned());
    text_area::set_caret(ctx, widget_id, Caret::at(char_offset));
    ctx.memory_mut(|m| m.request_focus(widget_id));
}

/// `jump_to`, with `start..end` (chars) selected and the caret at `end`: a
/// find-in-files result arrives with its match selected.
pub fn select_range(ctx: &egui::Context, path: &std::path::Path, start: usize, end: usize) {
    jump_to(ctx, path, end);
    let widget_id = egui::Id::new(path.to_string_lossy().into_owned());
    text_area::set_caret(ctx, widget_id, Caret { primary: end, anchor: start });
}

/// Records `before` as an undo step in every editor pane showing `path`, for
/// an edit made to an open document from outside the editor widget (a
/// language server's rename or quick fix, a version restored from local
/// history), so Ctrl+Z in the editor puts the text back like any other edit.
/// Call it before writing the new text into the buffer.
pub fn record_undo_step(ctx: &egui::Context, path: &std::path::Path, before: &str) {
    // Two panes at most (`PLAN.md` Track 11); a pane that never showed
    // `path` has no history and `record_edit` leaves it alone.
    for pane in 0..2 {
        text_area::record_edit(ctx, editor_id(path, pane), before);
    }
}

/// Gives `path`'s editor (pane 0) the keyboard focus and leaves its caret
/// where it was: `jump_to` without the caret move, for a document that is
/// already open.
pub fn focus(ctx: &egui::Context, path: &std::path::Path) {
    let widget_id = egui::Id::new(editor_id_salt(path, 0));
    ctx.memory_mut(|m| m.request_focus(widget_id));
}

/// The active language's live templates (from its extension) and any
/// user-defined overrides for it (`custom_templates.for_language`) — the
/// pairing both the Tab-trigger interception and the completion popup's
/// `Template` candidate sourcing/acceptance need, factored out once a second
/// and third call site wanted it.
fn language_template_tables(
    language: Option<Language>,
    custom_templates: &UserTemplates,
) -> (Vec<templates::Template>, &[templates::UserTemplate]) {
    match language {
        Some(language) => (
            syntax::language_snippets(language),
            custom_templates.for_language(language.id()),
        ),
        None => (Vec::new(), &[]),
    }
}

/// The popup for the word `current_run`, which starts at `anchor_byte`. Where
/// it names something new, the names its type suggests come first and no
/// template fits.
fn word_popup(
    text: &str,
    anchor_byte: usize,
    current_run: &str,
    language: Option<Language>,
    parser: &Option<IncrementalParser>,
    custom_templates: &UserTemplates,
) -> CompletionState {
    let mut candidates = word_completion_candidates(text, current_run, language, custom_templates);
    let tree = parser.as_ref().and_then(|parser| parser.tree());
    let new_names = tree.zip(language).and_then(|(tree, language)| syntax::declared_names(tree, text, language, anchor_byte));
    let Some(new_names) = new_names else { return CompletionState::open_for_a_word(anchor_byte, candidates) };
    candidates.retain(|item| item.kind != CompletionKind::Template && !new_names.contains(&item.label));
    candidates.extend(new_names.into_iter().map(|label| CompletionItem {
        label,
        kind: CompletionKind::NewName,
        detail: None,
        has_params: false,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    }));
    CompletionState::open_for_a_new_name(anchor_byte, candidates)
}

/// Word-completion's real candidate source, fed into
/// `CompletionState::open` by both the `Ctrl+Space` and just-typed-character
/// triggers above: every distinct identifier-shaped token already in `text`
/// (`templates::identifiers_in`, excluding `current_run` — the word
/// currently being typed itself), the active language's live-template
/// triggers (built-in + user-defined, plus the always-on global group) as
/// `Template` candidates, and — Java/Kotlin only — the language's own
/// keyword list as `Keyword` candidates.
fn word_completion_candidates(
    text: &str,
    current_run: &str,
    language: Option<Language>,
    custom_templates: &UserTemplates,
) -> Vec<CompletionItem> {
    let keywords = language.map(syntax::language_keywords).unwrap_or_default();
    // A keyword the text has is listed once, as one.
    let known: HashSet<&str> = keywords.iter().map(String::as_str).chain([current_run]).collect();
    let mut candidates: Vec<CompletionItem> = templates::identifiers_in(text)
        .into_iter()
        .filter(|word| !known.contains(word.as_str()))
        .map(|label| CompletionItem {
            label,
            kind: CompletionKind::Word,
            detail: None,
            has_params: false,
            is_common: false,
            lambda: None,
            import: None,
            written: None,
        })
        .collect();

    let (language_templates, language_custom) = language_template_tables(language, custom_templates);
    let template_labels = language_templates
        .into_iter()
        .map(|t| t.trigger)
        .chain(language_custom.iter().map(|t| t.trigger.clone()))
        .chain(templates::global_templates().into_iter().map(|t| t.trigger))
        .chain(custom_templates.global.iter().map(|t| t.trigger.clone()));
    candidates.extend(template_labels.map(|label| CompletionItem {
        label,
        kind: CompletionKind::Template,
        detail: None,
        has_params: false,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    }));

    candidates.extend(keywords.into_iter().map(|label| CompletionItem {
        label,
        kind: CompletionKind::Keyword,
        detail: None,
        has_params: false,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    }));

    candidates
}

/// Has `state`, the popup of a word, show the members it may name and what
/// other files declare that starts like it, unless a language server tells of
/// them.
#[expect(clippy::too_many_arguments, reason = "all of it is `show`'s own state, asked while a popup is open")]
fn follow_names(
    state: &mut CompletionState,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    project: Option<&Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &crate::panels::config_properties::ConfigPropertiesState,
    text: &str,
    cursor_byte: usize,
) {
    let Some(tree) = parser.as_ref().and_then(|parser| parser.tree()) else { return };
    let Some(language) = doc.language.filter(|_| !lsp.completion_server(doc).knows_the_project()) else { return };
    let library = config_properties.type_library.library();
    state.follow_members(text, library.as_ref().map(address_of), |byte| {
        let free_members = config_properties.free_members.found();
        let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
        implicit_members(language, tree, text, byte, known)
    });
    state.follow_names(text, cursor_byte, |word, byte| {
        let free_members = config_properties.free_members.found();
        let names = Names { free_members: &free_members, library: library.as_deref(), path: &doc.path };
        names.fitting(word, tree, text, language, byte)
    });
}

/// Has `gutter` offer the imports of the `name` (in chars) in `text`, as far as
/// what the project and its libraries declare has been read by now.
#[expect(clippy::too_many_arguments, reason = "all of it is `show`'s own state, asked once per Alt+Enter")]
fn find_imports(
    gutter: &mut CodeActionGutter,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    project: Option<&fg_core::Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    text: &str,
    name: std::ops::Range<usize>,
) {
    let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
    let tree = parser.as_ref().and_then(|parser| parser.tree());
    let Some((language, tree)) = doc.language.zip(tree) else { return gutter.set_imports(doc, Vec::new(), true) };
    config_properties.type_library.ensure_opened(language, has_no_server);
    if let Some(project) = project {
        config_properties.free_members.refresh(language, project, true);
    }
    let library = config_properties.type_library.library();
    let free_members = config_properties.free_members.found();
    let names = Names { free_members: &free_members, library: library.as_deref(), path: &doc.path };
    let range = char_to_byte(text, name.start)..char_to_byte(text, name.end);
    let mut imports = names.imports_of(&text[range.clone()], tree, text, language, range.start);
    let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
    imports.extend(extension_imports(language, tree, text, range.start, known));
    let is_all = !config_properties.type_library.loading() && !config_properties.free_members.reading();
    gutter.set_imports(doc, imports, is_all);
}

/// How the language's extension wants completion to work at `byte`, if the
/// plain word rule does not fit there.
fn completion_site_at(
    language: Option<Language>,
    parser: &Option<IncrementalParser>,
    text: &str,
    byte: usize,
) -> Option<fg_extension::CompletionSite> {
    syntax::completion_site(parser.as_ref()?.tree()?, text, language?, byte)
}

/// The byte the word being typed at `cursor_char` starts at: the extension's
/// answer, else the run of identifier characters before it.
fn completion_word_start(site: Option<fg_extension::CompletionSite>, text: &str, cursor_char: usize) -> usize {
    match site {
        Some(site) => site.word_start,
        None => char_to_byte(text, word_before_cursor(text, cursor_char).start),
    }
}

/// A popup holding only the language server's answer, empty until it lands.
/// `None` when no server is running for the document.
fn server_popup(
    doc: &mut Document,
    lsp: &mut crate::lsp_state::LspState,
    anchor_byte: usize,
    cursor_byte: usize,
) -> Option<CompletionState> {
    let mut state = CompletionState::open(anchor_byte, Vec::new());
    state.ask_server(doc, lsp, cursor_byte, crate::lsp_state::CompletionTrigger::Typing);
    state.has_pending_lsp().then_some(state)
}

/// `text` as it will be once the member after the `.` ending at `byte` has a
/// name, and its tree. A `.` with nothing after it can break the parse of the
/// whole class around it (`this.` right before the method's `}`), which would
/// then have no members to offer. `text` must be what `parser` last parsed.
fn with_a_member_named(parser: &mut IncrementalParser, text: &str, byte: usize) -> (Tree, String) {
    let mut completed = text.to_string();
    if !text[byte..].starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        completed.insert(byte, 'x');
    }
    let tree = parser.parse_aside(&completed, syntax::diff_edit(text, &completed));
    (tree, completed)
}

/// Whether a `.` typed after `before` asks for the members of what is there: a
/// name, a call, a string or an indexed value, or one of these followed by `?`
/// or `!` (`foo?.`, `foo!!.`). It may be on a line of its own, below them.
fn ends_a_receiver(before: &str) -> bool {
    let trimmed = before.trim_end();
    let blanks = &before[trimmed.len()..];
    (blanks.is_empty() || blanks.contains('\n'))
        && trimmed.ends_with(|c: char| {
            c.is_alphanumeric() || matches!(c, '_' | ')' | ']' | '}' | '"' | '\'' | '`' | '?' | '!')
        })
}

/// Dot-completion's candidates — the one entry point the trigger above
/// calls. What is written before the `.`, of which `receiver` is the last
/// word, is resolved by whichever extension models `language`
/// (`syntax::receiver_type`): the type the cursor sits in for `this`, its
/// supertype for `super`, a variable's declared type, or a type named itself
/// (its static members), then the type of each member that follows. The last
/// type's members come from this file, from the project file named after the
/// type (`codegen::find_type_source_of_any`), be it in another language that
/// `language` reads, or from the library, plus, for a value, the
/// inherited ones found the same way and the functions of the project and its
/// libraries that extend one of those types (`syntax::FreeMember`). Anything
/// unresolvable, or without members, is
/// `None`: don't open the popup, not an error. A language no extension models
/// never resolves at all.
fn dot_completion_candidates(
    language: Language,
    tree: &Tree,
    source: &str,
    cursor_byte: usize,
    receiver: &str,
    known: KnownTypes,
) -> Option<Vec<CompletionItem>> {
    let found = syntax::receiver_type(tree, source, language, cursor_byte, receiver)?;
    let edited = Rc::new(ParsedFile {
        language,
        tree: tree.clone(),
        source: source.to_string(),
    });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(cursor_byte);
    Some(types.offered(found, &edited)?).filter(|items| !items.is_empty())
}

/// What the word that starts at `byte` may name without a receiver: the members
/// of what `this` is there and around it (`syntax::implicit_receivers`). A
/// nearer one hides those of its name, and what every value has is left out:
/// nobody looks for `equals` there.
fn implicit_members(language: Language, tree: &Tree, source: &str, byte: usize, known: KnownTypes) -> Vec<CompletionItem> {
    let receivers = syntax::implicit_receivers(tree, source, language, byte);
    if receivers.is_empty() {
        return Vec::new();
    }
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(byte);
    let mut offered: Vec<CompletionItem> = Vec::new();
    for receiver in receivers {
        let nearer: HashSet<(String, bool)> =
            offered.iter().map(|item| (item.label.clone(), item.kind == CompletionKind::Method)).collect();
        let mut items = types.offered(receiver.clone(), &edited).unwrap_or_default();
        // Without it there is no such `this`. One import at a time: its own is
        // the one that is missed first.
        if let Some(import) = types.import_of_this(&receiver) {
            items.iter_mut().filter(|item| item.import.is_none()).for_each(|item| item.import = Some(import.clone()));
        }
        offered.extend(items.into_iter().filter(|item| !item.is_common && !nearer.contains(&(item.label.clone(), item.kind == CompletionKind::Method))));
    }
    offered
}

/// What the file may import of what extends the type of the value that the word
/// at `byte` is called on, or of a `this` around it (`syntax::extension_targets`),
/// each in full: those of the nearest that has the function.
fn extension_imports(language: Language, tree: &Tree, source: &str, byte: usize, known: KnownTypes) -> Vec<String> {
    let targets = syntax::extension_targets(tree, source, language, byte);
    if targets.is_empty() {
        return Vec::new();
    }
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(byte);
    targets.into_iter().flat_map(|alternatives| imports_of_any(alternatives, &types, &edited)).collect()
}

/// The imports of the first of `targets` there is something of, none when
/// `edited` has it.
fn imports_of_any(targets: Vec<CallTarget>, types: &TypeLookup, edited: &Rc<ParsedFile>) -> Vec<String> {
    for CallTarget { owner, name, .. } in targets {
        let mut items = types.offered(owner, edited).unwrap_or_default();
        items.retain(|item| item.label == name);
        // A function is the one called, where a property may have a value to call.
        let is_told = items.iter().any(|item| item.kind == CompletionKind::Method);
        let mut imports: Vec<String> = Vec::new();
        for import in items.into_iter().filter_map(|item| item.import) {
            // Overloads read the same.
            if !imports.contains(&import) {
                imports.push(import);
            }
        }
        if is_told || !imports.is_empty() {
            return imports;
        }
    }
    Vec::new()
}

/// What a type seen as `view` has of those it extends.
fn inherited_view(view: MemberView) -> Option<MemberView> {
    match view {
        MemberView::Inside | MemberView::Inherited => Some(MemberView::Inherited),
        MemberView::Outside => Some(MemberView::Outside),
        MemberView::StaticWithInherited | MemberView::StaticInside | MemberView::InheritedStatic => Some(MemberView::InheritedStatic),
        MemberView::Static | MemberView::Constructors | MemberView::Overridable => None,
    }
}

/// What tells `library` from another one opened later.
fn address_of(library: &std::sync::Arc<dyn TypeLibrary>) -> usize {
    std::sync::Arc::as_ptr(library).addr()
}

/// Looks up what the call `info` wants to know of may take, in the project's
/// files and the libraries.
fn find_signatures(
    info: &mut ParameterInfoState,
    caret: &parameter_info::Caret,
    doc: &Document,
    project: Option<&Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
) {
    let address = |library: &Option<std::sync::Arc<dyn TypeLibrary>>| library.as_ref().map(address_of);
    config_properties.type_library.poll();
    if info.wanted(address(&config_properties.type_library.library())).is_none() {
        return;
    }
    let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
    config_properties.type_library.refresh(caret.language, has_no_server);
    let library = config_properties.type_library.library();
    let Some(start) = info.wanted(address(&library)) else { return };
    let free_members = config_properties.free_members.found();
    let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
    let tree = caret.parser.and_then(|parser| parser.tree());
    let found = tree.map(|tree| called_members(caret.language, tree, caret.text, start, known)).unwrap_or_default();
    let signatures = found.iter().map(|member| parameter_info::Signature::of_member(caret.language, member)).collect();
    info.set_found(signatures, address(&library));
}

/// What the call whose arguments start at `start` may be of: the methods, or
/// what creates a value, of the first type that has any, else the functions
/// declared outside of any type.
fn called_members(language: Language, tree: &Tree, source: &str, start: usize, known: KnownTypes) -> Vec<TypeMember> {
    let targets = syntax::call_targets(tree, source, language, start);
    if targets.is_empty() {
        return Vec::new();
    }
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(start);
    let unqualified = targets.iter().find(|target| target.is_unqualified).map(|target| target.name.clone());
    let of_types = targets.into_iter().map(|target| types.overloads(target, &edited)).find(|found| !found.is_empty());
    of_types.or_else(|| unqualified.map(|name| types.free_overloads(&name, &edited))).unwrap_or_default()
}

/// The types that a file has from what its own extend, declared inside of them.
pub(super) struct TypesInherited<'a> {
    /// By their own names. Constants too, which read the same.
    names: HashSet<String>,
    /// What of the library is extended, by its names in full.
    of_library: Vec<String>,
    library: &'a dyn TypeLibrary,
}

impl TypesInherited<'_> {
    pub fn has(&self, name: &str) -> bool {
        self.names.contains(name) || self.of_library.iter().any(|holder| self.library.has_type(&format!("{holder}.{name}")))
    }
}

/// Those of the file at `path`, whose text is `source`. `None` when something it
/// extends is not found.
pub(super) fn types_inherited<'a>(
    language: Language,
    tree: &Tree,
    source: &str,
    library: &'a dyn TypeLibrary,
    free_members: &FreeMembers,
    path: &Path,
) -> Option<TypesInherited<'a>> {
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, KnownTypes { project: None, library: Some(library), free_members, path }, edited);
    let mut inherited = TypesInherited { names: HashSet::new(), of_library: Vec::new(), library };
    for place in types.ancestors()? {
        inherited.names.extend(types.members(&place, MemberView::StaticInside).into_iter().map(|member| member.name));
        if let TypePlace::Library { type_name, .. } = &place {
            let all = library.type_and_supertypes(language.id(), type_name);
            inherited.of_library.extend(all.iter().map(|name| before_arguments(name)));
        }
    }
    Some(inherited)
}

/// Where the types a file uses are told, apart from the file itself.
#[derive(Clone, Copy)]
struct KnownTypes<'a> {
    project: Option<&'a Project>,
    library: Option<&'a dyn TypeLibrary>,
    free_members: &'a FreeMembers,
    /// The file being edited, whose text on disk may be an old one.
    path: &'a Path,
}

/// How many members are followed to a receiver's type. Bounded, as two can each
/// be given the other's value, and a lambda's value is followed again for each
/// one after it.
const MAX_MEMBER_STEPS: usize = 256;

/// How many types those of one file may extend for the names they have to be
/// looked for.
const MAX_ANCESTORS: usize = 200;

/// How many types a type's inherited members are looked for in.
const MAX_SUPERTYPES: usize = 32;

pub(super) struct ParsedFile {
    pub language: Language,
    pub tree: Tree,
    pub source: String,
}

/// Where a type's members are told.
#[derive(Clone)]
enum TypePlace {
    /// Its declaration in a source of the project.
    Source { type_name: String, file: Rc<ParsedFile> },
    /// A library that has a type of this name. The project's types among its
    /// arguments are names of `file`.
    Library { type_name: String, file: Rc<ParsedFile> },
}

impl TypePlace {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Source { type_name, file }, Self::Source { type_name: name, file: other }) => type_name == name && Rc::ptr_eq(file, other),
            (Self::Library { type_name, .. }, Self::Library { type_name: name, .. }) => type_name == name,
            _ => false,
        }
    }

    /// `is`, whatever the type arguments.
    fn is_of_type(&self, other: &Self) -> bool {
        let without_arguments = |place: &Self| match place.clone() {
            Self::Source { type_name, file } => Self::Source { type_name: before_arguments(&type_name), file },
            Self::Library { type_name, file } => Self::Library { type_name: before_arguments(&type_name), file },
        };
        without_arguments(self).is(&without_arguments(other))
    }
}

fn before_arguments(type_name: &str) -> String {
    type_name.split('<').next().unwrap_or_default().to_string()
}

/// A type whose members another has.
struct Ancestor {
    place: TypePlace,
    /// Set where the other does not extend it, but hands calls on to one: only
    /// the methods are its own too, and none of these.
    delegate: Option<Rc<Vec<TypeMember>>>,
}

impl Ancestor {
    /// Those of its `members` that the other has too.
    fn handed_on(&self, mut members: Vec<TypeMember>) -> Vec<TypeMember> {
        if let Some(excluded) = &self.delegate {
            members.retain(|member| member.kind == MemberKind::Method && !excluded.iter().any(|known| is_overridden_by(member, known)));
        }
        members
    }

    /// Whether the other has `step` where this one does.
    fn hands_on(&self, step: &MemberStep) -> bool {
        let Some(excluded) = &self.delegate else { return true };
        let is_it = |known: &TypeMember| known.name == step.name && Some(known.params.len()) == step.arguments;
        step.arguments.is_some() && !excluded.iter().any(is_it)
    }
}

/// Finds the types dot-completion goes through in the project's files and its
/// libraries.
struct TypeLookup<'a> {
    /// Of the file being edited, whose words the members are listed in.
    reader: Language,
    known: KnownTypes<'a>,
    /// The functions and properties the edited file declares outside of any
    /// type.
    edited_free_members: OnceCell<Vec<FreeMember>>,
    /// The files gone through, by the name of the type each was looked up for,
    /// `None` when the project has none. The one being edited comes first.
    files: RefCell<Vec<(String, Option<Rc<ParsedFile>>)>>,
    /// What `this` is in each function asked about (`StepKind::This`).
    functions: RefCell<Vec<ThisIn>>,
    /// What the last function found that says what `this` is in another has to
    /// be imported by.
    to_import: RefCell<Option<String>>,
    /// The byte of the edited file that is asked about.
    at: Option<usize>,
    /// Each `this` there, once all are found.
    around: RefCell<Option<Rc<Vec<Found>>>>,
    /// What each type gone through has for values of others, by where it is told
    /// of.
    extending_in: RefCell<Vec<(TypePlace, Rc<Vec<FreeMember>>)>>,
    /// What each type that others hold is, by its name.
    up_from_names: RefCell<Vec<(String, Vec<String>)>>,
}

/// A type, and where its members are told.
type Found = (ReceiverType, Vec<TypePlace>);

/// What `this` is in the function that starts at byte `at` of `file`.
struct ThisIn {
    file: Rc<ParsedFile>,
    at: usize,
    /// `None` while it is looked for.
    told: Option<Option<Found>>,
    /// What `file` has to import for that: `http { }` calls an `invoke`.
    import: Option<String>,
}

/// How many functions in each other are looked at for what `this` is in the
/// innermost.
const MAX_FUNCTIONS: usize = 40;

impl<'a> TypeLookup<'a> {
    fn new(
        reader: Language,
        known: KnownTypes<'a>,
        edited: Rc<ParsedFile>,
    ) -> Self {
        Self {
            reader,
            known,
            edited_free_members: OnceCell::new(),
            files: RefCell::new(vec![(String::new(), Some(edited))]),
            functions: RefCell::default(),
            to_import: RefCell::default(),
            at: None,
            around: RefCell::default(),
            extending_in: RefCell::default(),
            up_from_names: RefCell::default(),
        }
    }

    /// Also finds what only extends a type where `this` is what it is at byte
    /// `at` of the edited file.
    fn seen_from(self, at: usize) -> Self {
        Self { at: Some(at), ..self }
    }

    /// The type at the end of `found.steps`, and where its members are told,
    /// nowhere when neither the project nor a library has it. `found` is an
    /// answer about `asked`. `None` when a member on the way is not found,
    /// whichever of the types it may be is meant.
    fn follow(
        &self,
        found: ReceiverType,
        asked: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<Found> {
        found.each().into_iter().find_map(|found| self.follow_one(found, asked, steps_left))
    }

    /// The members of what `found`, an answer about the file `edited`, leads
    /// to, with what the project and its libraries add to that type. `None` for
    /// a type that is not found.
    fn offered(&self, found: ReceiverType, edited: &Rc<ParsedFile>) -> Option<Vec<CompletionItem>> {
        let mut steps_left = MAX_MEMBER_STEPS;
        let (mut resolved, places) = self.follow(found, edited, &mut steps_left)?;
        resolved.view = self.view_of(&resolved, &places);

        let own: Vec<TypeMember> = places.iter().flat_map(|place| self.members(place, resolved.view)).collect();
        let inherited_view = inherited_view(resolved.view);
        let extending = match resolved.view {
            MemberView::Inside | MemberView::Outside => self.extending(&resolved, &places, edited),
            _ => Vec::new(),
        };
        let mut members = own;
        if let Some(view) = inherited_view {
            let own_places = places.len();
            for ancestor in self.up_from(places).skip(own_places) {
                let view = if ancestor.delegate.is_some() { MemberView::Outside } else { view };
                let mut inherited = ancestor.handed_on(self.members(&ancestor.place, view));
                inherited.retain(|member| !members.iter().any(|own| is_overridden_by(member, own)));
                members.extend(inherited);
            }
        }

        self.tell_lambdas(&mut members, edited);

        // A type's own member is the one meant.
        let extending = extending.into_iter().filter(|(free, _)| !members.iter().any(|own| is_overridden_by(&free.member, own)));
        let extending: Vec<CompletionItem> =
            extending.map(|(free, import)| CompletionItem { import, ..CompletionItem::of_member(free.member) }).collect();
        Some(members.into_iter().map(CompletionItem::of_member).chain(extending).collect())
    }

    /// How the members of `found`, told of in `places`, are seen: by the name of
    /// a type in a language that hands them down, those it inherits too.
    fn view_of(&self, found: &ReceiverType, places: &[TypePlace]) -> MemberView {
        let hands_down = |place: &TypePlace| matches!(place, TypePlace::Source { file, .. } if file.language != self.reader && syntax::hands_down_statics(file.language));
        match found.view {
            MemberView::Static if places.first().is_some_and(hands_down) => MemberView::StaticWithInherited,
            view => view,
        }
    }

    /// `follow`, for the first type that `found` may be.
    fn follow_one(
        &self,
        mut found: ReceiverType,
        asked: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<Found> {
        // Each with the file it is written in.
        let written_in = |file: &Rc<ParsedFile>, steps: &mut Vec<MemberStep>| {
            std::mem::take(steps).into_iter().map(|step| (step, file.clone())).collect::<VecDeque<_>>()
        };
        let mut steps = written_in(asked, &mut found.steps);
        let mut places = self.places_of(&found, asked);
        while let Some((mut step, file)) = steps.pop_front() {
            *steps_left = steps_left.checked_sub(1)?;
            if let StepKind::This { at } = step.kind {
                (found, places) = self.this_in_function(&file, at)?;
                continue;
            }
            if let StepKind::Common { others } = step.kind {
                if let Some(common) = self.in_common(&places, others, &file, steps_left) {
                    (found, places) = common;
                }
                continue;
            }
            let returns = step.returns.take().and_then(|returns| self.follow_to_name(*returns, &file, steps_left));
            step.returns = returns.map(Box::new);
            if let StepKind::LambdaParameter(parameter) = &mut step.kind {
                let otherwise = parameter.otherwise.take();
                let told = self.step_type(&found, &places, &mut step, &file, steps_left);
                let told = told.and_then(|(taken, declared_in)| self.follow(taken, &declared_in, steps_left));
                match (told, otherwise) {
                    (Some((_, taken_places)), Some(mut otherwise)) if taken_places.is_empty() => {
                        steps = written_in(&file, &mut otherwise).into_iter().chain(steps).collect();
                    }
                    (Some(told), _) => (found, places) = told,
                    (None, otherwise) => steps = written_in(&file, &mut otherwise?).into_iter().chain(steps).collect(),
                }
                continue;
            }
            let of_type = if step.kind == StepKind::Creation {
                let created = places.iter().find_map(|place| self.member_type(place, &mut step, &file, steps_left));
                // Of a type that takes no arguments, or whose are not told.
                let Some(created) = created else { continue };
                Some(created)
            } else {
                self.step_type(&found, &places, &mut step, &file, steps_left)
            };
            let (mut member_type, declared_in) = of_type?;
            if member_type.otherwise.is_none() {
                let mut first = written_in(&declared_in, &mut member_type.steps);
                first.append(&mut steps);
                steps = first;
            }
            if member_type.otherwise.is_some() {
                // Which one it is does not depend on what comes after it.
                (found, places) = self.follow(member_type, &declared_in, steps_left)?;
            } else if !member_type.is_the_receivers {
                places = self.places_of(&member_type, &declared_in);
                found = member_type;
            }
        }
        Some((found, places))
    }

    /// The nearest type up from the one told of in `places` that each of `others`,
    /// an answer about `asked`, is too. `None` when it is that type itself, or
    /// there is none.
    fn in_common(&self, places: &[TypePlace], others: Vec<ReceiverType>, asked: &Rc<ParsedFile>, steps_left: &mut usize) -> Option<Found> {
        let all_up_from = |places: &[TypePlace]| -> Vec<TypePlace> {
            let sources = self.up_from(places.to_vec()).filter(|ancestor| ancestor.delegate.is_none()).map(|ancestor| ancestor.place);
            let with_the_librarys = |place: TypePlace| match (&place, self.known.library) {
                (TypePlace::Library { type_name, file }, Some(library)) => {
                    let names = library.type_and_supertypes(self.reader.id(), type_name).into_iter();
                    names.map(|type_name| TypePlace::Library { type_name, file: file.clone() }).collect()
                }
                _ => vec![place],
            };
            sources.flat_map(with_the_librarys).collect()
        };
        let others: Vec<Vec<TypePlace>> =
            others.into_iter().filter_map(|other| Some(all_up_from(&self.follow(other, asked, steps_left)?.1))).filter(|places| !places.is_empty()).collect();
        let common = all_up_from(places).into_iter().find(|place| others.iter().all(|other| other.iter().any(|known| known.is_of_type(place))))?;
        if places.iter().any(|place| place.is(&common)) {
            return None;
        }
        let (type_name, is_librarys) = match &common {
            TypePlace::Source { type_name, .. } => (type_name.clone(), false),
            TypePlace::Library { type_name, .. } => (type_name.clone(), true),
        };
        let found = ReceiverType {
            source_name: String::new(),
            view: MemberView::Outside,
            in_this_file: !is_librarys,
            library_names: if is_librarys { vec![type_name.clone()] } else { Vec::new() },
            type_name,
            steps: Vec::new(),
            is_the_receivers: false,
            otherwise: None,
            excluded: Vec::new(),
        };
        Some((found, vec![common]))
    }

    /// What `this` is in the function that starts at byte `at` of `file`. Each is
    /// followed once: a name in it may be a member of any `this` around it, which
    /// is told by a function that may be one of any around that.
    fn this_in_function(&self, file: &Rc<ParsedFile>, at: usize) -> Option<Found> {
        let known = |functions: &[ThisIn]| functions.iter().position(|known| Rc::ptr_eq(&known.file, file) && known.at == at);
        let mut functions = self.functions.borrow_mut();
        if let Some(known) = known(&functions) {
            return functions[known].told.clone()?;
        }
        if functions.iter().filter(|known| known.told.is_none()).count() >= MAX_FUNCTIONS {
            return None;
        }
        functions.push(ThisIn { file: file.clone(), at, told: None, import: None });
        drop(functions);
        let this = syntax::this_in_function(&file.tree, &file.source, file.language, at);
        let of_other = self.to_import.take();
        let told = this.and_then(|this| self.follow(this, file, &mut MAX_MEMBER_STEPS.clone()));
        let import = self.to_import.replace(of_other);
        let mut functions = self.functions.borrow_mut();
        let known = known(&functions).expect("added above");
        functions[known].told = Some(told.clone());
        functions[known].import = import;
        told
    }

    /// What the edited file has to import for `receiver`, what `this` is in a
    /// function around, to be that.
    fn import_of_this(&self, receiver: &ReceiverType) -> Option<String> {
        let Some(StepKind::This { at }) = receiver.steps.first().map(|step| &step.kind) else { return None };
        let (functions, edited) = (self.functions.borrow(), self.edited());
        let known = functions.iter().find(|known| known.at == *at && Rc::ptr_eq(&known.file, &edited))?;
        known.told.as_ref()?.as_ref()?;
        known.import.clone()
    }

    /// Keeps what `written_in` has to import `free` by, a function that `step`
    /// asks for what `this` is in the one it is given.
    fn keep_import(&self, step: &MemberStep, free: &FreeMember, written_in: &ParsedFile) {
        if matches!(step.kind, StepKind::LambdaReceiver { .. }) {
            *self.to_import.borrow_mut() = import_of(free, written_in);
        }
    }

    /// The type of `step`, written in `written_in`, for a value of the type
    /// `found`, told of in `places`: as that type declares it, else the nearest
    /// supertype, else a file outside of any type.
    fn step_type(
        &self,
        found: &ReceiverType,
        places: &[TypePlace],
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        self.up_from(places.to_vec())
            .find_map(|ancestor| {
                if !ancestor.hands_on(step) {
                    return None;
                }
                self.member_type(&ancestor.place, step, written_in, steps_left)
            })
            .or_else(|| self.member_extension_type(found, places, step, written_in, steps_left))
            .or_else(|| self.free_member_type(found, places, step, written_in, steps_left))
            .or_else(|| self.library_extension_type(places, step, written_in, steps_left))
    }

    /// `follow`, for a type that is told to a library: of the names it may have
    /// there, only the one it was found by is left.
    fn follow_to_name(&self, found: ReceiverType, asked: &Rc<ParsedFile>, steps_left: &mut usize) -> Option<ReceiverType> {
        self.follow_to_places(found, asked, steps_left).map(|(found, _)| found)
    }

    /// `follow_to_name`, with where the type's members are told.
    fn follow_to_places(
        &self,
        found: ReceiverType,
        asked: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<Found> {
        let (mut found, places) = self.follow(found, asked, steps_left)?;
        found.library_names.retain(|name| {
            places.iter().any(|place| matches!(place, TypePlace::Library { type_name, .. } if type_name == name))
        });
        Some((found, places))
    }

    /// The type of the member `step`, written in `written_in`, that `place`
    /// tells of, and the file that answer is about.
    fn member_type(
        &self,
        place: &TypePlace,
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let reader = written_in.language;
        self.find_given(step, written_in, steps_left, |step| self.depends_on_arguments(place, step, reader));
        let found = match place {
            TypePlace::Source { type_name, file } => {
                (syntax::member_type(&file.tree, &file.source, file.language, type_name, step, reader)?, file)
            }
            TypePlace::Library { type_name, file } => {
                let library = self.known.library?;
                let (written, view) = library.member_type(reader.id(), type_name, step)?;
                (syntax::written_type(&file.tree, &file.source, file.language, &written, view)?, file)
            }
        };
        Some((found.0, found.1.clone()))
    }

    /// Finds the types of the values that `step`, written in `written_in`, is
    /// given, where the answer about it `depends` on them.
    fn find_given(
        &self,
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
        depends: impl FnOnce(&MemberStep) -> bool,
    ) {
        let is_known = |given: &GivenValue| given.type_.is_some();
        // What a function returns may come from the parameter that is asked for.
        let is_of_lambda = step.kind.is_of_function_given();
        let is_wanted = |given: &GivenValue| !(is_of_lambda && given.is_function);
        if !step.given.iter().any(is_wanted) || step.given.iter().any(is_known) || !depends(step) {
            return;
        }
        for given in step.given.iter_mut().filter(|given| is_wanted(given)) {
            let type_ = syntax::argument_type(&written_in.tree, &written_in.source, written_in.language, given.range.clone());
            let Some((type_, places)) = type_.and_then(|type_| self.follow_to_places(type_, written_in, steps_left)) else { continue };
            given.supertypes = self.names_up_from(&type_, &places, written_in.language);
            given.supertypes.retain(|name| *name != type_.type_name && !type_.library_names.contains(name));
            given.type_ = Some(type_);
        }
        if !is_of_lambda && !step.given.iter().any(is_known) {
            // Not to be looked for again in a supertype.
            step.given.clear();
        }
    }

    /// Whether `place` tells more of `step`, in a file in `reader`, once the
    /// types of the values it is given are known.
    fn depends_on_arguments(&self, place: &TypePlace, step: &MemberStep, reader: Language) -> bool {
        match place {
            TypePlace::Source { type_name, file } => {
                syntax::member_depends_on_arguments(&file.tree, &file.source, file.language, type_name, step)
            }
            TypePlace::Library { type_name, .. } => {
                self.known.library.is_some_and(|library| library.depends_on_arguments(reader.id(), type_name, step))
            }
        }
    }

    /// The type of the member `step`, written in `written_in`, that a file of
    /// the project declares outside of any type: one that extends `found`, told
    /// of in `places`, or a function `step` calls on nothing. One that
    /// `written_in` imports comes before the others.
    fn free_member_type(
        &self,
        found: &ReceiverType,
        places: &[TypePlace],
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let language = written_in.language;
        let kind = if step.arguments.is_some() { MemberKind::Method } else { MemberKind::Field };
        let types = OnceCell::new();
        let candidates = self.free_members(language).filter(|(_, free)| free.member.name == step.name).filter_map(|(path, free)| {
            // Those that extend a type first, the nearest one's before others'.
            let nearness = if free.extends.is_empty() {
                step.is_unqualified.then_some(usize::MAX)?
            } else {
                syntax::extended_type(language, free, types.get_or_init(|| self.names_up_from(found, places, language)), &|name| self.up_from_name(name, language))?
            };
            // `Order::toDto` names a function without calling it.
            let is_other_kind = free.member.kind != kind;
            if is_other_kind && step.arguments.is_some() {
                return None;
            }
            let takes_others = step.arguments.is_some_and(|count| count != free.member.params.len());
            let is_to_be_imported = import_of(free, written_in).is_some();
            Some(((nearness, is_other_kind, takes_others, is_to_be_imported), path, free))
        });
        let (_, path, free) = candidates.min_by_key(|(rank, ..)| *rank)?;
        let file = match path {
            Some(path) => self.parse_file(path, language)?,
            None => self.edited(),
        };
        self.find_given(step, written_in, steps_left, |step| {
            syntax::free_member_depends_on_arguments(&file.tree, &file.source, language, free, step)
        });
        let types = if free.extends.is_empty() { &[][..] } else { types.get_or_init(|| self.names_up_from(found, places, language)) };
        let told = syntax::free_member_type(&file.tree, &file.source, language, free, step, types)?;
        self.keep_import(step, free, written_in);
        Some((told, file))
    }

    /// The type of the member `step`, written in `written_in`, that a library
    /// declares outside of any type for the type told of in `places` or one that
    /// extends it. One that `written_in` imports comes before the others.
    fn library_extension_type(
        &self,
        places: &[TypePlace],
        step: &MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let library = self.known.library?;
        self.up_from(places.to_vec()).find_map(|ancestor| {
            let TypePlace::Library { type_name, .. } = &ancestor.place else { return None };
            let mut found = library.extending(written_in.language.id(), type_name, Some(&step.name));
            found.dedup_by(|a, b| a.qualified_name == b.qualified_name);
            found.sort_by_key(|free| import_of(free, written_in).is_some());
            found.into_iter().find_map(|free| {
                let mut step = MemberStep { name: free.qualified_name.clone(), ..step.clone() };
                let told = self.member_type(&ancestor.place, &mut step, written_in, steps_left)?;
                self.keep_import(&step, &free, written_in);
                Some(told)
            })
        })
    }

    /// Each `this` at the byte asked about, the nearest first, with where it is
    /// told of. While what `this` is in a function is looked for, only those
    /// around that function.
    fn around(&self) -> Rc<Vec<Found>> {
        if let Some(known) = &*self.around.borrow() {
            return known.clone();
        }
        let Some(at) = self.at else { return Rc::default() };
        let edited = self.edited();
        let looked_for = self.functions.borrow().iter().filter(|known| known.told.is_none() && Rc::ptr_eq(&known.file, &edited)).map(|known| known.at).min();
        let is_around = |receiver: &ReceiverType| match (receiver.steps.first().map(|step| &step.kind), looked_for) {
            (Some(StepKind::This { at }), Some(looked_for)) => *at < looked_for,
            _ => true,
        };
        let receivers = syntax::receivers_around(&edited.tree, &edited.source, edited.language, at);
        let mut around: Vec<Found> = Vec::new();
        for receiver in receivers.into_iter().filter(is_around) {
            let told = self.follow(receiver, &edited, &mut MAX_MEMBER_STEPS.clone());
            // A type is there once more for what it has without a value.
            around.extend(told.filter(|(this, _)| !around.iter().any(|(known, _)| known.type_name == this.type_name)));
        }
        let around = Rc::new(around);
        if looked_for.is_none() {
            *self.around.borrow_mut() = Some(around.clone());
        }
        around
    }

    /// What each `this` around has for the values of `types`, told of in
    /// `places`, the nearest first: those called `name`, or all for `None`.
    /// Each with the file that declares it, or the library's name of the type
    /// it is asked for by.
    fn member_extensions(
        &self,
        types: &[String],
        places: &[TypePlace],
        language: Language,
        name: Option<&str>,
    ) -> Vec<(FreeMember, TypePlace)> {
        let around = self.around();
        let mut found: Vec<(FreeMember, TypePlace)> = Vec::new();
        if around.is_empty() {
            return found;
        }
        let of_libraries: Vec<TypePlace> =
            self.up_from(places.to_vec()).map(|ancestor| ancestor.place).filter(|place| matches!(place, TypePlace::Library { .. })).collect();
        for (_, this) in around.iter() {
            for Ancestor { place, .. } in self.up_from(this.clone()) {
                match &place {
                    TypePlace::Source { type_name, file } => {
                        let declared = self.extending_in(&place, type_name, file);
                        let declared = declared.iter().filter(|free| {
                            name.is_none_or(|name| free.member.name == name)
                                && (free.visibility != Visibility::File || Rc::ptr_eq(file, &self.edited()))
                                && syntax::extended_type(language, free, types, &|name| self.up_from_name(name, language)).is_some()
                        });
                        found.extend(declared.map(|free| (free.clone(), place.clone())));
                    }
                    TypePlace::Library { type_name: declaring, .. } => {
                        let Some(library) = self.known.library else { continue };
                        for extended in &of_libraries {
                            let TypePlace::Library { type_name, .. } = extended else { continue };
                            let declared = library.member_extensions(language.id(), declaring, type_name, name).into_iter();
                            found.extend(declared.map(|free| (free, extended.clone())));
                        }
                    }
                }
            }
        }
        found
    }

    /// What the type `type_name` that `place` tells of, in `file`, has for values
    /// of others.
    fn extending_in(&self, place: &TypePlace, type_name: &str, file: &ParsedFile) -> Rc<Vec<FreeMember>> {
        if let Some((_, known)) = self.extending_in.borrow().iter().find(|(known, _)| known.is(place)) {
            return known.clone();
        }
        let declared = Rc::new(syntax::member_extensions(&file.tree, &file.source, file.language, type_name));
        self.extending_in.borrow_mut().push((place.clone(), declared.clone()));
        declared
    }

    /// `free_member_type`, for what a `this` around the edited place has for
    /// the type `found`.
    fn member_extension_type(
        &self,
        found: &ReceiverType,
        places: &[TypePlace],
        step: &mut MemberStep,
        written_in: &Rc<ParsedFile>,
        steps_left: &mut usize,
    ) -> Option<(ReceiverType, Rc<ParsedFile>)> {
        let language = written_in.language;
        if self.at.is_none() || !Rc::ptr_eq(written_in, &self.edited()) || !syntax::has_free_members(language) {
            return None;
        }
        let types = self.names_up_from(found, places, language);
        let mut candidates = self.member_extensions(&types, places, language, Some(&step.name));
        candidates.retain(|(free, _)| (free.member.kind == MemberKind::Method) == step.arguments.is_some());
        candidates.sort_by_key(|(free, _)| step.arguments.is_some_and(|count| count != free.member.params.len()));
        candidates.into_iter().find_map(|(free, place)| match &place {
            TypePlace::Source { file, .. } => {
                self.find_given(step, written_in, steps_left, |step| {
                    syntax::free_member_depends_on_arguments(&file.tree, &file.source, language, &free, step)
                });
                Some((syntax::free_member_type(&file.tree, &file.source, language, &free, step, &types)?, file.clone()))
            }
            TypePlace::Library { .. } => {
                let mut step = MemberStep { name: free.qualified_name, ..step.clone() };
                self.member_type(&place, &mut step, written_in, steps_left)
            }
        })
    }

    /// The functions and properties of the project and of its libraries that
    /// extend `found`, told of in `places`, or a type it extends, each with what
    /// `reading` has to import to use it. Of two alike the one it needs no
    /// import for is left.
    fn extending(&self, found: &ReceiverType, places: &[TypePlace], reading: &ParsedFile) -> Vec<(FreeMember, Option<String>)> {
        if !syntax::has_free_members(reading.language) {
            return Vec::new();
        }
        let types = self.names_up_from(found, places, reading.language);
        let aliases = syntax::import_aliases(&reading.tree, &reading.source, reading.language);
        let mut extending: Vec<(FreeMember, Option<String>)> = self
            .free_members(reading.language)
            .filter(|(_, free)| {
                let up_from = |name: &str| self.up_from_name(name, reading.language);
                !free.extends.is_empty() && syntax::extended_type(reading.language, free, &types, &up_from).is_some()
            })
            .map(|(_, free)| {
                let member = syntax::extending_member(reading.language, free, &types).unwrap_or_else(|| free.member.clone());
                (FreeMember { member, ..free.clone() }, import_of(free, reading))
            })
            .collect();
        // What `this` has for it comes first.
        let of_this = self.member_extensions(&types, places, reading.language, None).into_iter().map(|(free, _)| {
            let member = syntax::extending_member(reading.language, &free, &types).unwrap_or_else(|| free.member.clone());
            (FreeMember { member, ..free }, None)
        });
        extending.splice(..0, of_this);
        if let Some(library) = self.known.library {
            for ancestor in self.up_from(places.to_vec()) {
                let TypePlace::Library { type_name, .. } = &ancestor.place else { continue };
                let of_library = library.extending(reading.language.id(), type_name, None).into_iter();
                extending.extend(of_library.map(|free| (free.clone(), import_of(&free, reading))));
            }
        }
        for (free, import) in &mut extending {
            if let Some((_, called)) = aliases.iter().find(|(path, _)| *path == free.qualified_name) {
                free.member.name = called.clone();
                *import = None;
            }
            self.tell_lambdas(std::slice::from_mut(&mut free.member), reading);
        }
        extending.sort_by_key(|(_, import)| import.is_some());
        let mut kept: Vec<(FreeMember, Option<String>)> = Vec::new();
        for (free, import) in extending {
            let is_hidden = kept.iter().any(|(known, of_known)| {
                is_overridden_by(&free.member, &known.member) && (of_known.is_none() || *of_known == import)
            });
            if !is_hidden {
                kept.push((free, import));
            }
        }
        kept
    }

    /// Asks the types that tell which function each of `members` is given last.
    fn tell_lambdas(&self, members: &mut [TypeMember], reading: &ParsedFile) {
        let types = FunctionTypes { free_members: self.known.free_members, reader: self.reader, path: self.known.path };
        let read = |path: &Path, language: Language| self.parse_file(path, language);
        types.tell(members, reading, &read);
    }

    /// Everything that `target`, an answer about `asked`, may call.
    fn overloads(&self, target: CallTarget, asked: &Rc<ParsedFile>) -> Vec<TypeMember> {
        let name = target.name;
        let mut steps_left = MAX_MEMBER_STEPS;
        let Some((mut owner, places)) = self.follow(target.owner, asked, &mut steps_left) else { return Vec::new() };
        owner.view = self.view_of(&owner, &places);
        let named = |place: &TypePlace, view: MemberView| match place {
            TypePlace::Source { .. } => {
                // `this(1)` calls the constructor by another name.
                let is_it = |member: &TypeMember| member.kind == MemberKind::Method && (view == MemberView::Constructors || member.name == name);
                self.members(place, view).into_iter().filter(is_it).collect()
            }
            TypePlace::Library { type_name, .. } => {
                self.known.library.map(|library| library.overloads(self.reader.id(), type_name, view, &name)).unwrap_or_default()
            }
        };
        let mut found: Vec<TypeMember> = Vec::new();
        let mut add = |members: Vec<TypeMember>| {
            for member in members {
                let types = |member: &TypeMember| member.params.iter().map(|(type_, _)| type_.clone()).collect::<Vec<_>>();
                if !found.iter().any(|known| types(known) == types(&member)) {
                    found.push(member);
                }
            }
        };
        places.iter().for_each(|place| add(named(place, owner.view)));
        if let Some(view) = inherited_view(owner.view) {
            for ancestor in self.up_from(places.clone()).skip(places.len()) {
                let view = if ancestor.delegate.is_some() { MemberView::Outside } else { view };
                add(ancestor.handed_on(named(&ancestor.place, view)));
            }
            let extending = self.extending(&owner, &places, asked).into_iter().map(|(free, _)| free.member);
            add(extending.filter(|member| member.kind == MemberKind::Method && member.name == name).collect());
        }
        found
    }

    /// The functions `name` that files declare outside of any type: those
    /// `reading` can call as it is, else those it has to import first.
    fn free_overloads(&self, name: &str, reading: &ParsedFile) -> Vec<TypeMember> {
        let is_it = |free: &FreeMember| free.extends.is_empty() && free.member.kind == MemberKind::Method && free.member.name == name;
        let named = self.free_members(reading.language).map(|(_, free)| free).filter(|free| is_it(free));
        let (at_hand, others): (Vec<&FreeMember>, Vec<&FreeMember>) = named.partition(|free| import_of(free, reading).is_none());
        let kept = if at_hand.is_empty() { others } else { at_hand };
        kept.into_iter().map(|free| free.member.clone()).collect()
    }

    /// The functions and properties that files in `language` declare outside of
    /// any type and the edited one can use, each with its file, `None` for the
    /// edited one's own.
    fn free_members(&self, language: Language) -> impl Iterator<Item = (Option<&'a Path>, &FreeMember)> {
        let own = (language == self.reader).then(|| {
            self.edited_free_members.get_or_init(|| {
                let edited = self.edited();
                syntax::free_members(self.known.path, &edited.tree, &edited.source, edited.language)
            })
        });
        let of_others = self.known.free_members.of(language).filter(|(path, free)| *path != self.known.path && free.visibility != Visibility::File);
        own.into_iter().flatten().map(|free| (None, free)).chain(of_others.map(|(path, free)| (Some(path), free)))
    }

    /// The names of `found` and of every type it extends, the nearest first.
    fn names_up_from(&self, found: &ReceiverType, places: &[TypePlace], language: Language) -> Vec<String> {
        // Its own too when no place tells of it: its file may be named after
        // another type.
        let mut names: Vec<String> = Some(found.type_name.clone()).filter(|name| !name.is_empty()).into_iter().collect();
        for ancestor in self.up_from(places.to_vec()).filter(|ancestor| ancestor.delegate.is_none()) {
            match (ancestor.place, self.known.library) {
                (TypePlace::Source { type_name, .. }, _) => names.push(type_name),
                (TypePlace::Library { type_name, .. }, Some(library)) => {
                    names.extend(library.type_and_supertypes(language.id(), &type_name));
                }
                (TypePlace::Library { .. }, None) => {}
            }
        }
        let mut seen = HashSet::new();
        names.retain(|name| seen.insert(name.clone()));
        names
    }

    /// `names_up_from`, for a type an answer names in full.
    fn up_from_name(&self, name: &str, language: Language) -> Vec<String> {
        if let Some((_, known)) = self.up_from_names.borrow().iter().find(|(known, _)| known == name) {
            return known.clone();
        }
        let edited = self.edited();
        let found = syntax::written_type(&edited.tree, &edited.source, edited.language, name, MemberView::Outside);
        let followed = found.and_then(|found| self.follow_to_places(found, &edited, &mut MAX_MEMBER_STEPS.clone()));
        let names = followed.map(|(found, places)| self.names_up_from(&found, &places, language)).unwrap_or_default();
        self.up_from_names.borrow_mut().push((name.to_string(), names.clone()));
        names
    }

    fn edited(&self) -> Rc<ParsedFile> {
        self.files.borrow().first().and_then(|(_, file)| file.clone()).expect("the edited file comes first")
    }

    /// Where the type an answer about `asked` names is: a project file named
    /// after it, else one already gone through, as `List<Line>` may have been
    /// read next to `Line`, else a library. A library's type that the extension
    /// itself knows some members of (`in_this_file`) is in two places.
    fn places_of(&self, found: &ReceiverType, asked: &Rc<ParsedFile>) -> Vec<TypePlace> {
        let place = |file: &Rc<ParsedFile>| TypePlace::Source { type_name: found.type_name.clone(), file: file.clone() };
        let source = if found.in_this_file {
            Some(place(asked))
        } else {
            let of_its_name = self.parse_type_source(&found.source_name);
            of_its_name.or_else(|| self.parse_declaration(found, asked)).map(|file| place(&file)).or_else(|| {
                let files = self.files.borrow();
                let gone_through = files.iter().filter_map(|(_, file)| file.as_ref()).map(place);
                gone_through.into_iter().find(|place| !self.members(place, MemberView::Inside).is_empty())
            })
        };
        let of_project = source.is_some() && !found.in_this_file;
        let known = self.known.library.filter(|_| !of_project).and_then(|library| {
            found.library_names.iter().find(|name| library.has_type(name))
        });
        let known = known.cloned().or_else(|| self.of_a_whole_package(found).filter(|_| source.is_none()));
        let library = known.map(|type_name| TypePlace::Library { type_name, file: asked.clone() });
        source.into_iter().chain(library).collect()
    }

    /// The library's name of the type `found`, by the packages that the files
    /// gone through import whole: `LocalDate` for `T` came from one with an
    /// `import java.time.*`, and the file that declares `T` knows nothing of it.
    fn of_a_whole_package(&self, found: &ReceiverType) -> Option<String> {
        let library = self.known.library.filter(|_| !found.type_name.is_empty() && !before_arguments(&found.type_name).contains('.'))?;
        let files: Vec<Rc<ParsedFile>> = self.files.borrow().iter().filter_map(|(_, file)| file.clone()).collect();
        files.iter().find_map(|file| {
            let told = syntax::written_type(&file.tree, &file.source, file.language, &found.type_name, found.view)?;
            told.library_names.into_iter().find(|name| library.has_type(name))
        })
    }

    fn members(&self, place: &TypePlace, view: MemberView) -> Vec<TypeMember> {
        match place {
            TypePlace::Source { type_name, file } => {
                syntax::type_members(&file.tree, &file.source, file.language, type_name, view, self.reader)
            }
            TypePlace::Library { type_name, .. } => {
                let members = self.known.library.and_then(|library| library.members(self.reader.id(), type_name, view));
                members.unwrap_or_default()
            }
        }
    }

    /// `places`, then those of every supertype, the project's from the nearest
    /// on and then the libraries', which tell what they inherit themselves.
    fn up_from(&self, places: Vec<TypePlace>) -> impl Iterator<Item = Ancestor> {
        let mut seen = places.clone();
        let own = places.into_iter().map(|place| Ancestor { place, delegate: None });
        let is_source = |ancestor: &Ancestor| matches!(ancestor.place, TypePlace::Source { .. });
        let (mut next, mut of_libraries): (VecDeque<_>, VecDeque<_>) = own.partition(is_source);
        std::iter::from_fn(move || {
            let ancestor = next.pop_front().or_else(|| of_libraries.pop_front())?;
            if let TypePlace::Source { type_name, file } = &ancestor.place {
                for supertype in syntax::supertypes(&file.tree, &file.source, file.language, type_name) {
                    let is_delegate = supertype.view == MemberView::Outside;
                    let delegate = ancestor.delegate.clone().or_else(|| is_delegate.then(|| Rc::new(self.excluded_by(&supertype, file))));
                    for place in self.places_of(&supertype, file) {
                        if seen.iter().any(|known| known.is(&place)) {
                            continue;
                        }
                        seen.push(place.clone());
                        let found = Ancestor { place, delegate: delegate.clone() };
                        if is_source(&found) { next.push_back(found) } else { of_libraries.push_back(found) }
                    }
                }
            }
            Some(ancestor)
        })
        .take(MAX_SUPERTYPES)
    }

    /// What the types that the edited file declares are and extend. `None` when
    /// one of those is not found.
    fn ancestors(&self) -> Option<Vec<TypePlace>> {
        let file = self.edited();
        let own = syntax::declared_types(self.known.path, &file.source, file.language).into_iter();
        let own: Vec<FreeMember> = own.filter(|free| free.member.kind == MemberKind::Type && free.visibility != Visibility::OtherLanguages).collect();
        let package = own.first().map(|first| syntax::split_name(&first.qualified_name).0.to_string()).unwrap_or_default();
        let path = |free: &FreeMember| free.qualified_name[package.len()..].trim_start_matches('.').to_string();
        let mut places: Vec<TypePlace> = own.iter().map(|free| TypePlace::Source { type_name: path(free), file: file.clone() }).collect();
        let mut at = 0;
        while let Some(place) = places.get(at).cloned() {
            at += 1;
            let TypePlace::Source { type_name, file } = place else { continue };
            for supertype in syntax::supertypes(&file.tree, &file.source, file.language, &type_name) {
                let found = self.places_of(&supertype, &file);
                if found.is_empty() || places.len() > MAX_ANCESTORS {
                    return None;
                }
                for place in found {
                    if !places.iter().any(|known| known.is_of_type(&place)) {
                        places.push(place);
                    }
                }
            }
        }
        Some(places)
    }

    /// The methods of the types that `supertype`, told of in `file`, excludes.
    fn excluded_by(&self, supertype: &ReceiverType, file: &Rc<ParsedFile>) -> Vec<TypeMember> {
        let places: Vec<TypePlace> = supertype.excluded.iter().flat_map(|excluded| self.places_of(excluded, file)).collect();
        if places.is_empty() {
            return Vec::new();
        }
        let all: Vec<Ancestor> = self.up_from(places).collect();
        all.iter().flat_map(|ancestor| self.members(&ancestor.place, MemberView::Outside)).collect()
    }

    /// The methods that the type `type_name` of the edited file can still
    /// override, each with whether the project declares it. `None` when no type
    /// it extends is found.
    fn overridable(&self, type_name: &str) -> Option<Vec<(TypeMember, bool)>> {
        let own = TypePlace::Source { type_name: type_name.to_string(), file: self.edited() };
        let methods = |place: &TypePlace, view| {
            let members = self.members(place, view).into_iter();
            members.filter(|member| member.kind == MemberKind::Method).collect::<Vec<_>>()
        };
        // By name and number of parameters: overridden already, or not to be.
        let of = |method: &TypeMember| (method.name.clone(), method.params.len());
        let mut settled: HashSet<(String, usize)> = methods(&own, MemberView::Inside).iter().map(of).collect();
        let mut above = self.up_from(vec![own]).skip(1).filter(|ancestor| ancestor.delegate.is_none()).peekable();
        above.peek()?;
        let mut found = Vec::new();
        for Ancestor { place, .. } in above {
            let mut open = methods(&place, MemberView::Overridable);
            open.retain(|method| !method.is_common && !settled.contains(&of(method)));
            settled.extend(methods(&place, MemberView::Inherited).iter().chain(&open).map(of));
            let is_the_projects = matches!(place, TypePlace::Source { .. });
            found.extend(open.into_iter().map(|method| (method, is_the_projects)));
        }
        Some(found)
    }

    /// The parse of the project file named after `type_name`.
    fn parse_type_source(&self, type_name: &str) -> Option<Rc<ParsedFile>> {
        self.gone_through(type_name, || {
            let mut languages = vec![self.reader];
            languages.extend(syntax::languages_read_by(self.reader));
            let (path, language) = codegen::find_type_source_of_any(&self.known.project?.tree, type_name, &languages)?;
            if path == self.known.path {
                return Some(self.edited());
            }
            read_and_parse(self.known.free_members, &path, language)
        })
    }

    /// The parse of a file named after another type that declares the one
    /// `found`, an answer about `asked`, is in: one that `asked` can use as it
    /// is.
    fn parse_declaration(&self, found: &ReceiverType, asked: &Rc<ParsedFile>) -> Option<Rc<ParsedFile>> {
        let is_the_librarys = || self.known.library.is_some_and(|library| found.library_names.iter().any(|name| library.has_type(name)));
        let mut declared = self.known.free_members.types_named(self.reader, &found.source_name).filter(|(.., free)| {
            free.visibility != Visibility::File && import_of(free, asked).is_none()
        });
        let (path, language, _) = declared.next().filter(|_| !is_the_librarys())?;
        if path == self.known.path { Some(self.edited()) } else { self.parse_file(path, language) }
    }

    /// The parse of the file at `path`, kept under that name: no type has it.
    fn parse_file(&self, path: &Path, language: Language) -> Option<Rc<ParsedFile>> {
        self.gone_through(&path.to_string_lossy(), || read_and_parse(self.known.free_members, path, language))
    }

    /// The file kept as `name`, else what `read` gives, kept from then on.
    fn gone_through(&self, name: &str, read: impl FnOnce() -> Option<Rc<ParsedFile>>) -> Option<Rc<ParsedFile>> {
        let known = self.files.borrow().iter().find(|(known, _)| known == name).map(|(_, file)| file.clone());
        known.unwrap_or_else(|| {
            let file = read();
            self.files.borrow_mut().push((name.to_string(), file.clone()));
            file
        })
    }
}

pub(super) fn read_and_parse(files: &FreeMembers, path: &Path, language: Language) -> Option<Rc<ParsedFile>> {
    let source = files.text_of(path)?;
    let mut parser = IncrementalParser::new(language)?;
    let tree = parser.parse(&source).clone();
    Some(Rc::new(ParsedFile { language, tree, source }))
}

/// What `reading` has to import to use `free`, `None` when it can already.
fn import_of(free: &FreeMember, reading: &ParsedFile) -> Option<String> {
    syntax::import_edit(&reading.tree, &reading.source, reading.language, &free.qualified_name)
        .map(|_| free.qualified_name.clone())
}

/// Whether `own`, of a subtype, takes the place of `inherited`. Parameters are
/// told apart by their number alone: a type argument changes how they are
/// written.
fn is_overridden_by(inherited: &TypeMember, own: &TypeMember) -> bool {
    (inherited.kind, &inherited.name, inherited.params.len()) == (own.kind, &own.name, own.params.len())
}

/// Removes and returns the first event in this frame's input queue matching
/// `predicate`, if any. The shared "pull one event out of the queue before
/// `TextEdit::show()` sees it" primitive behind wrap-selection's and the
/// Tab/Shift+Tab indent interception's single-event removal (see
/// `TECHNICAL_DEBT.md`'s formerly-open "two interception mechanisms" entry)
/// — factored out once a third call site needed the identical shape, rather
/// than let each new feature reinvent its own `position` + `remove`.
/// The salt `show` derives the editor widget's id from — see the comment at
/// its use in `show` for why it is a pure function of path and pane.
/// The editor widget's id for `path` in `pane`, the same one `show` uses.
pub(super) fn editor_id(path: &std::path::Path, pane: usize) -> egui::Id {
    egui::Id::new(editor_id_salt(path, pane))
}

fn editor_id_salt(path: &std::path::Path, pane: usize) -> String {
    if pane == 0 {
        path.to_string_lossy().into_owned()
    } else {
        format!("{}\u{0}pane{pane}", path.to_string_lossy())
    }
}

/// Keyboard events held back from an editor that doesn't have focus, and
/// put back into the frame's input when dropped, for whichever widget does.
struct KeyboardStash {
    ctx: egui::Context,
    events: Vec<Event>,
}

impl KeyboardStash {
    fn unless_focused(ui: &egui::Ui, widget_id: egui::Id) -> Self {
        let events = if ui.memory(|m| m.has_focus(widget_id)) {
            Vec::new()
        } else {
            ui.input_mut(|i| {
                let (keyboard, rest) = std::mem::take(&mut i.events).into_iter().partition(is_keyboard_event);
                i.events = rest;
                keyboard
            })
        };
        Self {
            ctx: ui.ctx().clone(),
            events,
        }
    }
}

impl Drop for KeyboardStash {
    fn drop(&mut self) {
        if !self.events.is_empty() {
            let events = std::mem::take(&mut self.events);
            self.ctx.input_mut(|i| i.events.extend(events));
        }
    }
}

/// Undo/redo shortcuts, pastes and IME commits — edits whose text was not
/// typed one character at a time.
fn is_restoring_or_pasting_event(event: &Event) -> bool {
    match event {
        Event::Key {
            key: Key::Z | Key::Y,
            pressed: true,
            modifiers,
            ..
        } => modifiers.command,
        Event::Paste(_) | Event::Ime(_) => true,
        _ => false,
    }
}

fn is_keyboard_event(event: &Event) -> bool {
    matches!(
        event,
        Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(_)
    )
}

fn take_event(ui: &egui::Ui, predicate: impl Fn(&Event) -> bool) -> Option<Event> {
    ui.input_mut(|i| {
        let index = i.events.iter().position(predicate)?;
        Some(i.events.remove(index))
    })
}

/// The single character `event` types, if it's exactly one character *and*
/// one this editor auto-pairs — the condition that makes it a candidate for
/// wrap-selection to intercept. Shared between the cheap "is there anything
/// worth loading the persisted caret for" check and the actual removal, so
/// the two can't drift apart on what counts as a match.
fn single_pairable_char(event: &Event) -> Option<char> {
    let Event::Text(s) = event else { return None };
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if is_pairable(c) => Some(c),
        _ => None,
    }
}

fn is_multi_edit_event(event: &Event) -> bool {
    matches!(
        event,
        Event::Text(_)
            | Event::Paste(_)
            | Event::Key {
                key: Key::Backspace | Key::Delete | Key::Enter,
                pressed: true,
                ..
            }
    )
}

fn multi_edit_op_from_events(events: &[Event]) -> MultiEditOp {
    let mut inserted = String::new();
    for event in events {
        match event {
            Event::Text(s) => inserted.push_str(s),
            Event::Paste(s) => inserted.push_str(s),
            Event::Key { key: Key::Enter, .. } => inserted.push('\n'),
            Event::Key {
                key: Key::Backspace, ..
            } => return MultiEditOp::Backspace,
            Event::Key { key: Key::Delete, .. } => return MultiEditOp::Delete,
            _ => {}
        }
    }
    MultiEditOp::Insert(inserted)
}

/// Where `event` presses the primary button, unless Alt is held: that press
/// starts an Alt+Click, which adds a caret to the ones there are.
fn multi_cursor_ending_press(event: &Event) -> Option<egui::Pos2> {
    match event {
        Event::PointerButton {
            pos,
            pressed: true,
            button: egui::PointerButton::Primary,
            modifiers,
        } if !modifiers.alt => Some(*pos),
        _ => None,
    }
}

fn is_multi_cursor_collapse_key(event: &Event) -> bool {
    matches!(
        event,
        Event::Key {
            key: Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Home
                | Key::End
                | Key::PageUp
                | Key::PageDown
                | Key::Escape,
            pressed: true,
            ..
        }
    )
}

#[cfg(test)]
#[path = "diagnostic_navigation_test.rs"]
mod diagnostic_navigation_test;

#[cfg(test)]
mod widget_test;
