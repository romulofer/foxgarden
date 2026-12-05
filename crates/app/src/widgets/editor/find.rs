//! Find in the open file (Ctrl+F): a bar above the editor pane holds the
//! query, every match in the painted rows is highlighted, and Enter /
//! Shift+Enter (or F3 / Shift+F3) select the next / previous one.
//!
//! The bar is drawn by `panels::tabs` *before* `editor::show`, not inside
//! it: `show` sets aside every keyboard event while its own text area lacks
//! focus (`KeyboardStash`), which would starve a text field drawn there.
//! The state lives in the context's temp data under the editor's own id, so
//! each open file (and each split pane) keeps its own query, and nothing new
//! is threaded through `show`'s parameter list.
//!
//! Matches are recomputed only when the query, an option or the buffer
//! revision changes, never on an idle frame; painting binary-searches them
//! down to the rows the text area shaped.

use std::ops::Range;
use std::sync::Arc;

use egui::{Event, Key, Modifiers};
use fg_core::{Document, TextBuffer};
use fg_i18n::{msg, t};

use super::text_area::{self, Caret, TextAreaOutput};
use crate::style::{icons, theme};

#[derive(Clone, Default)]
struct FindState {
    open: bool,
    query: String,
    case_sensitive: bool,
    whole_word: bool,
    cache: Option<CachedMatches>,
}

#[derive(Clone)]
struct CachedMatches {
    revision: u64,
    query: String,
    case_sensitive: bool,
    whole_word: bool,
    matches: Arc<Vec<Range<usize>>>,
}

impl FindState {
    /// Every match of the query in the buffer, as sorted char ranges.
    /// `text` is called only when the cached answer is stale.
    fn matches(&mut self, revision: u64, text: impl FnOnce() -> String) -> Arc<Vec<Range<usize>>> {
        if self.query.is_empty() {
            return Arc::default();
        }
        if let Some(cached) = &self.cache
            && cached.revision == revision
            && cached.case_sensitive == self.case_sensitive
            && cached.whole_word == self.whole_word
            && cached.query == self.query
        {
            return cached.matches.clone();
        }
        let matches = Arc::new(find_matches(&text(), &self.query, self.case_sensitive, self.whole_word));
        self.cache = Some(CachedMatches {
            revision,
            query: self.query.clone(),
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            matches: matches.clone(),
        });
        matches
    }
}

fn state_id(editor_id: egui::Id) -> egui::Id {
    editor_id.with("find_state")
}

/// The query field's id: the editor's own id plus a fixed suffix, so tests
/// and the bar agree on it without sharing state.
pub(super) fn query_id(editor_id: egui::Id) -> egui::Id {
    editor_id.with("find_query")
}

fn load(ctx: &egui::Context, editor_id: egui::Id) -> Option<FindState> {
    ctx.data(|d| d.get_temp::<FindState>(state_id(editor_id)))
}

fn store(ctx: &egui::Context, editor_id: egui::Id, state: FindState) {
    ctx.data_mut(|d| d.insert_temp(state_id(editor_id), state));
}

/// Every non-overlapping occurrence of `query` in `text`, as char ranges in
/// ascending order. `whole_word` keeps only those not touching an
/// identifier character (`alnum` or `_`) on either side.
pub(super) fn find_matches(text: &str, query: &str, case_sensitive: bool, whole_word: bool) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let haystack: Vec<char> = text.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let same = |a: char, b: char| {
        a == b
            || (!case_sensitive
                && if a.is_ascii() && b.is_ascii() {
                    a.eq_ignore_ascii_case(&b)
                } else {
                    a.to_lowercase().eq(b.to_lowercase())
                })
    };

    let mut found = Vec::new();
    let mut start = 0;
    while start + needle.len() <= haystack.len() {
        let end = start + needle.len();
        let hit = haystack[start..end].iter().zip(&needle).all(|(&a, &b)| same(a, b))
            && (!whole_word
                || ((start == 0 || !is_word(haystack[start - 1]))
                    && (end == haystack.len() || !is_word(haystack[end]))));
        if hit {
            found.push(start..end);
            start = end;
        } else {
            start += 1;
        }
    }
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The first match starting at or after the selection's end.
    Next,
    /// The last match ending at or before the selection's start.
    Previous,
    /// The first match starting at or after the selection's start: while
    /// typing, so a match the selection already covers stays selected as
    /// the query grows.
    FromSelectionStart,
}

