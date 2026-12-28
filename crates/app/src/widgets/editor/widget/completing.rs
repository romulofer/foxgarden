//! When the completion popup opens, follows what is typed and closes, and
//! what its keys do.

use egui::{Event, Key};
use fg_core::{Document, Language, Project};
use syntax::IncrementalParser;

use crate::keymap::{self, Action};
use crate::lsp_state::CompletionTrigger;
use crate::style::indent::IndentSettings;
use crate::widgets::editor::completion::{CompletionItem, CompletionKind, CompletionState, insert_completion};
use crate::widgets::editor::templates::{UserTemplates, expand, find_expansion};
use crate::widgets::editor::text_area::Caret;
use crate::widgets::editor::text_offset::{byte_to_char, char_to_byte};
use crate::widgets::editor::widget::buffer_edits::apply_edit;
use crate::widgets::editor::widget::completion_sources::{
    completion_site_at, completion_word_start, ends_a_receiver, follow_names, language_template_tables, markup_popup,
    members_behind_the_dot, open_word_popup,
};
use crate::widgets::editor::widget::events::take_event;
use crate::widgets::editor::widget::type_lookup::{KnownTypes, address_of};
use crate::widgets::editor::{config_completion, import_completion, path_completion, templates, text_area};

/// Ctrl+Space.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn open_completion_on_request(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    project: Option<&Project>,
    lsp: &mut crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    custom_templates: &UserTemplates,
) {
    // The Complete key (Ctrl+Space) force-opens word-completion regardless of how many
    // identifier characters are already typed — for
    // suggestions after just one character, or after moving the cursor back
    // into an existing word. Anchored at `word_before_cursor`'s *start*,
    // not the raw cursor position, so whatever's already been typed of the
    // current word still acts as the initial filter prefix instead of every
    // candidate showing unfiltered.
    let ctrl_space_pressed = ui.input(|i| keymap::pressed(i, Action::Complete));
    let ctrl_space_caret = ctrl_space_pressed
        .then(|| text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.primary))
        .flatten()
        .filter(|&cursor_char| {
            let cursor_byte = char_to_byte(old_text, cursor_char);
            completion.as_ref().is_none_or(|state| state.is_only_waiting(old_text, cursor_byte))
        });
    // Inside an import's path string the folder's entries are what
    // makes sense, not the buffer's words.
    let path_popup = ctrl_space_caret.and_then(|cursor_char| {
        let tree = parser.as_ref().and_then(|p| p.tree())?;
        path_completion::popup_at(doc.language?, tree, old_text, char_to_byte(old_text, cursor_char), &doc.path)
    });
    if let Some(popup) = path_popup {
        *completion = popup;
    } else if let Some(cursor_char) = ctrl_space_caret {
        let cursor_byte = char_to_byte(old_text, cursor_char);
        let site = completion_site_at(doc.language, parser, old_text, cursor_byte);
        *completion = site
            .filter(|site| site.server_only)
            .and_then(|site| markup_popup(doc, lsp, parser, old_text, site.word_start, cursor_byte))
            .or_else(|| {
                if let Some(mut state) = members_on_request(ui, doc, parser, project, lsp, config_properties, old_text, cursor_byte) {
                    state.ask_server(doc, lsp, cursor_byte, CompletionTrigger::Typing);
                    return Some(state);
                }
                let anchor_byte = completion_word_start(site, old_text, cursor_char);
                let mut state = open_word_popup(
                    ui.ctx(), doc, parser, project, lsp, config_properties, old_text, site, anchor_byte, cursor_byte, custom_templates,
                );
                state.ask_server(doc, lsp, cursor_byte, crate::lsp_state::CompletionTrigger::Typing);
                Some(state)
            });
    }
}

