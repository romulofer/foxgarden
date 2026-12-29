//! Keys that change the text where it is typed: at every caret, around a
//! selection, Tab, Home, and what is corrected after a letter.

use egui::{Event, Key};
use fg_core::Document;
use syntax::IncrementalParser;

use crate::shortcut;
use crate::style::indent::IndentSettings;
use crate::widgets::editor::auto_edit::{
    apply_auto_indent, apply_auto_pair, apply_auto_pair_delete, indent_selected_lines, out_of_arguments,
    smart_home_target, wrap_selection,
};
use crate::widgets::editor::templates::{UserTemplates, expand, find_expansion, word_before_cursor};
use crate::widgets::editor::text_area::{Caret, word_length_after, word_length_before};
use crate::widgets::editor::text_offset::{byte_to_char, char_to_byte};
use crate::widgets::editor::widget::buffer_edits::{apply_edit, write_edit};
use crate::widgets::editor::widget::completing::abbreviation_at;
use crate::widgets::editor::widget::completion_sources::language_template_tables;
use crate::widgets::editor::widget::events::{
    is_multi_edit_event, is_restoring_or_pasting_event, is_undo_or_redo, multi_edit_op_from_events, single_pairable_char, take_event,
};
use crate::widgets::editor::{multi_cursor, templates, text_area};

/// Whether `event` is Tab or Shift+Tab. With Ctrl or Alt it writes nothing.
fn is_typed_tab(event: &Event) -> bool {
    matches!(event, Event::Key { key: Key::Tab, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.alt)
}

/// What is typed goes in at every caret.
pub(super) fn edit_at_every_caret(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
) {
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
            if intercepted_events.iter().any(is_word_deletion) {
                let is_before = matches!(op, multi_cursor::MultiEditOp::Backspace);
                select_words(old_text, &mut selections, is_before);
            }

            let (new_text, new_cursors) = multi_cursor::apply_multi_edit(old_text, &selections, &op);

            apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &new_text);
            *manual_caret = Some(Caret::at(new_cursors[0]));
            // A cursor folded into another selection comes back sharing
            // its position; keep one cursor per position.
            let mut extras: Vec<usize> = new_cursors[1..].iter().copied().filter(|&c| c != new_cursors[0]).collect();
            extras.sort_unstable();
            extras.dedup();
            doc.extra_selections = extras.into_iter().map(|c| c..c).collect();
            *old_text = new_text;
        }
    }
}

/// Whether `event` deletes a word, not a letter.
fn is_word_deletion(event: &Event) -> bool {
    matches!(event, Event::Key { key: Key::Backspace | Key::Delete, modifiers, .. } if shortcut::is_by_word(*modifiers))
}

/// Has each caret of `selections` without a selection of its own select the
/// word before it, or behind it.
fn select_words(text: &str, selections: &mut [std::ops::Range<usize>], is_before: bool) {
    for selection in selections.iter_mut().filter(|selection| selection.start == selection.end) {
        let byte = char_to_byte(text, selection.start);
        if is_before {
            selection.start -= word_length_before(text, byte);
        } else {
            selection.end += word_length_after(text, byte);
        }
    }
}

/// A bracket or a quote typed over a selection goes around it.
pub(super) fn type_around_selection(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
) {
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
                    wrap_selection(old_text, range.start, range.end, opener)
            {
                apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &wrapped);
                *manual_caret = Some(Caret {
                    primary: sel_end,
                    anchor: sel_start,
                });
                *old_text = wrapped;
            }
        }
    }
}

/// Tab and Shift+Tab.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn press_tab(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    custom_templates: &UserTemplates,
    indent_settings: IndentSettings,
) {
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
    let tab_pressed = ui.input(|i| i.events.iter().any(is_typed_tab));

    if tab_pressed {
        let prior_selection = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range());
        let dedent = ui.input(|i| shortcut::pressed(i, Key::Tab, |held| held.shift));

        if let Some(range) = prior_selection {
            if !range.is_empty() {
                let removed = take_event(ui, is_typed_tab);

                if removed.is_some() {
                    let (indented, sel_start, sel_end) =
                        indent_selected_lines(old_text, range.start, range.end, dedent, indent_settings);
                    apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &indented);
                    *manual_caret = Some(Caret {
                        primary: sel_end,
                        anchor: sel_start,
                    });
                    *old_text = indented;
                }
            } else if dedent {
                let removed = take_event(ui, is_typed_tab);

                if removed.is_some() {
                    let (dedented, _, new_cursor) =
                        indent_selected_lines(old_text, range.start, range.start, true, indent_settings);
                    apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &dedented);
                    *manual_caret = Some(Caret::at(new_cursor));
                    *old_text = dedented;
                }
            } else {
                let word_range = word_before_cursor(old_text, range.start);
                let word_start_byte = char_to_byte(old_text, word_range.start);
                let word_end_byte = char_to_byte(old_text, word_range.end);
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

                let cursor_byte = char_to_byte(old_text, range.start);
                let abbreviation = if template_body.is_none() {
                    abbreviation_at(doc, parser, old_text, cursor_byte, indent_settings)
                } else {
                    None
                };
                let into_lambda = if template_body.is_none() { out_of_arguments(old_text, range.start) } else { None };
                if into_lambda.is_some() || template_body.is_some() || abbreviation.is_some() || !indent_settings.use_tabs {
                    let removed = take_event(ui, is_typed_tab);

                    if removed.is_some() {
                        let (new_full_text, new_cursor) = if let Some(body) = template_body {
                            expand(old_text, word_range, body)
                        } else if let Some((start, item)) = abbreviation {
                            let written = item.written.as_deref().unwrap_or_default();
                            expand(old_text, byte_to_char(old_text, start)..range.start, written)
                        } else if let Some(into_lambda) = into_lambda {
                            into_lambda
                        } else {
                            let unit = indent_settings.unit();
                            let byte = char_to_byte(old_text, range.start);
                            let inserted = format!("{}{unit}{}", &old_text[..byte], &old_text[byte..]);
                            (inserted, range.start + unit.chars().count())
                        };
                        apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &new_full_text);
                        *manual_caret = Some(Caret::at(new_cursor));
                        *old_text = new_full_text;
                    }
                }
            }
        }
    }
}

