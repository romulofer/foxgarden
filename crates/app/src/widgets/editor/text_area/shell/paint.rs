//! Paints the caret and the selections.

use std::ops::Range;

use egui::{Color32, Stroke};
use ropey::Rope;

use super::line_char_len;
use super::state::ShellState;
use crate::widgets::editor::text_area::input::BlockSelection;
use crate::widgets::editor::text_area::render::TextAreaOutput;

/// The primary selection, if any: a filled rect per visible row it
/// touches. Painted before the text, which stays readable on top.
pub(super) fn paint_selection(ui: &egui::Ui, out: &TextAreaOutput, buffer: &Rope, state: &ShellState) {
    let range = state.caret.range();
    if range.is_empty() {
        return;
    }
    let painter = ui.painter();
    let selection_color = ui.visuals().selection.bg_fill;
    for (i, (logical, _)) in out.row_galleys.iter().enumerate() {
        let line_start = buffer.line_to_char(*logical);
        let line_len = line_char_len(buffer, *logical);
        let line_end = line_start + line_len;
        if range.end <= line_start || range.start > line_end {
            continue;
        }
        let start_col = range.start.max(line_start) - line_start;
        let end_col = range.end.min(line_end) - line_start;
        paint_column_span(painter, out, i, start_col..end_col, selection_color);
    }
}

/// Paints the primary caret — blinking, on the same on/off cycle
/// `egui::text_selection::visuals::paint_text_cursor` drives real
/// `egui::TextEdit`s with, anchored at `state.last_interaction` rather than
/// unconditionally solid.
pub(super) fn paint_caret(
    ui: &egui::Ui,
    out: &TextAreaOutput,
    buffer: &Rope,
    state: &ShellState,
    text_color: Color32,
    cursor_blink: bool,
) {
    let painter = ui.painter();
    let caret_color = ui.visuals().text_cursor.stroke.color;
    let _ = text_color;

    if let Some(rect) = out.char_rect(buffer, state.caret.primary) {
        if caret_visible(ui, state.last_interaction, cursor_blink) {
            painter.line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(1.5, caret_color));
        }
        if let Some(ime) = &state.ime_range
            && let (Some(start), Some(end)) = (out.char_rect(buffer, ime.start), out.char_rect(buffer, ime.end))
        {
            let y = start.bottom();
            painter.line_segment(
                [egui::pos2(start.left(), y), egui::pos2(end.left(), y)],
                Stroke::new(1.0, caret_color),
            );
        }
    }
}

/// `PLAN.md` Track 7 Phase 1's "second highlight-painting path": a filled
/// rect at the *same* `cols()` char-column range on every row `block`
/// spans, unlike `paint_caret`'s per-line clamp to that line's own length —
/// that lack of clamping is exactly what makes this rectangular rather than
/// per-line-linear. A row shorter than `cols().end` still
/// gets a rect stretching out to that column, past its own last character,
/// same as every other block-select editor's own visual convention (VS
/// Code, IntelliJ, Sublime).
pub(super) fn paint_block_selection(ui: &egui::Ui, out: &TextAreaOutput, block: &BlockSelection) {
    let cols = block.cols();
    if cols.is_empty() {
        // A straight vertical drag with no horizontal movement yet — a
        // real, valid `BlockSelection`, just not yet wide enough to paint
        // anything visible.
        return;
    }
    let painter = ui.painter();
    let selection_color = ui.visuals().selection.bg_fill;
    for line in block.lines() {
        let Some(i) = out.row_galleys.iter().position(|(logical, _)| *logical == line) else {
            continue;
        };
        paint_column_span(painter, out, i, cols.clone(), selection_color);
    }
}

/// Fills columns `cols` of the logical line shaped as `out.row_galleys[i]`,
/// one rect per visual row the span touches. A wrapped line's galley has
/// several rows, and each part of the span has to be painted on its own row
/// at that row's x offsets — painting a single rect at the galley's first
/// row put a selection made on the second row over unrelated text on the
/// first. Columns past the line's last character extend the last row (a
/// block selection wider than a short line).
fn paint_column_span(painter: &egui::Painter, out: &TextAreaOutput, i: usize, cols: Range<usize>, color: Color32) {
    let Some((_, galley)) = out.row_galleys.get(i) else {
        return;
    };
    let last = galley.rows.len().saturating_sub(1);
    let mut row_start = 0usize;
    for (r, placed) in galley.rows.iter().enumerate() {
        let row_len = placed.row.char_count_excluding_newline().0;
        let row_end = if r == last { usize::MAX } else { row_start + row_len };
        let from = cols.start.max(row_start);
        let to = cols.end.min(row_end);
        if from < to {
            let x_of = |col: usize| {
                let column = col - row_start;
                let x = if column > row_len {
                    // Past the row's text: as far right again as the extra
                    // columns would reach at the row's average glyph width.
                    let width = if row_len == 0 { out.row_height * 0.5 } else { placed.row.size.x / row_len as f32 };
                    placed.row.size.x + (column - row_len) as f32 * width
                } else {
                    placed.row.x_offset(egui::epaint::text::CharIndex(column))
                };
                out.content_origin.x + placed.pos.x + x
            };
            let y = out.content_origin.y + (out.row_offsets[i] + r) as f32 * out.row_height;
            painter.rect_filled(
                egui::Rect::from_min_max(egui::pos2(x_of(from), y), egui::pos2(x_of(to), y + out.row_height)),
                0.0,
                color,
            );
        }
        row_start += placed.char_count_including_newline().0;
    }
}

/// Whether the caret should be drawn solid this frame, and the driver of the
/// blink animation itself — mirrors `egui::text_selection::visuals::
/// paint_text_cursor`'s own cycle math (`time_in_cycle` against `on_duration`/
/// `off_duration` from `Visuals::text_cursor`) so this widget's blink looks
/// and feels identical to a real `egui::TextEdit`'s, and schedules the next
/// repaint itself (`request_repaint_after`) so the "off" half of the cycle
/// actually arrives rather than only ever repainting in response to input.
/// Respects `Visuals::text_cursor.blink` (always solid if the theme disables
/// it), `cursor_blink` (View > Blinking Cursor — this app's own on/off
/// switch, same idea as the theme's but user-facing and independent of it),
/// and the viewport's own focus (no point animating — or repainting — a
/// caret nobody can see because the OS window itself isn't focused).
fn caret_visible(ui: &egui::Ui, last_interaction: f64, cursor_blink: bool) -> bool {
    if !cursor_blink || !ui.visuals().text_cursor.blink || !ui.input(|i| i.focused) {
        return true;
    }

    let on_duration = ui.visuals().text_cursor.on_duration;
    let off_duration = ui.visuals().text_cursor.off_duration;
    let total_duration = on_duration + off_duration;
    if total_duration <= 0.0 {
        return true;
    }

    let now = ui.input(|i| i.time);
    let time_since_interaction = (now - last_interaction).max(0.0);
    let time_in_cycle = (time_since_interaction % total_duration as f64) as f32;

    let (visible, wake_in) = if time_in_cycle < on_duration {
        (true, on_duration - time_in_cycle)
    } else {
        (false, total_duration - time_in_cycle)
    };
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f32(wake_in.max(0.0)));
    visible
}