/// The members of what the name at `cursor_byte` is behind the `.` of, where
/// there is one. Looked up again once the libraries are open, if they are not.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
fn members_on_request(
    ui: &egui::Ui,
    doc: &Document,
    parser: &mut Option<IncrementalParser>,
    project: Option<&Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    text: &str,
    cursor_byte: usize,
) -> Option<CompletionState> {
    let anchor_byte = behind_the_dot(text, cursor_byte).filter(|anchor| ends_a_receiver(&text[..anchor - 1]))?;
    let language = doc.language?;
    let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
    config_properties.type_library.refresh(language, has_no_server);
    let (library, free_members) = (config_properties.type_library.library(), config_properties.free_members.found());
    let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
    let members = members_behind_the_dot(language, parser.as_mut()?, text, anchor_byte, known);
    if members.is_none() && config_properties.type_library.loading() {
        let awaited = AwaitedMembers { anchor_byte, library: library.as_ref().map(address_of) };
        ui.data_mut(|data| data.insert_temp(awaited_id(&doc.path), awaited));
    }
    Some(CompletionState::open(anchor_byte, members?))
}

/// The keys of the open completion popup.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn press_in_popup(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    lsp: &mut crate::lsp_state::LspState,
    completion: &mut Option<CompletionState>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    opens_parameter_info: &mut bool,
    project: Option<&Project>,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    custom_templates: &UserTemplates,
) {
    // Completion popup lifecycle: while open, Enter/Tab/
    // ArrowUp/ArrowDown/Escape must be consumed here, before `text_area::
    // show_interactive` runs (and before every other Tab-consuming block
    // below it, in particular the live-template interception at
    // `typing.rs`'s `press_tab`) — same "intercept before the widget's own
    // default" shape that block already establishes for Tab specifically,
    // just running earlier so this popup always wins the same keystroke.
    if let Some(state) = completion.as_mut()
        && let Some(cursor_char) = text_area::peek_caret(ui.ctx(), widget_id).map(|c| c.primary)
    {
        let cursor_byte = char_to_byte(old_text, cursor_char);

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
            && state.visible(old_text, cursor_byte).is_empty();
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
                    let visible_len = state.visible(old_text, cursor_byte).len();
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
                        .visible(old_text, cursor_byte)
                        .get(state.selected())
                        .map(|item| (*item).clone());

                    if let Some(item) = selected_item {
                        let anchor_char = byte_to_char(old_text, anchor_byte);
                        let cursor_char = byte_to_char(old_text, cursor_byte);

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
                            .map(|body| expand(old_text, anchor_char..cursor_char, body))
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
                                insert_completion(old_text, anchor_char, cursor_char, &item);
                            match (doc.language, parser.as_ref().and_then(|p| p.tree())) {
                                (Some(language), Some(tree)) => Some(import_completion::apply_with_import(
                                    old_text,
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
                            Some(state.accept(old_text, cursor_byte, &item))
                        };
                        let takes_a_value =
                            item.kind == CompletionKind::Markup && item.written.as_ref().is_some_and(|text| text.ends_with('"'));
                        let asks_again = state.asks_again(&item) || takes_a_value;
                        // Enter on a word typed in full is a new line, unless
                        // the server may still send its import.
                        let changes_nothing = expansion.as_ref().is_some_and(|(text, caret)| *text == *old_text && *caret == cursor_char);
                        let may_import = item.kind != CompletionKind::Keyword && state.unresolved(&item).is_some();
                        // A tag's name alone may be a word of the text: Tab
                        // makes it a tag, and Enter ends the line.
                        let is_a_word = item.kind == CompletionKind::Abbreviation
                            && key == Key::Enter
                            && is_plain_name(&item);
                        let expansion = expansion.filter(|_| !is_a_word);
                        if !is_a_word && (key == Key::Tab || !changes_nothing || asks_again || may_import) {
                            take_event(
                                ui,
                                |e| matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.is_none()),
                            );
                        }

                        if let Some((mut new_text, mut new_cursor_char)) = expansion {
                            let caret_byte = char_to_byte(&new_text, new_cursor_char);
                            let tail = doc.language.and_then(|language| syntax::completion_tail(&new_text, language, caret_byte));
                            if let Some(tail) = tail {
                                new_text.insert_str(caret_byte, tail);
                                new_cursor_char += tail.chars().count();
                            }
                            let asks_again = asks_again || tail.is_some();
                            apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &new_text);
                            *manual_caret = Some(Caret::at(new_cursor_char));
                            *old_text = new_text;
                            // A function accepted: its arguments come next.
                            *opens_parameter_info |= old_text[..char_to_byte(old_text, new_cursor_char)].ends_with('(');
                            // A folder accepted in a path string goes on to
                            // list what is inside it.
                            if item.kind == CompletionKind::Folder {
                                reopened = parser.as_ref().and_then(|p| p.tree()).zip(doc.language).and_then(
                                    |(tree, language)| {
                                        path_completion::popup_at(
                                            language,
                                            tree,
                                            old_text,
                                            char_to_byte(old_text, new_cursor_char),
                                            &doc.path,
                                        )
                                        .flatten()
                                    },
                                );
                            } else if item.kind == CompletionKind::Package {
                                let cursor_byte = char_to_byte(old_text, new_cursor_char);
                                reopened = members_on_request(ui, doc, parser, project, lsp, config_properties, old_text, cursor_byte);
                                if let Some(state) = &mut reopened {
                                    state.ask_server(doc, lsp, cursor_byte, CompletionTrigger::Character("."));
                                }
                            } else if asks_again {
                                // An attribute or a property just inserted:
                                // go on to its values.
                                let cursor_byte = char_to_byte(old_text, new_cursor_char);
                                let word_start = completion_site_at(doc.language, parser, old_text, cursor_byte)
                                    .map_or(cursor_byte, |site| site.word_start);
                                reopened = markup_popup(doc, lsp, parser, old_text, word_start, cursor_byte);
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
}

/// Keeps an open popup with what is typed, or closes it.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn follow_popup(
    ui: &egui::Ui,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    project: Option<&Project>,
    lsp: &mut crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    text_changed_this_frame: bool,
    multi_cursor_active_at_start: bool,
) {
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
        state.poll_gathered();
        state.poll_lsp();
        let cursor_byte = shell_out.caret.map_or(0, |c| char_to_byte(old_text, c.primary));
        follow_names(state, doc, parser, project, lsp, config_properties, old_text, cursor_byte);
        let has_a_use = !state.visible(old_text, cursor_byte).is_empty()
            || (!ends_the_word && state.may_still_fill(old_text, cursor_byte, lsp.completion_server(doc)));
        if !has_a_use {
            let anchor_byte = state.anchor_byte();
            let word = old_text.get(anchor_byte..cursor_byte).filter(|word| state.is_of_a_word() && word.chars().count() >= 2);
            if let Some(word) = word {
                let known = known_elsewhere(doc, lsp, config_properties);
                let missed = MissedWord { anchor_byte, word: word.to_string(), known };
                ui.data_mut(|data| data.insert_temp(missed_id(&doc.path), missed));
            }
            *completion = None;
        } else if !multi_cursor_active_at_start && !doc.read_only {
            state.follow_server(doc, lsp, cursor_byte);
        }
    }
}

/// A word nothing is known to start like: its popup closed, and opening it for
/// each further letter, which gathers all there is, would only close it again.
#[derive(Clone)]
struct MissedWord {
    anchor_byte: usize,
    word: String,
    /// `known_elsewhere` at that time.
    known: KnownElsewhere,
}

fn missed_id(path: &std::path::Path) -> egui::Id {
    egui::Id::new(("missed_word", path))
}

/// What tells what is known besides the file, by the libraries, the project's
/// other files and the server, from what is known later.
type KnownElsewhere = (Option<usize>, usize, crate::lsp_state::CompletionServer);

fn known_elsewhere(
    doc: &Document,
    lsp: &crate::lsp_state::LspState,
    config_properties: &crate::panels::config_properties::ConfigPropertiesState,
) -> KnownElsewhere {
    let library = config_properties.type_library.library();
    let free_members = std::sync::Arc::as_ptr(&config_properties.free_members.found()).addr();
    (library.as_ref().map(address_of), free_members, lsp.completion_server(doc))
}

/// Whether a trigger may open its popup: none is open, or one that only waits
/// for the server, in whose place the new one goes on waiting.
fn is_free(completion: &Option<CompletionState>, text: &str, shell_out: &text_area::ShellOutput) -> bool {
    completion.as_ref().is_none_or(|state| {
        let cursor_byte = shell_out.caret.map_or(0, |c| char_to_byte(text, c.primary));
        state.is_only_waiting(text, cursor_byte)
    })
}

/// Whether what was typed is in an import's path.
pub(super) fn open_for_path(
    ui: &egui::Ui,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
) -> bool {
    // Path completion inside an import's string (`from '../'`): a `/` lists
    // the folder it ends, replacing whatever popup was open; any other
    // character typed there with no popup open lists it again, filtered by
    // the segment being typed. Inside such a string the word and dot
    // triggers below stay quiet: a path is neither.
    let typed = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            Event::Text(s) if s.chars().count() == 1 => s.chars().next().filter(|c| !c.is_whitespace()),
            _ => None,
        })
    });
    if let Some(typed) = typed
        && (typed == '/' || is_free(completion, old_text, shell_out))
        && let Some(cursor_char) = shell_out.caret.map(|c| c.primary)
        && let Some(language) = doc.language
        && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        && let Some(popup) =
            path_completion::popup_at(language, tree, old_text, char_to_byte(old_text, cursor_char), &doc.path)
    {
        if popup.is_some() || typed == '/' {
            *completion = popup;
        }
        return true;
    }
    false
}

