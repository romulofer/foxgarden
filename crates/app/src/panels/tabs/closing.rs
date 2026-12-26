//! Closes tabs, asking about unsaved work, and opens the last one again.

use std::path::PathBuf;

use fg_core::EditorState;
use fg_i18n::{msg, t};
use syntax::IncrementalParser;

use super::open_parser_for;
use super::saving::save_tab;
use crate::widgets::modal::show_modal;

/// Closes `index`, prompting first if it's dirty. Shared by each tab's
/// close button and the menu bar's File > Close Tab.
///
/// A dirty tab joins `pending_close`, a *queue* rather than a single slot,
/// because "Close Others" can hit several unsaved files at once and each
/// one still deserves its own save/discard decision — asked one at a time,
/// in tab order. Queued by path, not index: closing the tabs ahead of it
/// renumbers everything after, and a stale index would confirm-and-close
/// the wrong file.
pub fn request_close_tab(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    pending_close: &mut Vec<PathBuf>,
    index: usize,
) {
    if state.open_tabs[index].is_dirty() {
        let path = state.open_tabs[index].path().to_path_buf();
        if !pending_close.contains(&path) {
            pending_close.push(path);
        }
    } else {
        state.close_tab(index);
        parsers.remove(index);
    }
}

/// Closes every tab except `keep`, and every tab after it — the tab bar's
/// own "Close Others"/"Close to the Right". Both walk backwards so each
/// close can't renumber a tab this loop hasn't reached yet.
pub(super) fn close_all_except(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    pending_close: &mut Vec<PathBuf>,
    keep: usize,
) {
    let keep_path = state.open_tabs[keep].path().to_path_buf();
    for index in (0..state.open_tabs.len()).rev() {
        if state.open_tabs[index].path() != keep_path && !state.has_own_window(index) {
            request_close_tab(state, parsers, pending_close, index);
        }
    }
}

pub(super) fn close_all_after(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    pending_close: &mut Vec<PathBuf>,
    after: usize,
) {
    for index in ((after + 1)..state.open_tabs.len()).rev() {
        if !state.has_own_window(index) {
            request_close_tab(state, parsers, pending_close, index);
        }
    }
}

/// Closes the tabs of the project that was open before this one. An unsaved
/// one is asked about, and stays if the answer is Cancel.
pub fn close_tabs_of_other_projects(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    pending_close: &mut Vec<PathBuf>,
) {
    for index in (0..state.open_tabs.len()).rev() {
        if state.is_tab_of_another_project(index) {
            request_close_tab(state, parsers, pending_close, index);
        }
    }
}

/// Restores the most recently closed tab (`Ctrl+Shift+T`), giving it a
/// fresh parser if it wasn't already open elsewhere — mirrors how a newly
/// opened file gets its parser in `app.rs`. A no-op if there's nothing left
/// to reopen, or if that tab is already open (in which case `EditorState`
/// just focuses it, so `parsers` needs no change).
pub fn reopen_last_closed_tab(state: &mut EditorState, parsers: &mut Vec<Option<IncrementalParser>>) {
    let Some(index) = state.reopen_last_closed_tab() else {
        return;
    };
    if index == parsers.len() {
        let parser = open_parser_for(&mut state.open_tabs[index]);
        parsers.push(parser);
    }
}

pub(super) fn show_close_confirm(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    pending_close: &mut Vec<PathBuf>,
    parsers: &mut Vec<Option<IncrementalParser>>,
    last_error: &mut Option<String>,
    save_options: &fg_core::SaveOptions,
) {
    // The queue front is whichever unsaved tab is being asked about right
    // now; anything in it whose tab is gone (closed by another path, or
    // reloaded clean) is dropped rather than asked about.
    let index = loop {
        let Some(path) = pending_close.first() else {
            return;
        };
        match state.find_tab(path) {
            Some(index) if state.open_tabs[index].is_dirty() => break index,
            _ => {
                pending_close.remove(0);
            }
        }
    };

    let name = state.open_tabs[index]
        .path()
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let remaining = pending_close.len();

    let outcome = show_modal(ui, "close_confirm", Some(index), |ui, &index| {
        ui.label(msg::save_changes_before_closing(&name));
        ui.horizontal(|ui| {
            // A save that failed (read-only file, full disk, deleted
            // directory) has already been reported and leaves the tab
            // dirty; closing it anyway would throw the edits away. It stays
            // open and at the front of the queue, so the question is asked
            // again and Discard/Cancel remain the user's call.
            if ui.button(t().common.save).clicked() {
                save_tab(ui.ctx(), state, parsers, index, last_error, save_options);
                if !state.open_tabs[index].is_dirty() {
                    state.close_tab(index);
                    parsers.remove(index);
                    pending_close.remove(0);
                }
            }
            // Only worth offering when this isn't the last one being asked
            // about: a batch close ("Close Others" over several unsaved
            // files) otherwise means answering the same question once per
            // file.
            if remaining > 1 && ui.button(t().tabs.save_all).clicked() {
                for path in std::mem::take(pending_close) {
                    if let Some(index) = state.find_tab(&path) {
                        save_tab(ui.ctx(), state, parsers, index, last_error, save_options);
                        if state.open_tabs[index].is_dirty() {
                            pending_close.push(path);
                        } else {
                            state.close_tab(index);
                            parsers.remove(index);
                        }
                    }
                }
            }
            if ui.button(t().tabs.discard).clicked() {
                // Or its draft would be offered back the next time its
                // project is opened.
                let doc = &state.open_tabs[index];
                if let Some(root) = &doc.project_root {
                    let _ = fg_core::discard_draft(root, doc.path());
                }
                state.close_tab(index);
                parsers.remove(index);
                pending_close.remove(0);
            }
            if ui.button(t().common.cancel).clicked() {
                // Cancel abandons the whole batch, not just this one file:
                // answering "cancel" to "close these 7 tabs?" and then
                // being asked about the other six is not what anyone means.
                pending_close.clear();
            }
        });
    });
    // Escape means "stop asking," the same as Cancel.
    if let Some((_, true)) = outcome {
        pending_close.clear();
    }
}