/// Home.
pub(super) fn press_home(
    ui: &egui::Ui,
    widget_id: egui::Id,
    old_text: &str,
    manual_caret: &mut Option<Caret>,
) {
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
                let target = smart_home_target(old_text, caret.primary);
                *manual_caret = Some(if shift {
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

/// The quotes written for an attribute's `=`, until something else is typed.
#[derive(Clone, Copy, Default)]
struct WrittenQuotes {
    revision: u64,
    caret: usize,
    or_braces: bool,
}

fn written_quotes_id(widget_id: egui::Id) -> egui::Id {
    widget_id.with("written_quotes")
}

/// A quote typed by habit after an `=` that brought its quotes changes nothing,
/// but for the other kind of quote; a `{` puts braces in their place, where the
/// value may be code.
pub(super) fn type_into_written_quotes(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
) {
    let typed = |e: &Event| matches!(e, Event::Text(s) if matches!(s.as_str(), "\"" | "'" | "{"));
    if !ui.input(|i| i.events.iter().any(typed)) {
        return;
    }
    let id = written_quotes_id(widget_id);
    let Some(quotes) = ui.data_mut(|data| data.remove_temp::<WrittenQuotes>(id)) else { return };
    let caret = text_area::peek_caret(ui.ctx(), widget_id);
    let is_untouched = quotes.revision == doc.buffer.revision()
        && caret.is_some_and(|caret| caret.range().is_empty() && caret.primary == quotes.caret);
    if !is_untouched {
        return;
    }
    let is_kept = |e: &Event| typed(e) && (quotes.or_braces || !matches!(e, Event::Text(s) if s == "{"));
    let Some(Event::Text(open)) = take_event(ui, is_kept) else { return };
    let pair = match open.as_str() {
        "'" => "''",
        "{" => "{}",
        _ => return,
    };
    let byte = char_to_byte(old_text, quotes.caret);
    let mut edited = old_text.clone();
    edited.replace_range(byte - 1..byte + 1, pair);
    apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &edited);
    *manual_caret = Some(Caret::at(quotes.caret));
    *old_text = edited;
}

/// Takes in what the text area made of this frame's events, corrected:
/// indentation, closing brackets and tags.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn take_in_typed(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    indent_settings: IndentSettings,
    raw_new_text: String,
    cursor_char: Option<usize>,
    multi_cursor_active_at_start: bool,
) {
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

    // Auto-indent and auto-pair react to a character just *typed*, and
    // only see a ±1-char difference — which an undo/redo, a one-char
    // paste or an IME commit produce too. Run on those, undoing a deleted
    // `{` added a second `}`, and undoing a deleted newline re-indented
    // the restored text.
    let typed = !ui.input(|i| i.events.iter().any(is_restoring_or_pasting_event));
    if ui.input(|i| i.events.iter().any(is_undo_or_redo)) {
        // It may take back what changed the whole file's.
        doc.detected_indent = fg_core::detect_indent(&raw_new_text);
    }
    let (text_after_indent, indent_cursor) = if typed {
        apply_auto_indent(old_text, &raw_new_text, cursor_char, indent_settings)
    } else {
        (std::borrow::Cow::Borrowed(raw_new_text.as_str()), None)
    };
    let corrected = if !typed {
        raw_new_text.clone()
    } else if indent_cursor.is_some() {
        *manual_caret = indent_cursor.map(Caret::at);
        text_after_indent.into_owned()
    } else {
        let paired = apply_auto_pair(old_text, &raw_new_text, cursor_char);
        apply_auto_pair_delete(old_text, &paired, cursor_char)
    };

    write_edit(doc, parser, old_text, &corrected);
    *old_text = corrected;

    // A `>` or `</` just typed closes its tag, in a language that has
    // them. An edit of its own, so one undo takes back only the end tag.
    if typed
        && !multi_cursor_active_at_start
        && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == ">" || s == "/")))
        && let Some(cursor_char) = cursor_char
        && let Some(language) = doc.language
        && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        && let byte = char_to_byte(old_text, cursor_char)
        && let Some(close) = syntax::closing_tag(tree, old_text, language, byte)
    {
        let mut closed = old_text.clone();
        closed.replace_range(close.range, &close.text);
        apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &closed);
        *manual_caret = Some(Caret::at(byte_to_char(&closed, close.caret)));
        *old_text = closed;
    }

    // An attribute's `=` brings the quotes of its value along.
    if typed
        && !multi_cursor_active_at_start
        && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == "=")))
        && let Some(cursor_char) = cursor_char
        && let Some(language) = doc.language
        && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        && let byte = char_to_byte(old_text, cursor_char)
        && old_text[byte..].chars().next().is_none_or(|next| next.is_whitespace() || matches!(next, '>' | '/'))
        && let Some(quotes) = syntax::attribute_quotes(tree, old_text, language, byte)
    {
        let mut quoted = old_text.clone();
        quoted.insert_str(byte, "\"\"");
        apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &quoted);
        let caret = cursor_char + 1;
        *manual_caret = Some(Caret::at(caret));
        *old_text = quoted;
        let written = WrittenQuotes { revision: doc.buffer.revision(), caret, or_braces: quotes.or_braces };
        ui.data_mut(|data| data.insert_temp(written_quotes_id(widget_id), written));
    }
}