/// Tags, attributes and the like, which the server alone completes.
#[expect(clippy::too_many_arguments, reason = "each is the frame's own state, as for `CompletionState::paint`")]
pub(super) fn open_for_server(
    ui: &egui::Ui,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    manual_caret: &Option<Caret>,
    lsp: &mut crate::lsp_state::LspState,
) {
    // A tag, an attribute or its value: the server alone knows what fits, and
    // one character is enough to ask. A `<`, `=`, quote or `/` starts another
    // name, replacing whatever popup was open. With no server running the
    // names every HTML file may have are listed, and where there are none the
    // word trigger below takes over.
    let typed = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            Event::Text(s) if s.chars().count() == 1 => s.chars().next().filter(|c| !c.is_whitespace()),
            _ => None,
        })
    });
    if let Some(typed) = typed
        && (is_free(completion, old_text, shell_out) || matches!(typed, '<' | '=' | '"' | '\'' | '/'))
        // An `=` has got its quotes, with the caret between them.
        && let Some(cursor_byte) =
            manual_caret.as_ref().or(shell_out.caret.as_ref()).map(|c| char_to_byte(old_text, c.primary))
        && let Some(site) = completion_site_at(doc.language, parser, old_text, cursor_byte)
        && site.server_only
        && let Some(popup) = markup_popup(doc, lsp, parser, old_text, site.word_start, cursor_byte)
    {
        *completion = Some(popup);
    }
}