/// Which match `step` lands on from `selection`, wrapping around either end.
pub(super) fn target(matches: &[Range<usize>], selection: Range<usize>, step: Step) -> Option<Range<usize>> {
    if matches.is_empty() {
        return None;
    }
    let index = match step {
        Step::Next => matches.partition_point(|m| m.start < selection.end) % matches.len(),
        Step::FromSelectionStart => matches.partition_point(|m| m.start < selection.start) % matches.len(),
        Step::Previous => matches
            .partition_point(|m| m.end <= selection.start)
            .checked_sub(1)
            .unwrap_or(matches.len() - 1),
    };
    Some(matches[index].clone())
}

/// The 0-based position of the match `selection` covers exactly, if any.
pub(super) fn current_index(matches: &[Range<usize>], selection: &Range<usize>) -> Option<usize> {
    let index = matches.partition_point(|m| m.start < selection.start);
    matches.get(index).filter(|m| *m == selection).map(|_| index)
}

/// Removes a press of `key` with exactly `modifiers` from this frame's
/// events; true when there was one.
fn take_key(ui: &egui::Ui, key: Key, modifiers: Modifiers) -> bool {
    ui.input_mut(|i| {
        let position = i.events.iter().position(|e| {
            matches!(e, Event::Key { key: k, pressed: true, modifiers: m, .. } if *k == key && m.matches_exact(modifiers))
        });
        position.map(|p| i.events.remove(p)).is_some()
    })
}

/// Focuses the query field with its whole text selected, so typing replaces
/// the previous query.
fn focus_query(ctx: &egui::Context, query_id: egui::Id, query_chars: usize) {
    let mut text_state = egui::text_edit::TextEditState::load(ctx, query_id).unwrap_or_default();
    text_state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(query_chars),
    )));
    text_state.store(ctx, query_id);
    ctx.memory_mut(|m| m.request_focus(query_id));
}

