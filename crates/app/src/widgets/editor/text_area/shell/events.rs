//! Turns keyboard and IME events into edits and caret moves.

use egui::{Event, Key};

use super::state::ShellState;
use crate::keymap::{self, Action};
use crate::widgets::editor::text_area::history::{EditKind, Snapshot};
use crate::widgets::editor::text_area::input::{
    Caret, LineIndex, backspace, block_backspace, block_delete_forward, block_paste, block_selection_text, column_of,
    delete_forward, move_document_end, move_document_start, move_down, move_end, move_home, move_left, move_right,
    move_page, move_up, move_word_left, move_word_right, replace_block_selection, replace_selection, select_word,
};
use crate::shortcut::is_by_word;

/// Runs every event in this frame's queue against `text`/`state.caret` in
/// order (a fast typist can deliver more than one `Event::Text` in a single
/// frame), returning the final text if anything changed. Mirrors
/// `egui::TextEdit`'s own `events()` loop in shape, re-expressed over the
/// `input.rs` pure functions instead of a private `CCursorRange`. `index`
/// must reflect `text` on entry (the caller's own `LineIndex::build(text)`);
/// every branch below that reassigns `current` also rebuilds `*index` in the
/// same statement, so it's left reflecting `current`'s final value on return
/// — the caller reuses it as-is afterward rather than rebuilding again.
/// `page_lines` is how many lines Page Up and Page Down move by, past those in
/// `hidden`.
pub(super) fn process_events(
    ui: &egui::Ui,
    text: &str,
    index: &mut LineIndex,
    state: &mut ShellState,
    read_only: bool,
    hidden: &[std::ops::Range<usize>],
    page_lines: usize,
) -> Option<String> {
    let mut current = text.to_string();
    let mut changed = false;
    let events = ui.input(|i| i.events.clone());

    for event in &events {
        let action = keymap::action_of(event);
        match event {
            // Another command's key, which only it answers.
            Event::Key { .. } if action.is_some_and(|action| !action.is_the_text_areas()) => {}
            Event::Key {
                key: Key::ArrowLeft,
                pressed: true,
                modifiers,
                ..
            } => {
                state.caret = if is_by_word(*modifiers) {
                    move_word_left(&current, index, state.caret, modifiers.shift)
                } else {
                    move_left(state.caret, modifiers.shift)
                };
                state.preferred_col = Some(column_of(index, state.caret.primary));
                state.history.break_run();
            }
            Event::Key {
                key: Key::ArrowRight,
                pressed: true,
                modifiers,
                ..
            } => {
                state.caret = if is_by_word(*modifiers) {
                    move_word_right(&current, index, state.caret, modifiers.shift)
                } else {
                    move_right(index, state.caret, modifiers.shift)
                };
                state.preferred_col = Some(column_of(index, state.caret.primary));
                state.history.break_run();
            }
            Event::Key {
                key: Key::ArrowUp,
                pressed: true,
                modifiers,
                ..
            } => {
                let col = state.preferred_col.unwrap_or_else(|| column_of(index, state.caret.primary));
                let (caret, col) = move_up(index, state.caret, modifiers.shift, col);
                state.caret = caret;
                state.preferred_col = Some(col);
                state.history.break_run();
            }
            Event::Key {
                key: Key::ArrowDown,
                pressed: true,
                modifiers,
                ..
            } => {
                let col = state.preferred_col.unwrap_or_else(|| column_of(index, state.caret.primary));
                let (caret, col) = move_down(index, state.caret, modifiers.shift, col);
                state.caret = caret;
                state.preferred_col = Some(col);
                state.history.break_run();
            }
            Event::Key {
                key: key @ (Key::PageUp | Key::PageDown),
                pressed: true,
                modifiers,
                ..
            } => {
                let col = state.preferred_col.unwrap_or_else(|| column_of(index, state.caret.primary));
                let down = *key == Key::PageDown;
                state.caret = move_page(index, state.caret, modifiers.shift, col, hidden, page_lines, down);
                state.preferred_col = Some(col);
                state.history.break_run();
            }
            Event::Key {
                key: Key::Home,
                pressed: true,
                modifiers,
                ..
            } => {
                // Ctrl+Home: the very start of the document, not just this
                // line's start — `widget.rs`'s own "smart home" pre-apply
                // interception (which owns plain/Shift+Home) deliberately
                // skips itself while `modifiers.command` is held, so this is
                // the only place that ever sees a Ctrl+Home event.
                state.caret = if modifiers.command {
                    move_document_start(state.caret, modifiers.shift)
                } else {
                    move_home(index, state.caret, modifiers.shift)
                };
                state.preferred_col = Some(column_of(index, state.caret.primary));
                state.history.break_run();
            }
            Event::Key {
                key: Key::End,
                pressed: true,
                modifiers,
                ..
            } => {
                // Ctrl+End: the very end of the document — plain End has no
                // separate pre-apply interception layered on top the way
                // Home does, so this arm alone covers both cases.
                state.caret = if modifiers.command {
                    move_document_end(index, state.caret, modifiers.shift)
                } else {
                    move_end(index, state.caret, modifiers.shift)
                };
                state.preferred_col = Some(column_of(index, state.caret.primary));
                state.history.break_run();
            }
            _ if action == Some(Action::SelectAll) => {
                state.caret = Caret {
                    primary: index.char_len(),
                    anchor: 0,
                };
                state.history.break_run();
            }

            _ if action == Some(Action::Undo) && !read_only => {
                if let Some(restored) = state.history.undo(Snapshot {
                    text: current.clone(),
                    caret: state.caret,
                }) {
                    current = restored.text;
                    *index = LineIndex::build(&current);
                    state.caret = restored.caret;
                    changed = true;
                }
            }
            _ if action == Some(Action::Redo) && !read_only => {
                if let Some(restored) = state.history.redo(Snapshot {
                    text: current.clone(),
                    caret: state.caret,
                }) {
                    current = restored.text;
                    *index = LineIndex::build(&current);
                    state.caret = restored.caret;
                    changed = true;
                }
            }

            // Copy changes nothing, so it stays live in a read-only document
            // along with navigation and selection.
            _ if read_only && !matches!(event, Event::Copy) => {}

            // PLAN.md Track 7 Phase 2: while a block selection is active,
            // Text/Backspace/Delete apply column-scoped across every row it
            // spans instead of the ordinary single-`Caret` path below —
            // checked first (and never falls through) so these three event
            // kinds never also move `state.caret`, matching Phase 1's own
            // "block selection is its own mode" framing. Every other event
            // (arrows, Enter, Tab, Cut/Paste, …) is deliberately left
            // untouched here — out of this phase's scope — and keeps
            // acting on `state.caret` exactly as it already did.
            Event::Text(insert)
                if state.block_selection.is_some() && !insert.is_empty() && insert != "\n" && insert != "\r" =>
            {
                let block = state.block_selection.expect("guarded by is_some() above");
                state.history.checkpoint(
                    Snapshot {
                        text: current.clone(),
                        caret: state.caret,
                    },
                    EditKind::Typing,
                );
                let (out, new_block) = replace_block_selection(&current, index, block, insert);
                current = out;
                *index = LineIndex::build(&current);
                state.block_selection = Some(new_block);
                changed = true;
            }
            Event::Key {
                key: Key::Backspace,
                pressed: true,
                ..
            } if state.block_selection.is_some() => {
                let block = state.block_selection.expect("guarded by is_some() above");
                // Checkpointed only when something is deleted: a no-op
                // Backspace/Delete (start/end of text) would otherwise push
                // a snapshot identical to the current text, and the next
                // Ctrl+Z would appear to do nothing.
                if let Some((out, new_block)) = block_backspace(&current, index, block) {
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Deleting,
                    );
                    current = out;
                    *index = LineIndex::build(&current);
                    state.block_selection = Some(new_block);
                    changed = true;
                }
            }
            Event::Key {
                key: Key::Delete,
                pressed: true,
                ..
            } if state.block_selection.is_some() => {
                let block = state.block_selection.expect("guarded by is_some() above");
                // Same no-op rule as Backspace above.
                if let Some((out, new_block)) = block_delete_forward(&current, index, block) {
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Deleting,
                    );
                    current = out;
                    *index = LineIndex::build(&current);
                    state.block_selection = Some(new_block);
                    changed = true;
                }
            }
            // PLAN.md Track 7 Phase 3: Copy/Cut/Paste while a block
            // selection is active are block-scoped too, same "checked
            // first, never falls through" placement as the Text/Backspace/
            // Delete arms above — a collapsed (zero-width) block Copy/Cut
            // is a no-op, mirroring the ordinary-caret Copy/Cut arms'
            // `!is_collapsed()` guard below.
            Event::Copy if state.block_selection.is_some() => {
                let block = state.block_selection.expect("guarded by is_some() above");
                if !block.cols().is_empty() {
                    ui.ctx().copy_text(block_selection_text(&current, index, block));
                }
            }
            Event::Cut if state.block_selection.is_some() => {
                let block = state.block_selection.expect("guarded by is_some() above");
                if !block.cols().is_empty() {
                    ui.ctx().copy_text(block_selection_text(&current, index, block));
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Other,
                    );
                    let (out, new_block) = replace_block_selection(&current, index, block, "");
                    current = out;
                    *index = LineIndex::build(&current);
                    state.block_selection = Some(new_block);
                    changed = true;
                }
            }
            Event::Paste(pasted) if state.block_selection.is_some() && !pasted.is_empty() => {
                let block = state.block_selection.expect("guarded by is_some() above");
                state.history.checkpoint(
                    Snapshot {
                        text: current.clone(),
                        caret: state.caret,
                    },
                    EditKind::Other,
                );
                let (out, new_block) = block_paste(&current, index, block, pasted);
                current = out;
                *index = LineIndex::build(&current);
                state.block_selection = Some(new_block);
                changed = true;
            }

            Event::Text(insert) => {
                if !insert.is_empty() && insert != "\n" && insert != "\r" {
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Typing,
                    );
                    let (out, caret) = replace_selection(&current, index, state.caret, insert);
                    current = out;
                    *index = LineIndex::build(&current);
                    state.caret = caret;
                    state.preferred_col = Some(column_of(index, caret.primary));
                    changed = true;
                }
            }
            Event::Key {
                key: Key::Backspace,
                pressed: true,
                modifiers,
                ..
            } => {
                // Checkpointed only when something is deleted: a no-op
                // Backspace/Delete (start/end of text) would otherwise push
                // a snapshot identical to the current text, and the next
                // Ctrl+Z would appear to do nothing.
                let deleted = if is_by_word(*modifiers) {
                    select_word(&current, index, state.caret, true)
                } else {
                    state.caret
                };
                if let Some((out, caret)) = backspace(&current, index, deleted) {
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Deleting,
                    );
                    current = out;
                    *index = LineIndex::build(&current);
                    state.caret = caret;
                    state.preferred_col = Some(column_of(index, caret.primary));
                    changed = true;
                }
            }
            Event::Key {
                key: Key::Delete,
                pressed: true,
                modifiers,
                ..
            } => {
                // Same no-op rule as Backspace above.
                let deleted = if is_by_word(*modifiers) {
                    select_word(&current, index, state.caret, false)
                } else {
                    state.caret
                };
                if let Some((out, caret)) = delete_forward(&current, index, deleted) {
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Deleting,
                    );
                    current = out;
                    *index = LineIndex::build(&current);
                    state.caret = caret;
                    state.preferred_col = Some(column_of(index, caret.primary));
                    changed = true;
                }
            }
            Event::Key {
                key: Key::Enter,
                pressed: true,
                ..
            } => {
                state.history.checkpoint(
                    Snapshot {
                        text: current.clone(),
                        caret: state.caret,
                    },
                    EditKind::Other,
                );
                let (out, caret) = replace_selection(&current, index, state.caret, "\n");
                current = out;
                *index = LineIndex::build(&current);
                state.caret = caret;
                state.preferred_col = Some(0);
                changed = true;
            }
            Event::Key {
                key: Key::Tab,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.shift && !modifiers.command && !modifiers.alt => {
                state.history.checkpoint(
                    Snapshot {
                        text: current.clone(),
                        caret: state.caret,
                    },
                    EditKind::Other,
                );
                let (out, caret) = replace_selection(&current, index, state.caret, "\t");
                current = out;
                *index = LineIndex::build(&current);
                state.caret = caret;
                state.preferred_col = Some(column_of(index, caret.primary));
                changed = true;
            }

            Event::Copy => {
                if !state.caret.is_collapsed() {
                    let selected: String = current
                        .chars()
                        .skip(state.caret.range().start)
                        .take(state.caret.range().len())
                        .collect();
                    ui.ctx().copy_text(selected);
                }
            }
            Event::Cut => {
                if !state.caret.is_collapsed() {
                    let selected: String = current
                        .chars()
                        .skip(state.caret.range().start)
                        .take(state.caret.range().len())
                        .collect();
                    ui.ctx().copy_text(selected);
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Other,
                    );
                    let (out, caret) = replace_selection(&current, index, state.caret, "");
                    current = out;
                    *index = LineIndex::build(&current);
                    state.caret = caret;
                    state.preferred_col = Some(column_of(index, caret.primary));
                    changed = true;
                }
            }
            Event::Paste(pasted) => {
                if !pasted.is_empty() {
                    state.history.checkpoint(
                        Snapshot {
                            text: current.clone(),
                            caret: state.caret,
                        },
                        EditKind::Other,
                    );
                    let (out, caret) = replace_selection(&current, index, state.caret, pasted);
                    current = out;
                    *index = LineIndex::build(&current);
                    state.caret = caret;
                    state.preferred_col = Some(column_of(index, caret.primary));
                    changed = true;
                }
            }

            Event::Ime(ime_event) => {
                changed |= apply_ime_event(ime_event, &mut current, index, state);
            }

            _ => {}
        }
    }

    changed.then_some(current)
}