/// The Emmet abbreviation that ends at `cursor_byte`: where it starts, and its
/// row in the popup.
pub(super) fn abbreviation_at(
    doc: &Document,
    parser: &Option<IncrementalParser>,
    text: &str,
    cursor_byte: usize,
    indent: IndentSettings,
) -> Option<(usize, CompletionItem)> {
    let found = syntax::abbreviation(parser.as_ref()?.tree()?, text, doc.language?, cursor_byte)?;
    let line_start = text[..found.start].rfind('\n').map_or(0, |at| at + 1);
    let line = &text[line_start..found.start];
    let line_indent = &line[..line.len() - line.trim_start().len()];
    let written = found.text.replace('\t', &indent.unit()).replace('\n', &format!("\n{line_indent}"));
    let in_a_row: String = found.text.replace(templates::CURSOR_MARKER, "").split_whitespace().collect::<Vec<_>>().join(" ");
    let shortened: String = in_a_row.replace("> <", "><").chars().take(LONGEST_PREVIEW).collect();
    let item = CompletionItem {
        detail: Some(if found.is_plain_name { format!("Tab: {shortened}") } else { shortened }),
        written: Some(written),
        ..CompletionItem::named(text[found.start..cursor_byte].to_string(), CompletionKind::Abbreviation)
    };
    Some((found.start, item))
}

