mod closing;
mod saving;
mod windows;

use fg_i18n::t;
use std::path::PathBuf;

use fg_core::{Document, EditorState};
use ropey::Rope;
use syntax::IncrementalParser;

use crate::goto_definition::GotoDefinitionState;
use crate::keymap;
use crate::panels::command_palette::Command;
use crate::panels::file_history::{self, FileHistoryState};
use crate::style::fonts::EditorFont;
use crate::style::icons;
use crate::style::indent::IndentSettings;
use crate::style::view::ViewSettings;
use crate::widgets::editor::{
    self, AccessorKind, CompletionState, GenerateAccessorsDialog, GenerateMethodDialog, GenerateMethodKind, HoverState, ParameterInfoState,
    OverrideMethodDialog, PeekState, UserTemplates,
};

use closing::{close_all_after, close_all_except, show_close_confirm};
pub use closing::{close_tabs_of_other_projects, reopen_last_closed_tab, request_close_tab};
pub(crate) use saving::{format_saved, save_document};
pub use saving::{save_active_tab, save_all_dirty_tabs, save_all_tabs};
pub use windows::{EditorWindows, toggle_window};
use windows::pressed_in;

/// Fully reparses `doc`'s *current* buffer contents against `parser` and
/// refreshes its diagnostics from the result. Only for a brand-new parser
/// with no previous tree to diff against — there's no `InputEdit` to
/// describe "the buffer changed from nothing," so this has to reparse from
/// scratch. Once a parser already has a tree, prefer the incremental
/// `syntax::diff_edit` + `parser.reparse` path instead (see `save_tab`) —
/// even for a change that didn't originate as a normal editor keystroke, a
/// before/after text diff is still cheaper than discarding the whole tree.
fn reparse_from_scratch(doc: &mut Document, parser: &mut IncrementalParser) {
    let source = doc.buffer.to_string();
    parser.parse(&source);
    doc.diagnostics = syntax::errors_to_mark(parser.tree().expect("just parsed"), &source, parser.language());
}

/// Builds a fresh parser for `doc` and populates its initial diagnostics, so
/// a file with a pre-existing syntax error shows its squiggle immediately on
/// open rather than only after the first edit. `None` if `doc` has no
/// recognized language — such files still open and edit fine, they just get
/// no parser (no highlighting, no diagnostics). Shared by every path that
/// adds or retags a tab: opening a file, reopening a closed one, and a
/// rename that changes (or clears) a file's language.
pub(crate) fn open_parser_for(doc: &mut Document) -> Option<IncrementalParser> {
    let Some(language) = doc.language else {
        doc.diagnostics.clear();
        return None;
    };
    // A registered language this build has no grammar for lands here and
    // is treated exactly like a file with no language at all: it opens and
    // edits, with no tree and so no diagnostics.
    let Some(mut parser) = IncrementalParser::new(language) else {
        doc.diagnostics.clear();
        return None;
    };
    reparse_from_scratch(doc, &mut parser);
    Some(parser)
}