/// Whether `event` is Page Up or Page Down for the text, and no command's.
pub(super) fn is_page_key(event: &Event) -> bool {
    matches!(event, Event::Key { key: Key::PageUp | Key::PageDown, pressed: true, .. })
        && keymap::action_of(event).is_none()
}

/// Applies one IME composition event (PLAN 2f): `Preedit` replaces whatever
/// the previous `Preedit` inserted with the new candidate text and leaves it
/// selected (so it visually reads as "still being composed"); `Commit`
/// replaces it with the final, real text and ends composition. Mirrors
/// `egui::TextEdit`'s `events()` handling of `ImeEvent`, minus the
/// deprecated `Enabled`/`Disabled` variants egui itself no longer emits.
fn apply_ime_event(
    event: &egui::ImeEvent,
    current: &mut String,
    index: &mut LineIndex,
    state: &mut ShellState,
) -> bool {
    use egui::ImeEvent;

    let clear_preedit = |current: &mut String, index: &mut LineIndex, state: &mut ShellState| -> usize {
        if let Some(range) = state.ime_range.take() {
            let caret = Caret {
                primary: range.end,
                anchor: range.start,
            };
            let (out, caret) = replace_selection(current, index, caret, "");
            *current = out;
            *index = LineIndex::build(current);
            caret.primary
        } else {
            state.caret.range().start
        }
    };

    match event {
        #[expect(deprecated)]
        ImeEvent::Enabled | ImeEvent::Disabled => false,
        ImeEvent::Preedit { text: preedit, .. } => {
            if preedit.is_empty() && state.ime_range.is_none() {
                return false;
            }
            let start = clear_preedit(current, index, state);
            let caret_at_start = Caret::at(start);
            let (out, caret) = replace_selection(current, index, caret_at_start, preedit);
            *current = out;
            *index = LineIndex::build(current);
            state.ime_range = Some(start..caret.primary);
            state.caret = Caret {
                primary: caret.primary,
                anchor: start,
            };
            true
        }
        ImeEvent::Commit(commit) => {
            let start = clear_preedit(current, index, state);
            if commit.is_empty() {
                state.caret = Caret::at(start);
                return true;
            }
            let (out, caret) = replace_selection(current, index, Caret::at(start), commit);
            *current = out;
            *index = LineIndex::build(current);
            state.caret = caret;
            state.preferred_col = Some(column_of(index, caret.primary));
            true
        }
    }
}