/// Whether the abbreviation `item` is a tag's name and no more.
fn is_plain_name(item: &CompletionItem) -> bool {
    item.label.chars().all(|c| c.is_alphanumeric() || c == '-')
}

/// How much of an abbreviation's markup its row shows, in characters.
const LONGEST_PREVIEW: usize = 48;

/// What was typed as an Emmet abbreviation, after the popups of its words: one
/// with operators takes their place.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn open_for_abbreviation(
    ui: &egui::Ui,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    manual_caret: &Option<Caret>,
    indent: IndentSettings,
) {
    let typed = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if !s.trim().is_empty())));
    let caret = manual_caret.as_ref().or(shell_out.caret.as_ref()).map(|c| char_to_byte(old_text, c.primary));
    let found = caret.filter(|_| typed).and_then(|byte| abbreviation_at(doc, parser, old_text, byte, indent));
    let Some((start, item)) = found else { return };
    let is_word = is_plain_name(&item);
    match completion {
        Some(state) if is_word && state.anchor_byte() == start => state.set_abbreviation(Some(item)),
        // One letter is too little to speak up for; Tab takes it all the same.
        Some(_) if is_word => {}
        None if item.label.chars().count() < 2 => {}
        _ => {
            let mut state = CompletionState::open(start, Vec::new());
            state.set_abbreviation(Some(item));
            *completion = Some(state);
        }
    }
}

/// The second character of a word.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn open_for_word(
    ui: &egui::Ui,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    project: Option<&Project>,
    lsp: &mut crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    custom_templates: &UserTemplates,
) {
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
    if is_free(completion, old_text, shell_out) {
        let typed_identifier_char = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, Event::Text(s) if s.chars().count() == 1
                    && s.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_'))
            })
        });

        if typed_identifier_char && let Some(cursor_char) = shell_out.caret.map(|c| c.primary) {
            let cursor_byte = char_to_byte(old_text, cursor_char);
            let site = completion_site_at(doc.language, parser, old_text, cursor_byte);
            let anchor_byte = completion_word_start(site, old_text, cursor_char);
            let current_run = &old_text[anchor_byte..cursor_byte];
            let missed = missed_id(&doc.path);
            if current_run.chars().count() < 2 {
                ui.data_mut(|data| data.remove::<MissedWord>(missed));
            }
            // What nothing fits, nothing fits either with more typed after it.
            let known = known_elsewhere(doc, lsp, config_properties);
            let is_missed = ui.data(|data| data.get_temp::<MissedWord>(missed)).is_some_and(|missed| {
                missed.anchor_byte == anchor_byte && missed.known == known && current_run.starts_with(&missed.word)
            });
            if current_run.chars().count() >= 2 && !is_missed {
                let mut state = open_word_popup(
                    ui.ctx(), doc, parser, project, lsp, config_properties, old_text, site, anchor_byte, cursor_byte, custom_templates,
                );
                // The server knows what the buffer does not: types and
                // members from other files and libraries, each with the
                // `import` it needs. Without one, `open_word_popup` finds
                // the types.
                state.ask_server(doc, lsp, cursor_byte, crate::lsp_state::CompletionTrigger::Typing);
                *completion = Some(state);
            }
        }
    }
}

