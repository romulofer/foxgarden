//! The virtualized editor's **interactive shell** (`PLAN.md` Track 19): the
//! `show()` that reads egui's input queue and clipboard each frame, drives
//! the pure caret/edit primitives in `input.rs` and the undo stack in
//! `history.rs`, and paints caret/selection/IME-preedit on top of the
//! virtualized render path from `render.rs`. This is the piece that turns
//! the read-only render (2b) into something actually editable.
//!
//! Drives the live editor as of the PLAN 2g/2h swap — `widget.rs` calls
//! `show` (re-exported as `show_interactive`) in place of `egui::TextEdit`.
//! Kept decoupled from `fg_core::Document` on purpose (a `Rope` in, an
//! `Option<String>` new-text out, same as `render.rs`) so it stays testable
//! without a real document/project.

mod events;
mod paint;
mod state;

use std::ops::Range;

use egui::{Color32, FontId, Id};
use ropey::Rope;
use super::edited_rope::edited_rope;
use super::input::{BlockSelection, Caret, LineIndex, clamp_out_of_hidden, column_of};
use super::render::{
    ContentKey, HighlightSpan, TextAreaOutput, cached_row_counts, layout_visible, layout_visible_wrapped, paint_rows,
    shape_line_range, shape_range,
};
use super::{FoldMap, prefix_rows};

use events::{is_page_key, process_events};
use paint::{paint_block_selection, paint_caret, paint_selection};
use state::{load, store};
pub use state::{has_block_selection, map_caret, move_state, peek_caret, record_edit, set_caret};

/// What an interactive frame produces: the underlying render geometry (for
/// any overlay that still wants it) plus the editing outcome — `new_text`,
/// set exactly on a frame where an event actually mutated the buffer, is the
/// caller's cue to run it through the same `apply_edit` reparse pipeline
/// every other edit path in `widget.rs` already uses. `caret` is `None`
/// exactly when the widget isn't focused this frame — the same semantics
/// `egui::text_edit::TextEditOutput::cursor_range` has (only set inside
/// `handle_events`, gated on `ui.memory(|mem| mem.has_focus(id))`), so a
/// caller porting a `let Some(range) = output.cursor_range` guard (Ctrl+D,
/// Ctrl+J, generation cursor-placement, …) can swap the field name and keep
/// the exact same "only acts while focused" behavior.
pub struct ShellOutput {
    pub base: TextAreaOutput,
    pub new_text: Option<String>,
    pub caret: Option<Caret>,
}

/// Char length of logical line `logical`, excluding its trailing newline —
/// the valid range for a `CCursor` into that line's galley (which was shaped
/// with the newline already stripped, see `render::shape_line`).
fn line_char_len(buffer: &Rope, logical: usize) -> usize {
    let raw = buffer.line(logical.min(buffer.len_lines().saturating_sub(1)));
    raw.chars().filter(|&c| c != '\n' && c != '\r').count()
}