/// The find bar for `doc`'s editor in `pane`. Ctrl+F (with the editor or
/// the bar focused) opens it, prefilled with a single-line selection; it
/// draws nothing while closed. Call it before `editor::show` for the same
/// pane, so Ctrl+F and F3 never reach the text area.
pub fn show_bar(ui: &mut egui::Ui, doc: &Document, pane: usize) {
    let ctx = ui.ctx().clone();
    let editor_id = super::widget::editor_id(&doc.path, pane);
    let query_id = query_id(editor_id);
    let editor_focused = ctx.memory(|m| m.has_focus(editor_id));
    let query_focused = ctx.memory(|m| m.has_focus(query_id));
    let caret = text_area::peek_caret(&ctx, editor_id).unwrap_or(Caret::at(0));

    let open_requested = (editor_focused || query_focused) && take_key(ui, Key::F, Modifiers::COMMAND);
    let stored = load(&ctx, editor_id);
    if !open_requested && !stored.as_ref().is_some_and(|s| s.open) {
        return;
    }
    let mut state = stored.unwrap_or_default();

    let mut step = None;
    if open_requested {
        let selection = caret.range();
        if editor_focused
            && !selection.is_empty()
            && doc.buffer.char_to_line(selection.start) == doc.buffer.char_to_line(selection.end)
        {
            state.query = doc.buffer.slice(selection).to_string();
        }
        state.open = true;
        focus_query(&ctx, query_id, state.query.chars().count());
    } else if editor_focused || query_focused {
        if take_key(ui, Key::F3, Modifiers::SHIFT) {
            step = Some(Step::Previous);
        } else if take_key(ui, Key::F3, Modifiers::NONE) {
            step = Some(Step::Next);
        }
    }

    let mut refocus = false;
    let mut close = false;
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut state.query)
                .id(query_id)
                .hint_text(t().editor.find_hint)
                .desired_width(240.0),
        );
        if response.changed() {
            step = Some(Step::FromSelectionStart);
        }
        if response.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                step = Some(if ui.input(|i| i.modifiers.shift) {
                    Step::Previous
                } else {
                    Step::Next
                });
                refocus = true;
            } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                close = true;
            }
        }

        let toggles = [
            (
                &mut state.case_sensitive,
                icons::CASE_SENSITIVE,
                t().editor.find_match_case,
            ),
            (&mut state.whole_word, icons::WHOLE_WORD, t().editor.find_whole_word),
        ];
        for (flag, icon, hint) in toggles {
            if ui
                .add(egui::Button::selectable(*flag, icon.to_string()))
                .on_hover_text(hint)
                .clicked()
            {
                *flag = !*flag;
                step = Some(Step::FromSelectionStart);
                refocus = true;
            }
        }

        let matches = state.matches(doc.buffer.revision(), || doc.buffer.to_string());
        if !state.query.is_empty() {
            let label = if matches.is_empty() {
                t().editor.find_no_results.to_string()
            } else if let Some(index) = current_index(&matches, &caret.range()) {
                msg::find_position(index + 1, matches.len())
            } else if matches.len() == 1 {
                t().editor.find_one_result.to_string()
            } else {
                msg::find_count(matches.len())
            };
            ui.label(label);
        }

        let buttons = [
            (icons::ARROW_UP, t().editor.find_previous, Step::Previous),
            (icons::ARROW_DOWN, t().editor.find_next, Step::Next),
        ];
        for (icon, hint, button_step) in buttons {
            if ui
                .add_enabled(!matches.is_empty(), egui::Button::new(icon.to_string()))
                .on_hover_text(hint)
                .clicked()
            {
                step = Some(button_step);
                refocus = true;
            }
        }
        if ui
            .button(icons::CLOSE.to_string())
            .on_hover_text(t().editor.find_close)
            .clicked()
        {
            close = true;
        }
    });

    if let Some(step) = step
        && !close
    {
        let matches = state.matches(doc.buffer.revision(), || doc.buffer.to_string());
        if let Some(found) = target(&matches, caret.range(), step) {
            text_area::set_caret(
                &ctx,
                editor_id,
                Caret {
                    anchor: found.start,
                    primary: found.end,
                },
            );
            // The match count reads the caret before this move.
            ctx.request_repaint();
        }
    }

    if close {
        state.open = false;
        ctx.memory_mut(|m| m.request_focus(editor_id));
    } else if refocus {
        ctx.memory_mut(|m| m.request_focus(query_id));
    }
    store(&ctx, editor_id, state);
}

/// Highlights the open find bar's matches in the rows `out` shaped: the one
/// the selection covers stronger than the rest. A no-op while the bar is
/// closed or empty.
pub(super) fn paint_matches(ui: &egui::Ui, editor_id: egui::Id, buffer: &TextBuffer, out: &TextAreaOutput) {
    let ctx = ui.ctx();
    let Some(mut state) = load(ctx, editor_id).filter(|s| s.open && !s.query.is_empty()) else {
        return;
    };
    let matches = state.matches(buffer.revision(), || buffer.to_string());
    store(ctx, editor_id, state);

    let (Some((first_line, _)), Some((last_line, _))) = (out.row_galleys.first(), out.row_galleys.last()) else {
        return;
    };
    let window_start = buffer.line_to_char(*first_line);
    let window_end = if last_line + 1 < buffer.len_lines() {
        buffer.line_to_char(last_line + 1)
    } else {
        buffer.len_chars()
    };
    let from = matches.partition_point(|m| m.end <= window_start);
    let to = matches.partition_point(|m| m.start < window_end).max(from);

    let selection = text_area::peek_caret(ctx, editor_id).map(|c| c.range());
    let dark_mode = ui.visuals().dark_mode;
    let painter = ui.painter();
    for found in &matches[from..to] {
        let (Some(start), Some(end)) = (out.char_rect(buffer, found.start), out.char_rect(buffer, found.end)) else {
            continue;
        };
        let rect = egui::Rect::from_min_max(start.left_top(), egui::pos2(end.left(), end.bottom()));
        if selection.as_ref() == Some(found) {
            let color = theme::find_current_match(dark_mode);
            painter.rect_filled(rect, 2.0, color.gamma_multiply(0.5));
            painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
        } else {
            painter.rect_filled(rect, 2.0, theme::find_match(dark_mode));
        }
    }
}

#[cfg(test)]
#[path = "find_test.rs"]
mod find_test;