/// The keys of a configuration file.
pub(super) fn open_for_config_key(
    ui: &egui::Ui,
    doc: &Document,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    project: Option<&Project>,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
) {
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
    if completion.is_none()
        && let Some(cursor_char) = shell_out.caret.map(|c| c.primary)
    {
        let typed_key_char = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, Event::Text(s) if s.chars().count() == 1
                    && s.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-'))
            })
        });

        if typed_key_char {
            let cursor_byte = char_to_byte(old_text, cursor_char);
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
                        let segment_range = config_completion::key_segment_before_cursor(old_text, cursor_char);
                        if segment_range.len() >= 2 {
                            let anchor_byte = char_to_byte(old_text, segment_range.start);
                            let current_line = old_text[..line_start_byte].matches('\n').count();
                            let indent = line_before_cursor.len() - line_before_cursor.trim_start().len();
                            let ancestor =
                                config_completion::yaml_ancestor_path(old_text, current_line, indent);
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
}

/// The `.` whose members were not known because the libraries were still being
/// opened, as they are from a file's first edit on.
#[derive(Clone, Copy)]
struct AwaitedMembers {
    /// Behind the `.`.
    anchor_byte: usize,
    /// The library they were looked up in, by its address.
    library: Option<usize>,
}

fn awaited_id(path: &std::path::Path) -> egui::Id {
    egui::Id::new(("awaited_members", path))
}

/// Where the name at `cursor_byte` begins, if that is behind a `.`. A slow frame
/// takes in what was typed after the `.` with it.
fn behind_the_dot(text: &str, cursor_byte: usize) -> Option<usize> {
    let before = text[..cursor_byte].trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
    before.ends_with('.').then_some(before.len())
}

/// The end of a `.` typed before the libraries were open, once there is another
/// one to look in. Forgotten when the caret is no longer at the name after it.
fn awaited_members(
    ui: &egui::Ui,
    doc: &Document,
    old_text: &str,
    cursor_byte: usize,
    type_library: &crate::type_library::TypeLibraryState,
) -> Option<usize> {
    let id = awaited_id(&doc.path);
    let awaited = ui.data(|data| data.get_temp::<AwaitedMembers>(id))?;
    let anchor_byte = awaited.anchor_byte;
    let is_at_name = old_text.get(anchor_byte..cursor_byte).is_some_and(|name| name.chars().all(|c| c.is_alphanumeric() || c == '_'))
        && old_text[..anchor_byte].ends_with('.');
    if !is_at_name || !type_library.loading() {
        ui.data_mut(|data| data.remove::<AwaitedMembers>(id));
    }
    (is_at_name && awaited.library != type_library.library().as_ref().map(address_of)).then_some(anchor_byte)
}

/// A dot after something that has members.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn open_for_members(
    ui: &egui::Ui,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    project: Option<&Project>,
    lsp: &mut crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
) {
    // Dot-completion's own trigger: typing `.` right after something with
    // members (`ends_a_receiver`) opens the popup anchored at the cursor
    // (right after the dot — nothing typed yet, so every resolved member
    // shows unfiltered), same "checked after this frame's edit lands"
    // timing as the word-completion trigger just above (`parser`'s tree is
    // already reparsed to include the just-typed `.` by this point,
    // `apply_edit` having run synchronously earlier this frame). Resolving
    // the receiver's type and failing to find an in-project source file
    // for it (`members_behind_the_dot` returning `None`) no longer ends
    // the story on its own (`PLAN.md` Track 20 Phase 5): a real language
    // server has no such limitation (a JDK/stdlib-typed receiver like
    // `array.`/`list.` resolves for it fine), so the popup still opens as
    // long as *either* source has something, and an LSP-only response gets
    // merged in asynchronously once it lands (`CompletionState::poll_lsp`,
    // above). Only when neither source is available at all (LSP off/not
    // `Ready`, non-Java/Kotlin, *and* no local candidates) does the popup
    // stay closed, same "degrade gracefully" fallback to word-completion's
    // own trigger above already documents.
    let typed_dot = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == ".")));
    // Nothing to do in most frames, so not even the caret's byte is looked for.
    if !typed_dot && ui.data(|data| data.get_temp::<AwaitedMembers>(awaited_id(&doc.path))).is_none() {
        return;
    }
    let Some(cursor_byte) = shell_out.caret.map(|c| char_to_byte(old_text, c.primary)) else { return };
    let awaited = awaited_members(ui, doc, old_text, cursor_byte, &config_properties.type_library);
    let anchor_byte = awaited.or_else(|| if typed_dot { behind_the_dot(old_text, cursor_byte) } else { None });
    // The words of the file may be listed for that name already.
    let lists_words = |state: &CompletionState| state.is_of_a_word() && Some(state.anchor_byte()) == anchor_byte;
    if completion.as_ref().is_none_or(lists_words)
        && let Some(anchor_byte) = anchor_byte
        // Where the server alone completes, a `.` is part of the name.
        && completion_site_at(doc.language, parser, old_text, anchor_byte)
            .is_none_or(|site| !site.server_only)
        && let Some(language) = doc.language
        && let Some(parser) = parser.as_mut()
    {
        let receiver_end = anchor_byte.saturating_sub(1);
        if ends_a_receiver(&old_text[..receiver_end]) {
            let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
            config_properties.type_library.refresh(language, has_no_server);
            let library = config_properties.type_library.library();
            let free_members = config_properties.free_members.found();
            let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
            let local_candidates = members_behind_the_dot(language, parser, old_text, anchor_byte, known);
            let has_local_candidates = local_candidates.is_some();
            let awaited_id = awaited_id(&doc.path);
            if has_local_candidates {
                ui.data_mut(|data| data.remove::<AwaitedMembers>(awaited_id));
            } else if config_properties.type_library.loading() {
                let awaited = AwaitedMembers { anchor_byte, library: library.as_ref().map(address_of) };
                ui.data_mut(|data| data.insert_temp(awaited_id, awaited));
            }
            if (awaited.is_some() || completion.is_some()) && !has_local_candidates {
                return;
            }
            let mut state = CompletionState::open(anchor_byte, local_candidates.unwrap_or_default());
            let is_at_dot = cursor_byte == anchor_byte;
            let trigger = if is_at_dot { CompletionTrigger::Character(".") } else { CompletionTrigger::Typing };
            state.ask_server(doc, lsp, cursor_byte, trigger);
            // A server still starting is waited for.
            if has_local_candidates || state.may_still_fill(old_text, anchor_byte, lsp.completion_server(doc)) {
                *completion = Some(state);
            }
        }
    }
}

