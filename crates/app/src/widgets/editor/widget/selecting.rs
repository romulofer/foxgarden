//! What a key or a click selects, and the carets it adds.

use std::ops::Range;

use egui::{Event, Key};
use fg_core::Document;
use syntax::IncrementalParser;

use crate::shortcut;
use crate::widgets::editor::auto_edit::current_line_range;
use crate::widgets::editor::text_area::Caret;
use crate::widgets::editor::text_offset::{byte_to_char, char_to_byte};
use crate::widgets::editor::widget::events::{is_multi_cursor_collapse_key, multi_cursor_ending_press, take_event};
use crate::widgets::editor::{multi_cursor, text_area};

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

/// Ctrl+W, with Shift to shrink again.
pub(super) fn expand_or_shrink_selection(
    ui: &egui::Ui,
    widget_id: egui::Id,
    id_salt: &str,
    parser: &Option<IncrementalParser>,
    old_text: &str,
    manual_caret: &mut Option<Caret>,
) {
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
            let history_id = egui::Id::new(("selection_expand_history", id_salt));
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
                    let word = multi_cursor::word_range_at(old_text, current.start);
                    if word.is_empty() { current.clone() } else { word }
                } else {
                    current.clone()
                };
                let probe_start = char_to_byte(old_text, probe.start);
                let probe_end = char_to_byte(old_text, probe.end);
                syntax::expand_selection(tree, probe_start, probe_end)
                    .map(|r| byte_to_char(old_text, r.start)..byte_to_char(old_text, r.end))
            };

            if let Some(new_range) = new_range {
                if !shrink {
                    expand_state.history.push(current);
                }
                expand_state.last_applied = Some(new_range.clone());
                *manual_caret = Some(Caret {
                    primary: new_range.end,
                    anchor: new_range.start,
                });
            }

            ui.ctx().data_mut(|d| d.insert_temp(history_id, expand_state));
        }
    }
}

/// Alt+click: one more caret there.
pub(super) fn add_caret_at_click(
    ui: &egui::Ui,
    doc: &mut Document,
    manual_caret: &mut Option<Caret>,
    shell_out: &text_area::ShellOutput,
    prior_primary: Caret,
) {
    // Completes the Alt+Click interception begun above `shell_out`: place a
    // bare secondary cursor at the click position, then restore the
    // primary cursor to `alt_click_prior_primary` (undoing the move the
    // widget's own click handling just made) — same `manual_caret` override
    // mechanism every other post-frame cursor adjustment in this file uses.
    // `interact_pointer_pos()` is `None` if `alt_click_prior_primary` was
    // captured but the click actually landed outside the widget's own
    // bounds (the gutter, say), which correctly no-ops this rather than
    // adding a caret at a stale/wrong position.
    if let Some(click_pos) = shell_out.base.response.interact_pointer_pos()
    {
        let click_char = text_area::char_offset_for_pos(&shell_out.base, &doc.buffer, click_pos);

        if !doc.extra_selections.contains(&(click_char..click_char)) {
            doc.extra_selections.push(click_char..click_char);
        }
        *manual_caret = Some(prior_primary);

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
}

/// Ctrl+D: the word at the caret, then each next place it occurs in.
pub(super) fn select_next_occurrence(
    ui: &egui::Ui,
    doc: &mut Document,
    manual_caret: &mut Option<Caret>,
    shell_out: &text_area::ShellOutput,
) {
    if let Some(primary_caret) = shell_out.caret {
        if primary_caret.is_collapsed() {
            let word = multi_cursor::word_range_at(&doc.buffer.to_string(), primary_caret.primary);
            if !word.is_empty() {
                *manual_caret = Some(Caret {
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
                *manual_caret = Some(Caret {
                    primary: found.end,
                    anchor: found.start,
                });
            }
        }
    }
}

/// A double click selects the word, a triple one the line.
pub(super) fn select_by_clicks(
    ui: &egui::Ui,
    old_text: &str,
    manual_caret: &mut Option<Caret>,
    shell_out: &text_area::ShellOutput,
) {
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
            *manual_caret = Some(Caret {
                primary: line_end,
                anchor: line_start,
            });
        } else if double_clicked {
            let word = multi_cursor::word_range_at(old_text, primary_caret.primary);
            if !word.is_empty() {
                *manual_caret = Some(Caret {
                    primary: word.end,
                    anchor: word.start,
                });
            }
        }
    }
}

/// A key or a click that leaves only the caret there was first.
pub(super) fn end_multi_cursor(
    ui: &egui::Ui,
    doc: &mut Document,
    editor_rect: egui::Rect,
    collapse_after_click: egui::Id,
) {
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