/// Resolves a screen position to a char offset, using rows already shaped in
/// `out` (so it reflects exactly what's painted on screen this frame — see
/// `render::layout_visible`'s doc comment on why pointer resolution always
/// happens against the pre-edit shape). Clamps to the nearest edge row for a
/// click above/below the shaped range, same as `text_area::row_at_y`.
///
/// Public (unlike most of this module) because `widget.rs`'s Alt+Click
/// secondary-cursor and sticky-scroll top-line hit-testing need the exact
/// same screen-position-to-char-offset math this frame's own click handling
/// already uses — the `egui::TextEdit`-era equivalent of both was
/// `output.galley.cursor_from_pos(pos - output.galley_pos)`; this is that,
/// generalized to the per-row-galley model, taking `ShellOutput::base` as
/// `out`.
pub fn char_offset_for_pos(out: &TextAreaOutput, buffer: &Rope, pos: egui::Pos2) -> usize {
    if out.row_galleys.is_empty() {
        return buffer.len_chars();
    }
    let raw_row = ((pos.y - out.content_origin.y) / out.row_height).floor().max(0.0) as usize;
    // The last entry whose block *starts* at-or-before `raw_row` — same
    // "which block contains this row" search `text_area::visible_lines`
    // does over a prefix sum, just over `row_offsets` directly since we
    // already have the per-entry values rather than a line-indexed table.
    // In the no-wrap case this always resolves to `raw_row - visible_rows.
    // start`, same as before word-wrap existed.
    let idx = out
        .row_offsets
        .partition_point(|&r| r <= raw_row)
        .saturating_sub(1)
        .min(out.row_galleys.len() - 1);
    let (logical, galley) = &out.row_galleys[idx];
    // `out` and `buffer` can disagree for a frame: the widget applies some
    // edits after the text area has shaped (completion, auto-edits), so a
    // row may name a line `buffer` no longer has. The end of the buffer is
    // the nearest real position.
    if *logical >= buffer.len_lines() {
        return buffer.len_chars();
    }
    // Below the last line there is no column to aim at: the end of the text.
    if *logical + 1 == buffer.len_lines() && raw_row >= out.row_offsets[idx] + galley.rows.len().max(1) {
        return buffer.len_chars();
    }
    // How far into *this entry's own* (possibly multi-row, once wrapped)
    // galley the click landed — `galley.cursor_from_pos` needs a position
    // relative to the galley's own top, not the viewport's.
    let local_y = raw_row.saturating_sub(out.row_offsets[idx]) as f32 * out.row_height;
    let local = egui::vec2(pos.x - out.content_origin.x, local_y);
    let ccursor = galley.cursor_from_pos(local);
    (buffer.line_to_char(*logical) + ccursor.index.0).min(buffer.len_chars())
}

/// How many lines are in `view` as a whole.
fn lines_in_view(out: &TextAreaOutput, view: egui::Rect) -> usize {
    let is_in_view = |(offset, (_, galley)): &(&usize, &(usize, std::sync::Arc<egui::Galley>))| {
        let top = out.content_origin.y + **offset as f32 * out.row_height;
        let height = galley.rows.len().max(1) as f32 * out.row_height;
        top >= view.top() && top + height <= view.bottom()
    };
    out.row_offsets.iter().zip(&out.row_galleys).filter(is_in_view).count()
}

