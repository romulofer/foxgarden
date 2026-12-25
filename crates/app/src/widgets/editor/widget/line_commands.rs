//! Commands on whole lines, and on what is selected of them.

use egui::{Event, Key};
use fg_core::Document;
use fg_i18n::t;
use syntax::IncrementalParser;

use crate::shortcut;
use crate::widgets::editor::auto_edit::{
    CaseConversion, convert_selection_case, duplicate_line, join_lines, move_lines_down, move_lines_up, sort_lines,
    toggle_line_comments, unique_lines,
};
use crate::widgets::editor::codegen::insert_doc_stubs;
use crate::widgets::editor::text_area;
use crate::widgets::editor::text_area::Caret;
use crate::widgets::editor::text_offset::char_to_byte;
use crate::widgets::editor::widget::buffer_edits::apply_edit;
use crate::widgets::editor::widget::events::take_event;

/// Alt+Up and Alt+Down, with Shift for a copy.
pub(super) fn move_or_duplicate_lines(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
) {
    // Alt+ArrowUp/Down move the selected lines (the current one, when nothing
    // is selected) up/down; Alt+Shift+ArrowUp/Down duplicate the current line
    // (inserted below, cursor landing on the original for Up or the duplicate
    // for Down — matching a widely-used editor convention). Pre-apply, same interception shape as Tab above: egui's
    // own `TextEdit` would otherwise also move/extend-select the cursor
    // via its native arrow-key handling this same frame, competing with
    // this transform.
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
                (Key::ArrowUp, false) => move_lines_up(old_text, anchor, primary),
                (Key::ArrowDown, false) => move_lines_down(old_text, anchor, primary),
                (Key::ArrowUp, true) => {
                    let (duplicated, _) = duplicate_line(old_text, primary);
                    Some((duplicated, primary, primary))
                }
                (Key::ArrowDown, true) => {
                    let (duplicated, cursor_on_duplicate) = duplicate_line(old_text, primary);
                    Some((duplicated, cursor_on_duplicate, cursor_on_duplicate))
                }
                _ => None,
            };
            if let Some((new_full_text, anchor, primary)) = outcome {
                apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &new_full_text);
                *manual_caret = Some(Caret { primary, anchor });
                *old_text = new_full_text;
            }
        }
    }
}

/// Ctrl+/.
pub(super) fn toggle_comments(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
) {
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
                    toggle_line_comments(old_text, range.start, range.end, &comments)
            {
                apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &toggled);
                *manual_caret = Some(Caret {
                    primary: sel_end,
                    anchor: sel_start,
                });
                *old_text = toggled;
            }
        }
    }
}

/// Upper and lower case, from the menu or the keyboard.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn convert_case(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    case_conversion_request: Option<CaseConversion>,
    last_error: &mut Option<String>,
) {
    // Ctrl+Shift+U/L (uppercase/lowercase — the two most commonly wanted)
    // or a Tools menu click (`case_conversion_request`, which also offers
    // Title Case) convert the selected text's case. Same pre-apply,
    // persisted-selection-reading shape as Ctrl+/ above, and for the same
    // reason. Unlike every other transform in this file, there's no
    // sensible fallback to "the cursor's line" — case conversion needs an
    // actual selection — so a request with nothing (or an empty range)
    // selected reports that through `last_error` instead of silently
    // doing nothing.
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
                    convert_selection_case(old_text, range.start, range.end, case)
                {
                    apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &converted);
                    *manual_caret = Some(Caret {
                        primary: sel_end,
                        anchor: sel_start,
                    });
                    *old_text = converted;
                }
            }
            _ => {
                crate::errors::report(last_error, t().errors.select_text_first.to_string());
            }
        }
    }
}

/// Sort Lines, or else Unique Lines.
pub(super) fn sort_or_unique_lines(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    sort_lines_request: bool,
) {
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
    let prior_selection = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.range());

    if let Some(range) = prior_selection {
        let (transformed, sel_start, sel_end) = if sort_lines_request {
            sort_lines(old_text, range.start, range.end)
        } else {
            unique_lines(old_text, range.start, range.end)
        };
        apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &transformed);
        *manual_caret = Some(Caret {
            primary: sel_end,
            anchor: sel_start,
        });
        *old_text = transformed;
    }
}

/// Generate Doc Comment, at every caret. Whether there was something to
/// document.
pub(super) fn add_doc_comments(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    last_error: &mut Option<String>,
) -> bool {
    // A Tools menu click (`doc_comment_request`) inserts the extension's doc
    // comment skeleton above the declaration at each caret. Same pre-apply,
    // persisted-caret-reading shape as sort/unique lines above; nothing to
    // insert (no declaration, already documented, a language no extension
    // documents) is reported rather than silently ignored.
    let mut stubs = Vec::new();
    if let Some((language, tree)) = doc.language.zip(parser.as_ref().and_then(|p| p.tree())) {
        let primary = text_area::peek_caret(ui.ctx(), widget_id).map(|caret| caret.primary);
        let carets = primary.into_iter().chain(doc.extra_selections.iter().map(|range| range.end));
        stubs.extend(
            carets.filter_map(|caret| syntax::doc_stub(tree, old_text, language, char_to_byte(old_text, caret))),
        );
    }
    let (transformed, summaries) = insert_doc_stubs(old_text, &stubs);
    if let Some((&first, rest)) = summaries.split_first() {
        apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &transformed);
        *old_text = transformed;
        // One caret on the empty summary line of each new comment, ready
        // to type into.
        *manual_caret = Some(Caret::at(first));
        let mut extras: Vec<usize> = rest.iter().copied().filter(|&caret| caret != first).collect();
        extras.sort_unstable();
        extras.dedup();
        doc.extra_selections = extras.into_iter().map(|caret| caret..caret).collect();
        true
    } else {
        crate::errors::report(last_error, t().errors.no_doc_target.to_string());
        false
    }
}

/// Ctrl+J.
pub(super) fn join_with_next_line(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    shell_out: &text_area::ShellOutput,
) {
    let ctrl_j_pressed = ui.input(|i| shortcut::pressed(i, Key::J, |held| held.command));
    if ctrl_j_pressed && let Some(primary_caret) = shell_out.caret {
        let text_now = doc.buffer.to_string();
        if let Some((joined, new_cursor)) = join_lines(&text_now, primary_caret.primary) {
            apply_edit(ui.ctx(), widget_id, doc, parser, &text_now, &joined);
            // Everything later this frame (occurrences, bracket match,
            // diagnostic painting) reads `old_text` as the buffer's text.
            *old_text = joined;
            *manual_caret = Some(Caret::at(new_cursor));
        }
    }
}