/// Renders the tab bar and the active document's editor. `parsers` is kept
/// index-aligned with `state.open_tabs`; every close here removes the
/// matching parser in the same step.
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is independently threaded per-frame state (editor settings, dialog/request state, error/input plumbing) passed straight through to widgets::editor::show, not a bundle waiting to be a struct — same shape and reasoning as that function's own allowance"
)]
pub fn show(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    pending_close: &mut Vec<PathBuf>,
    parsers: &mut Vec<Option<IncrementalParser>>,
    editor_font: EditorFont,
    font_size: f32,
    indent_settings: IndentSettings,
    view_settings: ViewSettings,
    generate_request: Option<AccessorKind>,
    generate_dialog: &mut Option<GenerateAccessorsDialog>,
    generate_method_request: Option<GenerateMethodKind>,
    generate_method_dialog: &mut Option<GenerateMethodDialog>,
    override_method_request: bool,
    override_method_dialog: &mut Option<OverrideMethodDialog>,
    completion: &mut Option<CompletionState>,
    hover: &mut HoverState,
    parameter_info: &mut ParameterInfoState,
    goto_definition: &mut GotoDefinitionState,
    peek: &mut PeekState,
    requests: crate::widgets::editor::EditorRequests,
    last_error: &mut Option<String>,
    pending_editor_input: &mut Vec<egui::Event>,
    cached_clipboard_text: &mut Option<String>,
    jump_to_char: Option<usize>,
    custom_templates: &UserTemplates,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    lsp: &mut crate::lsp_state::LspState,
    find_references: &mut crate::widgets::editor::FindReferencesState,
    rename_box: &mut crate::widgets::editor::RenameBox,
    code_action_gutter: &mut crate::widgets::editor::CodeActionGutter,
    debug_state: &crate::debug_state::DebugState,
    file_history: &mut FileHistoryState,
    dark_mode: bool,
    save_options: &fg_core::SaveOptions,
    // `side_panel_reveal` is set to the path a tab's "Reveal in Tree"
    // names, for the caller to hand to the side panel (which owns tree
    // expansion and selection).
    side_panel_reveal: &mut Option<PathBuf>,
    // The welcome screen's own buttons, when it's the thing being shown
    // (no file open); left untouched otherwise.
    welcome: &mut crate::panels::welcome::WelcomeOutcome,
    // Set to the entry point whose run-gutter ▶ was clicked this frame, for
    // the caller to launch — see `editor::show`'s own parameter.
    run_request: &mut Option<editor::RunRequest>,
    counterpart_request: &mut Option<usize>,
    recent_projects: &[PathBuf],
    editor_windows: &mut EditorWindows,
) {
    let mut focus_request = None;
    let mut close_request = None;
    let mut toggle_read_only_request = None;
    let mut file_history_request: Option<usize> = None;

    let mut close_others_request = None;
    let mut close_right_request = None;
    let mut window_request = None;
    let main_tab = state.pane_active(state.focused_pane());
    let mut reveal_request: Option<PathBuf> = None;

    // Horizontally scrollable rather than wrapping: with a wrapped bar,
    // enough open files pushed the editor itself down the screen, and with
    // a plain clipped row the tabs past the right edge — the *active* one
    // included, once it was far enough along — simply couldn't be reached
    // with the mouse at all. Scrolling keeps the bar one row tall and every
    // tab reachable, and `scroll_to_me` below keeps the active one on
    // screen without the user hunting for it.
    // The overflow count sits at the right end of the same row, so it
    // never costs the editor a line of height — which means the scroll
    // area has to leave room for it rather than claiming the full width.
    let overflow_width = 64.0;
    // The count itself is drawn inside; the binding just keeps the
    // closure's own return value from being silently discarded.
    let _hidden_tabs = ui
        .horizontal(|ui| {
            let bar_width = (ui.available_width() - overflow_width).max(0.0);
            ui.spacing_mut().scroll = tab_bar_scroll_style();
            let hidden = egui::ScrollArea::horizontal()
                .id_salt("tab_bar")
                .auto_shrink([false, true])
                .max_width(bar_width)
                .show(ui, |ui| {
                    let mut hidden = 0usize;
                    ui.horizontal(|ui| {
                        for (index, doc) in state.open_tabs.iter().enumerate() {
                            if state.has_own_window(index) {
                                continue;
                            }
                            let name = doc
                                .path()
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let selected = main_tab == Some(index);

                            ui.horizontal(|ui| {
                                // Icon, name, then a dot for unsaved changes — the
                                // dot trails the name instead of an asterisk
                                // leading it, so a tab doesn't visibly shift left
                                // and right as it's edited and saved.
                                let mut label = format!("{} {name}", icons::for_file(doc.path()));
                                if doc.read_only {
                                    label.insert(0, ' ');
                                    label.insert(0, icons::LOCK);
                                }
                                if doc.is_dirty() {
                                    label.push(' ');
                                    label.push(icons::UNSAVED);
                                }
                                let label_response = ui.selectable_label(selected, label);
                                if !ui.is_rect_visible(label_response.rect) {
                                    hidden += 1;
                                }
                                // Two files called `Application.java` in different
                                // modules are otherwise indistinguishable in the bar.
                                let label_response = label_response.on_hover_text(doc.path().display().to_string());
                                if label_response.clicked() {
                                    focus_request = Some(index);
                                }
                                if label_response.middle_clicked() {
                                    close_request = Some(index);
                                }
                                if selected && scroll_active_tab_into_view(ui, main_tab) {
                                    label_response.scroll_to_me(Some(egui::Align::Center));
                                }
                                label_response.context_menu(|ui| {
                                    if ui.button(t().tabs.close).clicked() {
                                        close_request = Some(index);
                                        ui.close();
                                    }
                                    if ui
                                        .add_enabled(
                                            state.open_tabs.len() > 1,
                                            egui::Button::new(t().tabs.close_others),
                                        )
                                        .clicked()
                                    {
                                        close_others_request = Some(index);
                                        ui.close();
                                    }
                                    if ui
                                        .add_enabled(
                                            index + 1 < state.open_tabs.len(),
                                            egui::Button::new(t().tabs.close_to_the_right),
                                        )
                                        .clicked()
                                    {
                                        close_right_request = Some(index);
                                        ui.close();
                                    }
                                    if ui.button(t().tabs.move_to_window).clicked() {
                                        window_request = Some(index);
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button(t().tabs.copy_path).clicked() {
                                        ui.ctx().copy_text(doc.path().display().to_string());
                                        ui.close();
                                    }
                                    if ui.button(t().tabs.reveal_in_tree).clicked() {
                                        reveal_request = Some(doc.path().to_path_buf());
                                        ui.close();
                                    }
                                    // Asked only while the menu is open: it walks the
                                    // tab's tree, which a per-frame tab bar must not.
                                    let file_tests = parsers.get(index).and_then(Option::as_ref).and_then(|parser| {
                                        let tree = parser.tree()?;
                                        syntax::file_test_marker(tree, &doc.buffer.to_string(), parser.language(), doc.path())
                                    });
                                    if let Some(marker) = crate::panels::run_configs::program_of_file(state, parsers, index) {
                                        let debuggable = doc.language.is_some_and(syntax::is_debuggable);
                                        if ui.button(t().tabs.run_file).clicked() {
                                            *run_request = Some(editor::RunRequest { marker, file: doc.path().to_path_buf(), debug: false });
                                            ui.close();
                                        } else if debuggable && ui.button(t().tabs.debug_file).clicked() {
                                            *run_request = Some(editor::RunRequest { marker, file: doc.path().to_path_buf(), debug: true });
                                            ui.close();
                                        }
                                    }
                                    if let Some(marker) = file_tests {
                                        let debuggable = doc.language.is_some_and(syntax::is_debuggable);
                                        if ui.button(t().tabs.run_file_tests).clicked() {
                                            *run_request = Some(editor::RunRequest { marker, file: doc.path().to_path_buf(), debug: false });
                                            ui.close();
                                        } else if debuggable && ui.button(t().tabs.debug_file_tests).clicked() {
                                            *run_request = Some(editor::RunRequest { marker, file: doc.path().to_path_buf(), debug: true });
                                            ui.close();
                                        }
                                    }
                                    ui.separator();
                                    let toggle_label = if doc.read_only {
                                        t().tabs.allow_editing
                                    } else {
                                        t().menu.read_only
                                    };
                                    if ui.button(toggle_label).clicked() {
                                        toggle_read_only_request = Some(index);
                                        ui.close();
                                    }
                                    // Only a file living under the currently open project
                                    // has anywhere to snapshot into (`Document::project_
                                    // root`, `PLAN.md` Track 4 Phase 1) — no point offering
                                    // a history browser that would always open empty.
                                    if doc.project_root.is_some() && ui.button(t().file_history.menu_item).clicked() {
                                        file_history_request = Some(index);
                                        ui.close();
                                    }
                                });
                                let close = egui::RichText::new(icons::CLOSE.to_string()).small().weak();
                                if ui.add(egui::Button::new(close).frame(false)).clicked() {
                                    close_request = Some(index);
                                }
                            });
                        }
                    });
                    hidden
                })
                .inner;
            // How many tabs are scrolled out of sight, so "there are more
            // files open than you can see" is visible rather than something
            // the user has to discover by scrolling.
            if hidden > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("{hidden} {}", t().tabs.more_tabs))
                            .weak()
                            .small(),
                    )
                    .on_hover_text(keymap::hint(t().tabs.more_tabs_hint, Command::RecentFiles));
                });
            }
            hidden
        })
        .inner;

    if let Some(index) = close_others_request {
        close_all_except(state, parsers, pending_close, index);
    }
    if let Some(index) = close_right_request {
        close_all_after(state, parsers, pending_close, index);
    }
    if let Some(path) = reveal_request {
        side_panel_reveal.replace(path);
    }

    if let Some(index) = window_request {
        toggle_window(ui.ctx(), state, index);
        focus_request = Some(index);
    }
    if let Some(index) = focus_request {
        state.focus_tab(index);
        // `anchor_byte` is a byte offset into whichever document was
        // focused when the popup opened — meaningless (or, worse,
        // coincidentally in-bounds but wrong) once a different tab's
        // buffer is what's on screen, so switching tabs always closes it,
        // the same way it would if the file itself changed out from under
        // an open dialog.
        *completion = None;
        hover.clear();
        parameter_info.clear();
        peek.clear();
        find_references.clear();
        rename_box.clear();
        code_action_gutter.clear();
    }

    if let Some(index) = close_request {
        request_close_tab(state, parsers, pending_close, index);
    }

    if let Some(index) = toggle_read_only_request
        && let Some(doc) = state.open_tabs.get_mut(index)
    {
        doc.read_only = !doc.read_only;
    }

    if let Some(index) = file_history_request
        && let Some(doc) = state.open_tabs.get(index)
        && let Some(project_root) = doc.project_root.clone()
    {
        file_history.open(project_root, doc.path.clone(), doc.buffer.to_string());
    }
    if let Some(content) = file_history::show(ui.ctx(), file_history, editor_font, font_size, dark_mode)
        && let Some(path) = file_history.open_path()
        && let Some(index) = state.find_tab(path)
    {
        let doc = &mut state.open_tabs[index];
        let old_text = doc.buffer.to_string();
        // Restoring a version is an edit like any other: Ctrl+Z goes back to
        // the text it replaced.
        crate::widgets::editor::record_undo_step(ui.ctx(), &doc.path, &old_text);
        crate::widgets::editor::move_breakpoints(doc, &old_text, &content, &syntax::diff_edit(&old_text, &content));
        doc.buffer.replace(Rope::from_str(&content));
        doc.lsp_version += 1;
        doc.lsp_sync_pending = true;
        parsers[index] = open_parser_for(doc);
    }

    let save_requested = ui.input(|i| keymap::pressed(i, Command::Save.into()));
    if save_requested {
        save_active_tab(ui.ctx(), state, parsers, last_error, save_options);
    }
    let save_all_requested = ui.input(|i| keymap::pressed(i, Command::SaveAll.into()));
    if save_all_requested {
        save_all_tabs(ui.ctx(), state, parsers, last_error, save_options);
    }

    let reopen_closed_tab_requested = ui.input(|i| keymap::pressed(i, Command::ReopenClosedTab.into()));
    if reopen_closed_tab_requested {
        reopen_last_closed_tab(state, parsers);
    }

    show_close_confirm(
        ui,
        state,
        pending_close,
        parsers,
        last_error,
        save_options,
    );

    ui.separator();

    // No file open is the app's own front door, not an error state —
    // see `panels::welcome`.
    let is_empty = state.pane_active(state.focused_pane()).is_none();
    if is_empty {
        *welcome = crate::panels::welcome::show(ui, recent_projects, state.project.is_some());
    }

    // None of them while a window of a tab's own is used.
    let focused_pane = (!state.is_window_used()).then(|| state.focused_pane());
    let is_split = state.is_split();
    // Where each pane's column landed this frame, so a press inside a pane can
    // focus it below. The editor itself consumes the click, so this reads the
    // raw press position against each column rect rather than a widget response.
    let mut pane_rects: [Option<egui::Rect>; 2] = [None, None];
    let mut window_outcomes = Vec::new();
    let own_windows = state.windows().to_vec();

    // Scoped so `render_pane`'s borrows of `state`/`parsers`/the editor state
    // end before the focus check below reads `state` again.
    {
        // Renders one editor pane (`PLAN.md` Track 11). Called once when unsplit,
        // twice (side by side) when split, and once more for each tab in a
        // window of its own. Both panes draw from the shared
        // `open_tabs`, so `parsers` stay index-aligned either way; only the
        // *focused* pane consumes the one-shot requests (generate getters, a
        // Spring jump-to, ...) so a getter generated for the pane the user is in
        // doesn't also fire in the other one.
        let mut render_pane = |ui: &mut egui::Ui, state: &mut EditorState, pane: usize, window: Option<usize>| {
            let Some(active) = window.or_else(|| state.pane_active(pane)) else {
                ui.centered_and_justified(|ui| {
                    ui.weak(t().tabs.empty_pane);
                });
                return;
            };
            let focused = if window.is_some() { state.active_tab == window } else { focused_pane == Some(pane) };
            let gen_req = if focused { generate_request } else { None };
            let gen_method_req = if focused { generate_method_request } else { None };
            let override_req = focused && override_method_request;
            let jump = if focused { jump_to_char } else { None };
            // What a menu gives the editor is for the one the user is in.
            let mut nothing = Vec::new();
            let pending_editor_input = if focused { &mut *pending_editor_input } else { &mut nothing };
            let requests_for_pane = if focused { requests } else { Default::default() };

            let EditorState { project, open_tabs, .. } = state;
            let project = project.as_ref();
            let Some(doc) = open_tabs.get_mut(active) else {
                return;
            };
            let Some(parser) = parsers.get_mut(active) else {
                return;
            };
            let jump = jump.or_else(|| window.and_then(|_| windows::first_place(ui.ctx(), &doc.path)));
            // A window has a keyboard focus of its own, and nothing else in it
            // that would want it from the start.
            if window.is_some() && focused && (jump.is_some() || ui.memory(|memory| memory.focused().is_none())) {
                editor::focus(ui.ctx(), &doc.path, pane);
            }

            // Ctrl+F's bar, above the scroll area so it stays put while the
            // text scrolls; drawn first so Ctrl+F/F3 never reach the editor.
            editor::find_bar(ui, doc, parser, pane, requests_for_pane.find);
            editor::breakpoint_dialog(ui, doc, pane);

            // `.both()`, not `.vertical()`: with `ViewSettings::word_wrap` off, a
            // long line can run past the viewport width (the editor's own
            // `desired_width(f32::INFINITY)` lets it), and a vertical-only
            // `ScrollArea` would leave no way to reach it. A distinct `id_salt`
            // per pane keeps the two panes' own scroll offsets independent.
            let strip = view_settings.show_minimap.then(|| editor::minimap::take_strip(ui)).flatten();
            egui::ScrollArea::both()
                .id_salt(("editor_scroll", pane))
                .show(ui, |ui| {
                    // The HTTP route map's jump-to-handler:
                    // scrolls the picked handler's line into view. `ui.next_widget_
                    // position()` is exactly where `editor::show`'s own first
                    // allocation will land, so it doubles as that call's own internal
                    // `content_origin`. The target row is only approximate (logical
                    // line as a visual row, ignoring wrap/folds), close enough in the
                    // common case.
                    if let Some(char_offset) = jump {
                        let font_id = egui::FontId::new(font_size, editor_font.family());
                        let row_height = ui.fonts_mut(|f| f.row_height(&font_id));
                        let origin = ui.next_widget_position();
                        let approx_row = doc.buffer.char_to_line(char_offset.min(doc.buffer.len_chars()));
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(origin.x, origin.y + approx_row as f32 * row_height),
                            egui::vec2(1.0, row_height),
                        );
                        ui.scroll_to_rect(rect, Some(egui::Align::Center));
                    }

                    // Each file is indented the way it is already written
                    // (Settings > Indentation > Detect From File).
                    let indent_settings = indent_settings.for_document(doc);
                    editor::show(
                        ui,
                        doc,
                        parser,
                        pane,
                        editor_font,
                        font_size,
                        indent_settings,
                        view_settings,
                        gen_req,
                        generate_dialog,
                        gen_method_req,
                        generate_method_dialog,
                        project,
                        override_req,
                        override_method_dialog,
                        completion,
                        hover,
                        parameter_info,
                        goto_definition,
                        peek,
                        requests_for_pane,
                        last_error,
                        pending_editor_input,
                        cached_clipboard_text,
                        custom_templates,
                        config_properties,
                        lsp,
                        find_references,
                        rename_box,
                        code_action_gutter,
                        debug_state,
                        save_options,
                        run_request,
                        counterpart_request,
                    );
                });
            if let Some(strip) = strip {
                let own = window.and_then(|tab| own_windows.iter().position(|own| *own == tab));
                editor::minimap::show(ui, strip, doc, parser.as_ref(), pane, own.map_or(pane, |own| own + 2));
            }
        };

        if is_empty {
            pane_rects[0] = Some(ui.max_rect());
        } else if is_split {
            ui.columns(2, |cols| {
                for (pane, col) in cols.iter_mut().enumerate() {
                    pane_rects[pane] = Some(col.max_rect());
                    render_pane(col, state, pane, None);
                }
            });
        } else {
            pane_rects[0] = Some(ui.max_rect());
            render_pane(ui, state, 0, None);
        }

        for tab in own_windows.iter().copied() {
            let path = state.open_tabs[tab].path.clone();
            let outcome = editor_windows.show(ui.ctx(), state, tab, |ui, state| render_pane(ui, state, 0, Some(tab)));
            window_outcomes.push((path, outcome));
        }
    }

    // A press inside a split pane focuses it. The editor consumed the click
    // itself, so this checks the raw press origin against each column's rect
    // rather than a widget response. Only meaningful while split, or while a
    // tab has a window of its own.
    for (pane, rect) in pane_rects.iter().enumerate() {
        if rect.is_some_and(|rect| pressed_in(ui, rect)) {
            state.focus_main_window();
            state.focus_pane(pane);
        }
    }
    for (path, outcome) in window_outcomes {
        let Some(tab) = state.find_tab(&path) else { continue };
        if outcome.is_closed {
            state.move_to_main_window(tab);
            editor::focus(ui.ctx(), &path, 0);
        } else if outcome.is_pressed {
            state.focus_tab(tab);
        }
    }
}

/// Whether the active tab should be scrolled into view this frame: true
/// exactly on the frame the active tab changed, so the bar follows a tab
/// switch (including one made from the quick switcher, with the tab bar
/// scrolled somewhere else entirely) without fighting the user's own
/// scrolling on every other frame.
fn scroll_active_tab_into_view(ui: &egui::Ui, active: Option<usize>) -> bool {
    let id = egui::Id::new("tab_bar_last_active");
    let previous: Option<Option<usize>> = ui.ctx().data(|d| d.get_temp(id));
    if previous == Some(active) {
        return false;
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, active));
    true
}

/// The tab bar's scroll bar: a solid one, which egui gives a row of its own
/// below the tabs (only while they overflow), instead of the app's floating
/// style, which painted it over the tabs' lower part.
pub(crate) fn tab_bar_scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle::solid()
}

#[cfg(test)]
#[path = "tabs_test.rs"]
mod tabs_test;
