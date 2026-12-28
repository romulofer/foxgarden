//! The gutters left of the text.

use egui::FontId;
use fg_core::Document;
use syntax::IncrementalParser;

use crate::keymap::{self, Action};
use crate::style::fonts::EditorFont;
use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::painting::paint_line_numbers;
use crate::widgets::editor::run_gutter::RunRequest;
use crate::widgets::editor::widget::line_caches::{counterpart_lines_for, main_entries_for};
use crate::widgets::editor::{
    breakpoint_gutter, code_action, counterpart_gutter, coverage_gutter, diff_gutter, folding, run_gutter, text_area,
};

/// Horizontal breathing room on each side of the line-number gutter's
/// digits, so they don't crowd the window edge or the text they precede.
const GUTTER_PADDING: f32 = 8.0;

/// The gutters left of the text: how wide each is, and what they show.
pub(super) struct Gutters {
    folds: std::sync::Arc<Vec<syntax::FoldRange>>,
    main_entries: std::sync::Arc<Vec<syntax::RunMarker>>,
    counterpart_lines: std::sync::Arc<Vec<usize>>,
    gutter_font_id: FontId,
    breakpoint_gutter_width: f32,
    diff_gutter_width: f32,
    coverage_gutter_width: f32,
    code_action_width: f32,
    run_gutter_width: f32,
    counterpart_gutter_width: f32,
    pub(super) gutter_width: f32,
}

impl Gutters {
    /// `folds` are those of the text as it is now that may be on screen, and
    /// `has_folds` whether it has any at all. `is_checked_here` when problems are
    /// found in it without a server, some with a quick fix.
    #[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
    pub(super) fn measure(
        ui: &egui::Ui,
        widget_id: egui::Id,
        doc: &Document,
        parser: &Option<IncrementalParser>,
        old_text: &str,
        lsp: &crate::lsp_state::LspState,
        is_checked_here: bool,
        folds: std::sync::Arc<Vec<syntax::FoldRange>>,
        has_folds: bool,
        editor_font: EditorFont,
        font_size: f32,
    ) -> Self {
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
        let breakpoint_gutter_width = if doc.takes_breakpoints && doc.language.is_some_and(syntax::is_debuggable) {
            breakpoint_gutter::BREAKPOINT_GUTTER_WIDTH
        } else {
            0.0
        };
        let fold_gutter_width = if !has_folds {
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
        // Reserved whenever a language server, a linter or `missing_imports` tells of this document, not only on
        // the caret line that has an offer: the lightbulb comes and goes as the
        // caret moves and as diagnostics resolve, and a column that came and went
        // with it shifted the whole text sideways each time. The cost is one blank
        // column in a file a server is attached to, the same trade the breakpoint
        // column makes.
        let code_action_width = if lsp.serves(doc) || doc.is_linted || is_checked_here { code_action::GUTTER_WIDTH } else { 0.0 };
        // Same "only reserve it when there's something to show" rule again: a
        // file with no `main` in it — the overwhelming majority of a project's
        // files — keeps exactly the gutter width it had before the run marker
        // existed.
        let main_entries = main_entries_for(
            ui,
            widget_id,
            parser.as_ref(),
            doc.buffer.revision(),
            old_text,
            &doc.path,
        );
        let run_gutter_width = if main_entries.is_empty() {
            0.0
        } else {
            run_gutter::RUN_GUTTER_WIDTH
        };
        let counterpart_lines = counterpart_lines_for(ui, widget_id, doc.buffer.revision(), old_text);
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
        Self {
            folds,
            main_entries,
            counterpart_lines,
            gutter_font_id,
            breakpoint_gutter_width,
            diff_gutter_width,
            coverage_gutter_width,
            code_action_width,
            run_gutter_width,
            counterpart_gutter_width,
            gutter_width,
        }
    }

    /// The line numbers, and what changed or was covered beside them.
    pub(super) fn paint_lines(&self, ui: &egui::Ui, shell_out: &text_area::ShellOutput, doc: &Document, gutter_left: f32, dark_mode: bool) {
        // The diff bar sits flush against the text's own left edge (the
        // innermost sliver of the gutter, reserved above via `diff_gutter_
        // width`); line numbers right-align against what's left of the gutter
        // once that sliver is set aside, so their own position is unaffected by
        // whether a diff bar is present this frame or not.
        paint_line_numbers(
            ui,
            &shell_out.base,
            gutter_left + self.gutter_width - self.diff_gutter_width - self.coverage_gutter_width - GUTTER_PADDING,
            self.gutter_font_id.clone(),
            ui.visuals().dark_mode,
        );
        diff_gutter::paint_diff_gutter(
            ui,
            &shell_out.base,
            &doc.diff_hunks,
            gutter_left + self.gutter_width,
            dark_mode,
        );
        coverage_gutter::paint_coverage_gutter(
            ui,
            &shell_out.base,
            &doc.coverage_lines,
            gutter_left + self.gutter_width - self.diff_gutter_width,
            dark_mode,
        );
    }

    /// What can be clicked: runs, counterparts, folds, quick fixes, breakpoints.
    #[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
    pub(super) fn show_marks(
        &self,
        ui: &mut egui::Ui,
        shell_out: &text_area::ShellOutput,
        widget_id: egui::Id,
        id_salt: &str,
        doc: &mut Document,
        code_action_gutter: &mut CodeActionGutter,
        run_request: &mut Option<RunRequest>,
        counterpart_request: &mut Option<usize>,
        gutter_left: f32,
        pane_rect: egui::Rect,
        dark_mode: bool,
    ) {
        // Immediately right of the quick-fix lightbulb and left of the fold
        // column, so the run marker sits in the same "actions on this line"
        // band rather than among the line numbers.
        if self.run_gutter_width > 0.0
            && let Some(request) = run_gutter::show_run_gutter(
                ui,
                &shell_out.base,
                &self.main_entries,
                &doc.path,
                doc.language.is_some_and(syntax::is_debuggable),
                id_salt,
                gutter_left + self.breakpoint_gutter_width + self.code_action_width,
            )
        {
            *run_request = Some(request);
        }
        if self.counterpart_gutter_width > 0.0
            && let Some(line) = counterpart_gutter::show_counterpart_gutter(
                ui,
                &shell_out.base,
                &self.counterpart_lines,
                id_salt,
                gutter_left + self.breakpoint_gutter_width + self.code_action_width + self.run_gutter_width,
                dark_mode,
            )
        {
            *counterpart_request = Some(line);
        }
        folding::show_fold_gutter(
            ui,
            &shell_out.base,
            &self.folds,
            &mut doc.folded_lines,
            id_salt,
            gutter_left + self.breakpoint_gutter_width + self.code_action_width + self.run_gutter_width + self.counterpart_gutter_width,
            dark_mode,
        );
        folding::paint_collapsed_markers(ui, &shell_out.base, &self.folds, &doc.folded_lines, dark_mode);
        let code_action_id = egui::Id::new(("code_action_popup", widget_id));
        let is_picked = code_action_gutter.paint(
            ui,
            code_action_id,
            &shell_out.base,
            &doc.buffer,
            gutter_left + self.breakpoint_gutter_width,
            pane_rect,
            dark_mode,
        );
        if is_picked {
            ui.memory_mut(|mem| mem.request_focus(widget_id));
        }
        if self.breakpoint_gutter_width > 0.0 {
            // The focused editor's alone: a file split in two panes is shown twice.
            if ui.memory(|m| m.has_focus(widget_id))
                && ui.input(|i| keymap::pressed(i, Action::ToggleBreakpoint))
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
    }
}