/// An `@`.
pub(super) fn open_for_annotation(
    ui: &egui::Ui,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    lsp: &crate::lsp_state::LspState,
) {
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
    if completion.is_none() {
        let typed_at = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == "@")));
        if typed_at
            && let Some(cursor_char) = shell_out.caret.map(|c| c.primary)
            && let Some(language) = doc.language
            && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        {
            let anchor_byte = char_to_byte(old_text, cursor_char);
            let at_byte = anchor_byte.saturating_sub(1);
            if !import_completion::in_comment_or_string(old_text, tree, language, at_byte) {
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
}

/// The import of an annotation typed to its end.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn import_typed_annotation(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    old_text: &mut String,
    manual_caret: &mut Option<Caret>,
    completion: &mut Option<CompletionState>,
    shell_out: &text_area::ShellOutput,
) {
    // An annotation typed to its end, then `(`, a space or a new line, gets
    // the import it would have got from the popup. An edit of its own, so one
    // undo takes back only the import.
    let after_annotation = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            Event::Text(s) if s == "(" => Some('('),
            Event::Text(s) if s == " " => Some(' '),
            Event::Key { key: Key::Enter, pressed: true, .. } => Some('\n'),
            _ => None,
        })
    });
    if let Some(typed) = after_annotation
        // A new line may have been indented, which moved the caret on.
        && let indented = manual_caret.as_ref().filter(|_| typed == '\n')
        && let Some(cursor_char) = indented.or(shell_out.caret.as_ref()).map(|c| c.primary)
        && let Some(language) = doc.language
        && let Some(tree) = parser.as_ref().and_then(|p| p.tree())
        && let Some(name_end) = old_text[..char_to_byte(old_text, cursor_char)].rfind(typed)
        && let Some(edit) =
            import_completion::import_of_typed_annotation(old_text, tree, language, &doc.path, name_end)
    {
        let mut imported = old_text.clone();
        imported.insert_str(edit.byte, &edit.text);
        apply_edit(ui.ctx(), widget_id, doc, parser, old_text, &imported);
        *manual_caret = Some(Caret::at(cursor_char + edit.text.chars().count()));
        *old_text = imported;
        *completion = None;
    }
}