/// Interactive `show`: renders `buffer` and, when focused, edits it in
/// response to this frame's input. `text` is `buffer.to_string()` — the
/// caller (`widget.rs`) already has this from its own pre-frame
/// stringification, so it's threaded through here rather than re-derived
/// (avoids a second full-buffer allocation every frame). `read_
/// only` mirrors `doc.read_only` (strips every mutating event, same policy
/// `widget.rs::strip_mutating_events` enforces for the `TextEdit` path today
/// — navigation/selection/copy stay live). `spans` are this frame's syntax-
/// highlighting spans (computed by the caller against `buffer`'s *pre*-edit
/// contents — see `render::HighlightSpan`'s doc comment); on an edit frame
/// they're reused as best-effort for the immediate post-edit re-shape below
/// rather than left stale for a whole extra frame, matching the same
/// "highlighted against the not-yet-reparsed tree for one frame" behavior
/// `widget.rs`'s `egui::TextEdit` path already has today (its layouter runs
/// inside the same `show()` call that produces the post-edit text, using
/// whatever `parser` state existed before that edit's own `apply_edit`
/// call).
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is independently threaded per-frame state, not a bundle waiting to be a struct — see widget::show's own too-many-arguments allowance for the same shape"
)]
/// `content_revision` is `fg_core::TextBuffer::revision` for `buffer` —
/// what every shaping cache below is keyed on, so an idle frame recognizes
/// "nothing changed" with an integer compare instead of a full pass over
/// the document.
pub fn show(
    ui: &mut egui::Ui,
    id: Id,
    buffer: &Rope,
    content_revision: u64,
    text: &str,
    font_id: FontId,
    text_color: Color32,
    read_only: bool,
    spans: &[HighlightSpan],
    hidden: &[Range<usize>],
    word_wrap: bool,
    cursor_blink: bool,
) -> ShellOutput {
    let mut state = load(ui, id);
    let caret_at_frame_start = state.caret;
    // Consume any pending externally-driven scroll request (`set_caret`) —
    // taken once here so it can't fire again on a later, unrelated frame.
    let externally_moved = std::mem::take(&mut state.scroll_to_caret);

    // Read (and lock) focus *before* shaping below — `layout_visible`'s own
    // `ui.interact` call is what makes this widget "focusable," and if that
    // runs first, its `Sense::click_and_drag()` participates in egui's
    // default Tab-cycles-focus handling and can steal focus away *within
    // this same frame*, before `process_events` ever sees the Tab event
    // that triggered it — matching `egui::TextEdit`'s own timing (its
    // `handle_events` reads/locks focus from inside the atom closure that
    // runs *before* the widget's own outer `interact` call within the same
    // `allocate()`). `set_focus_lock_filter` itself only ever takes effect
    // starting *next* frame (egui decides a frame's Tab-focus-cycling
    // outcome once, at frame start, from last frame's filter) — so this
    // read/lock order doesn't save focus for a frame with an genuinely
    // fresh, first-ever `request_focus` and a Tab in the very same frame,
    // only for every frame after that, same as `TextEdit`.
    let had_focus_at_frame_start = ui.memory(|m| m.has_focus(id));
    if had_focus_at_frame_start {
        // Without this, egui's default focus-cycling would steal Tab/arrow
        // keys away from a focused widget (moving focus to "the next
        // widget") on subsequent frames — the same reason `egui::TextEdit::
        // code_editor()` sets `lock_focus(true)` (which is exactly this
        // filter). Escape too: it closes a popup or the extra carets, and
        // typing goes on after it. The filter only keeps the focus, so a
        // modal still sees the key.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }

    // Captured *before* `pre`'s own `ui.allocate_space` runs (inside
    // `layout_visible_wrapped`) and reused below for the post-edit reshape,
    // rather than each querying `ui.available_width()` independently: once
    // `pre` allocates its row space, the horizontal layout's cursor has
    // already advanced by that width, so a second query on the same `ui`
    // moments later would see almost nothing left — collapsing every
    // character onto its own wrapped row for that one frame.
    let wrap_width = ui.available_width();
    let content = ContentKey::revision(content_revision);

    // Shape (never paint yet) against the pre-edit buffer: this is what's
    // actually on screen right now, so pointer clicks below resolve against
    // it rather than against text that doesn't exist on screen until this
    // function returns.
    let pre = if word_wrap {
        layout_visible_wrapped(ui, id, buffer, content, font_id.clone(), hidden, spans)
    } else {
        layout_visible(ui, id, buffer, font_id.clone(), hidden, spans)
    };

    if pre.response.clicked() || pre.response.drag_started() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    if pre.response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let has_focus = had_focus_at_frame_start || pre.response.clicked() || pre.response.drag_started();

    // Built once here (from `text`, this
    // frame's starting content) and kept in sync through `process_events`
    // below — rebuilt only when an event actually edits `current`, not on
    // every motion — so every `line_col`/`line_col_to_char`/`char_to_byte`
    // lookup this frame (click resolution here, every `move_*` call in
    // `process_events`, the `clamp_out_of_hidden` call after it returns)
    // binary-searches this instead of each independently rescanning the
    // whole buffer from char/byte 0.
    let mut index = LineIndex::build(text);

    if let Some(pos) = pre.response.interact_pointer_pos() {
        let extend = ui.input(|i| i.modifiers.shift);
        let offset = char_offset_for_pos(&pre, buffer, pos);
        // egui reports `drag_started()` only once the pointer has moved past
        // its click threshold (`max_click_dist`, 6 px, most of a character),
        // so a drag's anchor is resolved at the press point, not where the
        // drag was recognized (`TECHNICAL_DEBT.md` #34).
        let press_offset = if pre.response.drag_started() {
            ui.input(|i| i.pointer.press_origin())
                .map_or(offset, |origin| char_offset_for_pos(&pre, buffer, origin))
        } else {
            offset
        };
        // Alt+drag (`PLAN.md` Track 7): its own
        // selection mode, entirely separate from `caret` below — checked
        // first so a block drag never also moves the linear caret this same
        // frame. Plain Alt+Click (no drag) is deliberately *not* handled
        // here: it still falls through to the ordinary click branch below,
        // exactly as it always has — `widget.rs`'s own Alt+Click
        // interception (multi-cursor) runs *after* this function returns
        // and corrects the caret back, so this function doesn't need to
        // know Alt+Click means something different downstream.
        if ui.input(|i| i.modifiers.alt) && (pre.response.drag_started() || pre.response.dragged()) {
            let (line, col) = index.line_col(offset);
            state.block_selection = Some(if pre.response.drag_started() {
                let (press_line, press_col) = index.line_col(press_offset);
                BlockSelection::at(press_line, press_col).moved_to(line, col)
            } else {
                state
                    .block_selection
                    .unwrap_or_else(|| BlockSelection::at(line, col))
                    .moved_to(line, col)
            });
            state.history.break_run();
        } else {
            // Any non-Alt click or drag exits block-select mode — covers
            // both a deliberate switch back to normal selection and the
            // edge case of releasing Alt mid-drag while the mouse button is
            // still held (next frame's `dragged()` reads as a plain drag).
            state.block_selection = None;
            if pre.response.drag_started() {
                state.caret = Caret {
                    primary: offset,
                    anchor: if extend { state.caret.anchor } else { press_offset },
                };
                state.history.break_run();
            } else if pre.response.dragged() || pre.response.clicked() {
                let keep_anchor = extend || pre.response.dragged();
                state.caret = Caret {
                    primary: offset,
                    anchor: if keep_anchor { state.caret.anchor } else { offset },
                };
            }
        }
        state.preferred_col = Some(column_of(&index, state.caret.primary));
    }

    let mut new_text = None;
    if has_focus {
        let page_lines = lines_in_view(&pre, ui.clip_rect()).saturating_sub(1).max(1);
        new_text = process_events(ui, text, &mut index, &mut state, read_only, hidden, page_lines);
    }

    // Whichever buffer is actually going on screen this frame — the edited
    // one if an event just produced one, else the original — is what both
    // painting and the IME anchor rect below need to agree on, so it's
    // resolved once rather than re-derived at each call site.
    let post_buffer = new_text.as_ref().map(|new| edited_rope(buffer, text, new, &syntax::diff_edit(text, new)));
    let (final_out, final_buffer): (TextAreaOutput, &Rope) = match &post_buffer {
        Some(post_buffer) => {
            // The same *logical lines* `pre` already shaped, re-derived from
            // its own `row_galleys` (contiguous and sorted by construction)
            // rather than `pre.visible_rows` — with word-wrap on that field
            // is a *visual*-row range, not directly a line range, and one
            // entry can now cover more than one of those rows.
            //
            // Capped at the post-edit buffer's own line count: an edit that
            // removed lines (select-all + Backspace) leaves `pre`'s range
            // running past the end, and `shape_line` clamps the line it
            // shapes but the row would keep its old line number, so every
            // overlay reading `base` against the edited buffer would index
            // lines that no longer exist.
            let post_lines = post_buffer.len_lines();
            let lines = pre.row_galleys.first().map_or(0, |(l, _)| *l).min(post_lines)
                ..pre.row_galleys.last().map_or(0, |(l, _)| *l + 1).min(post_lines);
            let mut row_galleys = if word_wrap {
                shape_line_range(ui, post_buffer, lines, hidden, &font_id, spans, wrap_width)
            } else {
                shape_range(ui, post_buffer, pre.visible_rows.clone(), hidden, &font_id, spans)
            };
            row_galleys.retain(|(line, _)| *line < post_lines);
            // Re-derived from the *post*-edit galleys' own row counts,
            // anchored at `pre`'s starting offset — an edit can change how
            // many rows a re-wrapped line takes, so reusing `pre.row_
            // offsets` verbatim here would silently go stale the moment a
            // keystroke changes a wrapped line's row count.
            let mut offset = pre.row_offsets.first().copied().unwrap_or(0);
            let row_offsets: Vec<usize> = row_galleys
                .iter()
                .map(|(_, g)| {
                    let this = offset;
                    offset += g.rows.len().max(1);
                    this
                })
                .collect();
            (
                TextAreaOutput {
                    row_galleys,
                    row_offsets,
                    ..pre.clone()
                },
                post_buffer,
            )
        }
        None => (pre.clone(), buffer),
    };

    // Keyboard motion (`process_events`'s arrow/Home/End arms)
    // operates on the plain char/line model, with no idea a fold hid the
    // line it just landed on — click resolution never has this problem
    // (`char_offset_for_pos` only ever resolves against rows `layout_
    // visible` actually shaped, which `hidden` already excluded), so this
    // only needs to run after keyboard-driven motion, i.e. whenever focused.
    if has_focus && !hidden.is_empty() {
        // `index` already reflects `final_buffer`'s exact content: `process_
        // events` (above) rebuilds it in lockstep with `current` on every
        // edit, and `final_buffer` is that same post-edit `current` (or,
        // absent an edit, still the original `text` `index` started from)
        // — so no separate `final_buffer.to_string()` is needed just to
        // re-derive what `index` already has.
        state.caret.primary =
            clamp_out_of_hidden(&index, state.caret.primary, caret_at_frame_start.primary, hidden);
    }

    // Resets the blink cycle to solid-visible on anything that should make
    // the caret "jump to attention": just gaining focus, a click/drag moving
    // it, an arrow/Home/End move, or an edit — the same set of triggers
    // `egui::text_edit::TextEditState::last_interaction_time` resets on
    // (`response.changed() || selection_changed`, plus the gained-focus
    // case). Without this a click would leave the caret starting mid-blink
    // (possibly invisible) instead of visible right where the user just
    // looked.
    let caret_moved = state.caret != caret_at_frame_start;
    if (!had_focus_at_frame_start && has_focus) || caret_moved || new_text.is_some() {
        state.last_interaction = ui.input(|i| i.time);
    }

    // Keyboard motion (arrow/Home/End/Ctrl+D, …) can land the caret outside
    // the rows this frame's own virtualized shaping covered — `layout_
    // visible{,_wrapped}` only ever shape what's inside `ui.clip_rect()`,
    // which is exactly the stale viewport a moved-off-screen caret needs to
    // scroll *past* — so this can't reuse `final_out.char_rect` (`None` for
    // any row it didn't shape) and instead computes the target row directly
    // from the buffer: `FoldMap::to_visual` in the no-wrap case (row ==
    // line, folds aside), or the same row-count/prefix-sum accounting
    // `layout_visible_wrapped` already builds (and caches) for itself in the
    // word-wrap case. A click/drag is never affected (it only ever lands on
    // an already-visible row), so this only ever fires for genuinely
    // off-screen keyboard motion.
    // Track 19 Phase 1: `cached_row_counts` no longer guarantees every
    // line's row count is real (a never-shaped line reads as its "1 row"
    // baseline guess until scrolled past). A jump landing on/through such a
    // line is only as accurate as that guess until a subsequent small
    // scroll settles it — the same accepted approximation class
    // TECHNICAL_DEBT.md #15 already documents for `tabs.rs`'s own
    // wrap-unaware jump-to-handler scroll math, now shared by this call
    // site too rather than a novel kind of imprecision.
    // An external move scrolls even without focus: the find bar
    // (`editor::find`) selects a match while its own field keeps the
    // keyboard.
    if (has_focus && caret_moved) || externally_moved {
        let line_of = |offset: usize| final_buffer.char_to_line(offset.min(final_buffer.len_chars()));
        let row_of: Box<dyn Fn(usize) -> Option<usize>> = if word_wrap {
            let total_lines = final_buffer.len_lines().max(1);
            // An edit this frame produced `final_buffer` from `buffer`, so
            // it is *not* the text `content` names — see `ContentKey::
            // edited`, which keeps the two from sharing a cache entry.
            let final_content = match &post_buffer {
                Some(_) => ContentKey::edited(content_revision),
                None => content,
            };
            let counts = cached_row_counts(ui, id, final_content, &font_id, wrap_width, hidden, total_lines);
            let rows = prefix_rows(&counts);
            Box::new(move |line| rows.get(line).copied())
        } else {
            Box::new(|line| FoldMap::new(hidden).to_visual(line))
        };
        let rect_of = |offset: usize| {
            let row = row_of(line_of(offset))?;
            let top = final_out.content_origin.y + row as f32 * final_out.row_height;
            let size = egui::vec2(1.0, final_out.row_height);
            Some(egui::Rect::from_min_size(egui::pos2(final_out.content_origin.x, top), size))
        };
        // Page Up and Page Down move the text under the caret, which stays where
        // it is on the screen.
        let paged_from = ui
            .input(|input| input.events.iter().any(is_page_key))
            .then(|| rect_of(caret_at_frame_start.primary))
            .flatten()
            .filter(|before| new_text.is_none() && ui.clip_rect().contains_rect(*before));
        let rect = rect_of(state.caret.primary);
        if let Some((before, rect)) = paged_from.zip(rect) {
            let moved = egui::vec2(0.0, before.top() - rect.top());
            ui.scroll_with_delta_animation(moved, egui::style::ScrollAnimation::none());
        } else if let Some(rect) = rect {
            // A jump from elsewhere (find in files, a build error, go to
            // definition) to a line out of view centers it, as other
            // editors do: scrolled only into view it lands on the edge,
            // easy to miss. A caret moved by the keyboard scrolls the least.
            let align = (externally_moved && !ui.clip_rect().contains_rect(rect)).then_some(egui::Align::Center);
            // An instant jump, not egui's own default eased-over-a-few-
            // frames scroll: every real editor snaps the viewport straight
            // to a keyboard-moved caret rather than animating toward it.
            ui.scroll_to_rect_animation(rect, align, egui::style::ScrollAnimation::none());
        }
    }

    // Selections under the text, the caret over it: `selection.bg_fill` is
    // opaque, and painted last it hid the selected characters.
    if has_focus {
        if let Some(block) = &state.block_selection {
            paint_block_selection(ui, &final_out, block);
        }
        paint_selection(ui, &final_out, final_buffer, &state);
    }
    paint_rows(ui, &final_out, text_color);
    if has_focus {
        paint_caret(ui, &final_out, final_buffer, &state, text_color, cursor_blink);

        // Tell the platform integration where to anchor its IME candidate
        // window — without this, an IME popup (e.g. composing Japanese/
        // Chinese input) would appear wherever it last was instead of
        // tracking the caret, since nothing else in this frame reports it.
        if !read_only && let Some(cursor_rect) = final_out.char_rect(final_buffer, state.caret.primary) {
            ui.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    rect: pre.response.rect,
                    cursor_rect,
                    should_interrupt_composition: false,
                });
            });
        }
    }

    let caret = has_focus.then_some(state.caret);
    store(ui, id, state);

    // The post-edit shape, not `pre`: every overlay the caller paints over
    // `base` (squiggles, whitespace, indent guides, hover) reads it together
    // with the buffer *after* this frame's edit, and `pre`'s rows can name
    // lines that edit removed.
    ShellOutput {
        base: final_out,
        new_text,
        caret,
    }
}

#[cfg(test)]
mod shell_test;
