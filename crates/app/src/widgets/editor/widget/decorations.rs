//! What is painted on the text besides its colors.

use egui::FontId;
use fg_core::{Diagnostic, Document};
use syntax::IncrementalParser;

use crate::keymap::{self, Action};
use crate::panels::command_palette::Command;
use crate::style::fonts::EditorFont;
use crate::style::indent::IndentSettings;
use crate::style::view::ViewSettings;
use crate::widgets::editor::painting::{
    paint_blame_annotation, paint_bracket_match, paint_diagnostic_ruler, paint_diagnostics, paint_extra_selections,
    paint_indent_guides, paint_occurrence_highlights, paint_sticky_scroll, paint_whitespace,
};
use crate::widgets::editor::text_area::Caret;
use crate::widgets::editor::text_offset::{byte_to_char, char_to_byte};
use crate::widgets::editor::widget::line_caches::occurrences_for;
use crate::widgets::editor::widget::navigation::neighbouring_diagnostic;
use crate::widgets::editor::{multi_cursor, text_area};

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
pub(super) fn sticky_headers_to_pin(scope_lines: &[usize], top_line: usize, max_depth: usize) -> Vec<usize> {
    scope_lines
        .iter()
        .copied()
        .filter(|&line| line < top_line)
        .take(max_depth)
        .collect()
}

/// Marks that follow the caret or the search, and guides.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn paint_over_text(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    view_settings: ViewSettings,
    indent_settings: IndentSettings,
) {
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
        let word_range = multi_cursor::word_range_at(old_text, primary_caret.primary);
        if !word_range.is_empty() {
            let word = &old_text[char_to_byte(old_text, word_range.start)..char_to_byte(old_text, word_range.end)];
            let occurrences = occurrences_for(ui, widget_id, doc.buffer.revision(), old_text, word);
            paint_occurrence_highlights(ui, &shell_out.base, &doc.buffer, &occurrences);
        }
    }

    // Find in file (Ctrl+F): the bar is drawn by `panels::tabs` above this
    // editor; its matches are painted here, over the rows just shaped.
    crate::widgets::editor::find::paint_matches(ui, widget_id, &doc.buffer, &shell_out.base);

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
        let cursor_byte = char_to_byte(old_text, primary_caret.primary);
        if let Some(pair) = syntax::bracket_match(tree, old_text, language, cursor_byte) {
            paint_bracket_match(ui, &shell_out.base, &doc.buffer, pair);
        }
    }

    if view_settings.show_indent_guides {
        paint_indent_guides(ui, &shell_out.base, &doc.buffer, indent_settings);
    }
    if view_settings.show_whitespace {
        paint_whitespace(ui, &shell_out.base, &doc.buffer);
    }
}

/// Squiggles and the ruler, and F8 to go from one problem to the next.
pub(super) fn show_diagnostics(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &Document,
    old_text: &str,
    manual_caret: &mut Option<Caret>,
    shell_out: &text_area::ShellOutput,
) {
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
    let next_diagnostic = ui.input(|i| keymap::pressed(i, Command::NextDiagnostic.into()));
    let previous_diagnostic = ui.input(|i| keymap::pressed(i, Action::PreviousDiagnostic));
    if (next_diagnostic || previous_diagnostic) && !all_diagnostics.is_empty() {
        let caret = text_area::peek_caret(ui.ctx(), widget_id).map_or(0, |caret| caret.primary);
        let caret_byte = char_to_byte(old_text, caret);
        if let Some(target) = neighbouring_diagnostic(&all_diagnostics, caret_byte, next_diagnostic) {
            *manual_caret = Some(Caret::at(byte_to_char(old_text, target.min(old_text.len()))));
        }
    }

    paint_diagnostics(ui, &shell_out.base, &doc.buffer, old_text, &all_diagnostics);
    paint_diagnostic_ruler(ui, &shell_out.base, &doc.buffer, old_text, &all_diagnostics);
    paint_extra_selections(ui, &shell_out.base, &doc.buffer, &doc.extra_selections);
}

/// Who last changed the caret's line, and when.
pub(super) fn paint_blame(
    ui: &egui::Ui,
    doc: &Document,
    shell_out: &text_area::ShellOutput,
    editor_font: EditorFont,
    font_size: f32,
    dark_mode: bool,
) {
    if let Some(primary_caret) = shell_out.caret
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
}

/// Sticky scroll: the headers of what the first line on screen is in.
pub(super) fn pin_headers(
    ui: &egui::Ui,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    editor_font: EditorFont,
    font_size: f32,
) {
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
    if let Some((tree, language)) = parser.as_ref().and_then(|p| p.tree().map(|t| (t, p.language())))
    {
        let top_pos = egui::pos2(shell_out.base.content_origin.x, ui.clip_rect().top());
        let top_char = text_area::char_offset_for_pos(&shell_out.base, &doc.buffer, top_pos);
        let line_count = doc.buffer.len_lines();
        let top_line = doc.buffer.char_to_line(top_char.min(doc.buffer.len_chars()));
        if top_line > 0 && line_count > 0 {
            let top_byte = doc.buffer.line_to_byte(top_line.min(line_count - 1));
            let scope_lines: Vec<usize> = syntax::enclosing_scope_starts_in(tree, old_text, top_byte, language)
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
}
