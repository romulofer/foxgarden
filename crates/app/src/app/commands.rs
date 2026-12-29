//! What the menus, the command palette and the shortcuts do.

use std::path::{Path, PathBuf};

use fg_core::EditorState;
use fg_i18n::{msg, t};

use super::FoxGardenApp;
use super::files::open_path;
use crate::keymap;
use crate::panels::bottom_dock::BottomTab;
use crate::panels::go_to_line::Left;
use crate::panels::{menu_bar, status_bar, tabs};
use crate::pty_session::PtySession;
use crate::style::theme;
use crate::widgets::editor::FindMode;
use crate::workspace_edit::ProjectFixOutcome;

/// Spawns a new pty session (the open project's root as its cwd, if any)
/// and, only once that succeeds, appends a matching `TerminalTab` — keeping
/// `sessions` and `state.terminal_tabs` index-aligned the same way
/// `open_path` keeps `parsers` aligned with `open_tabs`. A spawn failure
/// (no shell found, pty allocation failed, ...) surfaces through
/// `last_error` instead of leaving a `TerminalTab` with no real session
/// behind it.
pub(super) fn new_terminal_session(
    state: &mut EditorState,
    sessions: &mut Vec<PtySession>,
    ctx: &egui::Context,
    last_error: &mut Option<String>,
) {
    let cwd = state.project.as_ref().map(|project| project.root.clone());
    match PtySession::spawn(cwd.as_deref(), ctx.clone()) {
        Ok(session) => {
            sessions.push(session);
            state.new_terminal_tab();
        }
        Err(err) => crate::errors::report(last_error, msg::failed_to_start_terminal(&err.to_string())),
    }
}

/// Removes both the session at `index` (dropping it kills its child
/// process, see `PtySession`'s own `Drop`) and its `TerminalTab`, together —
/// same index-aligned-removal shape `new_terminal_session` uses on the way
/// in.
pub(super) fn close_terminal_session(state: &mut EditorState, sessions: &mut Vec<PtySession>, index: usize) {
    if index < sessions.len() {
        sessions.remove(index);
    }
    state.close_terminal_tab(index);
}

impl FoxGardenApp {
    /// Jumps from the `expect`/`actual` declaration on the caret's line to its
    /// counterpart: straight there when there is one, a picker when there are
    /// several, a toast when there are none.
    pub(super) fn go_to_counterpart(&mut self, ctx: &egui::Context) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(doc) = self.state.active_tab.and_then(|index| self.state.open_tabs.get(index)) else {
            return;
        };
        let caret = crate::widgets::editor::peek_caret(ctx, egui::Id::new(doc.path.to_string_lossy().into_owned()));
        let char_offset = caret.map_or(0, |caret| caret.primary).min(doc.buffer.len_chars());
        let byte = doc.buffer.char_to_byte(char_offset);
        self.go_to_counterpart_of(root, byte);
    }

    /// `go_to_counterpart` for the declaration on 0-based `line` of the active
    /// file — what a click on the gutter marker means, wherever the caret is.
    pub(super) fn go_to_counterpart_at(&mut self, line: usize) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(doc) = self.state.active_tab.and_then(|index| self.state.open_tabs.get(index)) else {
            return;
        };
        let byte = doc.buffer.char_to_byte(doc.buffer.line_to_char(line.min(doc.buffer.len_lines().saturating_sub(1))));
        self.go_to_counterpart_of(root, byte);
    }

    fn go_to_counterpart_of(&mut self, root: PathBuf, byte: usize) {
        let Some(doc) = self.state.active_tab.and_then(|index| self.state.open_tabs.get(index)) else {
            return;
        };
        let found = syntax::counterparts(&root, &doc.path, &doc.buffer.to_string(), byte);
        match found.len() {
            0 => self.toasts.push_news(t().palettes.no_counterpart.to_string()),
            1 => self.open_counterpart(root, found[0].path.clone(), found[0].byte_offset),
            _ => self.counterparts.open(&root, found),
        }
    }

    /// Find in files' Replace All, confirmed, or a result's own button: each
    /// listed file rewritten through `workspace_edit::rewrite_file` (an open
    /// tab in its buffer, as an undo step; any other on disk), every match or
    /// the one the request names. A read-only tab is left alone.
    pub(super) fn replace_in_files(&mut self, ctx: &egui::Context, request: &crate::panels::search_panel::ReplaceRequest) {
        let mut replaced = 0;
        let mut files = 0;
        let mut failures = Vec::new();
        for path in &request.files {
            if self.state.find_tab(path).is_some_and(|index| self.state.open_tabs[index].read_only) {
                continue;
            }
            let mut count = 0;
            let result = crate::workspace_edit::rewrite_file(ctx, path, &mut self.state, &mut self.parsers, |text| {
                let (new_text, n) = match request.only {
                    Some((line, column)) => request.matcher.replace_one_in(text, &request.replacement, line, column),
                    None => request.matcher.replace_in(text, &request.replacement),
                };
                count = n;
                Ok(new_text)
            });
            match result {
                Ok(true) => {
                    replaced += count;
                    files += 1;
                }
                Ok(false) => {}
                Err(err) => failures.push(format!("{}: {err}", path.display())),
            }
        }
        if !failures.is_empty() {
            self.last_error = Some(fg_i18n::msg::replace_in_files_failed(&failures.join("\n")));
        }
        self.search_panel.replaced(replaced, files);
        ctx.request_repaint();
    }

    /// Applies a quick fix that changes one of the project's own files, and
    /// says so: that file is often not the one on screen.
    pub(super) fn apply_project_fix(
        &mut self,
        ctx: &egui::Context,
        fix: &syntax::ProjectFix,
        source_file: &Path,
    ) -> Result<ProjectFixOutcome, String> {
        let applied = crate::workspace_edit::apply_project_fix(
            ctx,
            fix,
            &mut self.state,
            &mut self.parsers,
            &mut self.last_error,
            &self.save_options,
        )?;
        crate::workspace_edit::add_import_of(ctx, fix, source_file, &mut self.state, &mut self.parsers)?;
        ctx.request_repaint();
        let name = fix.file.as_deref().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
        match &applied {
            ProjectFixOutcome::Unchanged => {}
            ProjectFixOutcome::Saved => self.toasts.push_done(msg::file_updated(&name)),
            ProjectFixOutcome::LeftUnsaved => self.toasts.push_done(msg::file_updated_unsaved(&name)),
        }
        Ok(applied)
    }

    /// Ctrl+Shift+F: the Search tab, its field taking the keyboard and the
    /// editor's one-line selection as the query.
    pub(super) fn open_find_in_files(&mut self, ctx: &egui::Context) {
        let selection = self
            .state
            .active_tab
            .and_then(|active| self.state.open_tabs.get(active))
            .and_then(|doc| crate::widgets::editor::single_line_selection(ctx, doc));
        self.search_panel.open(selection);
        self.bottom_dock.open_tab(BottomTab::Search);
    }

    pub(super) fn open_counterpart(&mut self, root: PathBuf, path: PathBuf, byte: usize) {
        open_path(
            &mut self.state,
            &mut self.parsers,
            &mut self.last_error,
            &mut self.diff,
            Some(root),
            path.clone(),
        );
        self.pending_navigation = Some((path, byte));
    }

    /// Performs a command picked from the palette.
    ///
    /// Anything the menus already raise as a request is routed through
    /// `menu_outcome` rather than reimplemented here, so a palette command
    /// and its menu item can't drift apart — they are literally the same
    /// code path from this point on. Only the actions that are plain state
    /// flips (panel toggles, theme) or direct calls are handled inline.
    pub(super) fn run_command(
        &mut self,
        ctx: &egui::Context,
        command: crate::panels::command_palette::Command,
        menu_outcome: &mut menu_bar::MenuBarOutcome,
    ) {
        use crate::panels::command_palette::Command;

        match command {
            Command::Save => tabs::save_active_tab(
                ctx,
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &self.save_options,
            ),
            Command::SaveAll => tabs::save_all_tabs(
                ctx,
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &self.save_options,
            ),
            Command::CloseTab => {
                if let Some(active) = self.state.active_tab {
                    tabs::request_close_tab(&mut self.state, &mut self.parsers, &mut self.pending_close, active);
                }
            }
            Command::ReopenClosedTab => tabs::reopen_last_closed_tab(&mut self.state, &mut self.parsers),
            Command::OpenFolder => self
                .side_panel
                .open_folder_picker(self.state.project.as_ref().map(|project| project.root.clone())),
            Command::NewFile => {
                if let Some(root) = self.state.project.as_ref().map(|project| project.root.clone()) {
                    self.side_panel.begin_new_file(root);
                }
            }
            Command::NewProject => menu_outcome.open_new_project_wizard_request = true,
            Command::GoToFile => self.go_to_file.toggle(),
            Command::RecentFiles => self.quick_switcher.toggle(),
            Command::GoToLine => self.go_to_line.open(&self.state),
            Command::NextTab => self.show_neighbor_tab(ctx, 1),
            Command::PreviousTab => self.show_neighbor_tab(ctx, -1),
            Command::OpenSettings => {
                self.zen_mode = false;
                self.menu_bar.open_settings();
            }
            // The editor owns diagnostic navigation (it needs the caret),
            // so this arrives as a press of its key does.
            Command::NextDiagnostic => self.pending_editor_input.push(keymap::press_of(command.into())),
            Command::GoToCounterpart => self.go_to_counterpart(ctx),
            Command::RunSourceSetTests => self.run_source_set_tests(ctx),
            Command::ToggleSidePanel => self.side_panel_visible = !self.side_panel_visible,
            Command::ToggleBottomPanel => self.bottom_dock.toggle_open(),
            Command::ToggleTerminal => self.bottom_dock.toggle(BottomTab::Terminal),
            Command::ToggleSourceControl => self.source_control_visible = !self.source_control_visible,
            Command::ToggleBuildPanel => self.bottom_dock.toggle(BottomTab::Build),
            Command::ToggleProblems => self.bottom_dock.toggle(BottomTab::Problems),
            Command::ToggleTheme => {
                self.dark_mode = !self.dark_mode;
                theme::apply(ctx, self.dark_mode);
            }
            Command::ZenMode => self.zen_mode = !self.zen_mode,
            Command::Build => menu_outcome.build_request = true,
            Command::RunProject => menu_outcome.run_project_request = true,
            Command::DebugProject => self.run_project(ctx, None, true),
            Command::RunFile => self.run_file(ctx, false),
            Command::DebugFile => self.run_file(ctx, true),
            Command::RunAgain => self.run_again(ctx, None),
            Command::RunTests => menu_outcome.run_tests_request = true,
            Command::FoldAll => menu_outcome.fold_all_request = true,
            Command::ExpandAll => menu_outcome.expand_all_request = true,
            Command::Find => menu_outcome.find_request = Some(FindMode::Find),
            Command::Replace => menu_outcome.find_request = Some(FindMode::Replace),
            Command::FindInFiles => menu_outcome.find_in_files_request = true,
            Command::FormatDocument => menu_outcome.format_document_request = true,
            Command::FormatSelection => menu_outcome.format_selection_request = true,
            Command::ShowComponents => self.component_map.open(ctx, &self.state),
            Command::MoveToWindow => {
                if let Some(active) = self.state.active_tab {
                    tabs::toggle_window(ctx, &mut self.state, active);
                }
            }
            Command::SortLines => menu_outcome.sort_lines_request = true,
            Command::UniqueLines => menu_outcome.unique_lines_request = true,
        }
    }

    /// Puts the caret where Go to Line was left for, and gives the keyboard back
    /// to the file either way.
    pub(super) fn answer_go_to_line(&mut self, ctx: &egui::Context, left: Left) {
        let pane = if self.state.is_window_used() { 0 } else { self.state.focused_pane() };
        let Some(doc) = self.state.active_tab.and_then(|active| self.state.open_tabs.get_mut(active)) else { return };
        if let Left::For(place) = left {
            doc.extra_selections.clear();
            crate::widgets::editor::place_caret(ctx, &doc.path, pane, place.offset_in(doc));
        }
        self.pending_focus = Some(doc.path.clone());
        ctx.request_repaint();
    }

    /// Shows the tab `step` places further in the tab bar, around its ends.
    fn show_neighbor_tab(&mut self, ctx: &egui::Context, step: isize) {
        let tabs = self.state.main_tabs();
        let shown = self.state.pane_active(self.state.focused_pane());
        let place = tabs.iter().position(|tab| Some(*tab) == shown);
        if let Some(place) = place {
            let next = (place as isize + step).rem_euclid(tabs.len() as isize);
            self.show_tab(ctx, tabs[next as usize]);
        }
    }

    /// Shows the tab at `index` with the keyboard in it, as a click on it does.
    pub(super) fn show_tab(&mut self, ctx: &egui::Context, index: usize) {
        self.state.focus_tab(index);
        self.go_on_in_shown_tab(ctx);
    }

    /// Gives the keyboard to the tab in use, once another one was.
    pub(super) fn go_on_in_shown_tab(&mut self, ctx: &egui::Context) {
        // Each belongs to a place in the file shown before.
        self.completion = None;
        self.hover.clear();
        self.parameter_info.clear();
        self.peek.clear();
        self.find_references.clear();
        self.rename_box.clear();
        self.code_action_gutter.clear();
        self.pending_focus = self.state.active_tab.map(|tab| self.state.open_tabs[tab].path.clone());
        ctx.request_repaint();
    }

    /// Has the focused file formatted; `formatting` starts it further down the
    /// frame. The keyboard goes back to the file, which a menu took it from.
    pub(super) fn format_document(&mut self, ctx: &egui::Context) {
        self.format(ctx, fg_core::FormatRequest::Asked);
    }

    /// The same for the selected lines, or the caret's.
    pub(super) fn format_selection(&mut self, ctx: &egui::Context) {
        let doc = self.state.active_tab.and_then(|active| self.state.open_tabs.get(active));
        if let Some(lines) = doc.and_then(|doc| crate::widgets::editor::selected_lines(ctx, doc)) {
            self.format(ctx, fg_core::FormatRequest::Selection(lines));
        }
    }

    fn format(&mut self, ctx: &egui::Context, request: fg_core::FormatRequest) {
        if let Some(doc) = self.state.active_tab.and_then(|active| self.state.open_tabs.get_mut(active)) {
            doc.format_request = Some(request);
            if crate::widgets::editor::focused_pane(ctx, &doc.path).is_none() {
                self.pending_focus = Some(doc.path.clone());
            }
        }
    }

    /// The display name of analyzer `analyzer_id`, for messages. Falls back
    /// to the id itself for one no longer registered (it cannot happen in a
    /// build whose extensions never change, but a message beats a panic).
    pub(super) fn analyzer_name(&self, analyzer_id: &str) -> String {
        self.state
            .languages
            .analyzers()
            .iter()
            .find(|analyzer| analyzer.id() == analyzer_id)
            .map_or_else(|| analyzer_id.to_string(), |analyzer| analyzer.display_name().to_string())
    }

    /// Tools > Run <analyzer>: checks it is configured, works out what it
    /// analyzes, and starts the scan on a background thread. Every way this
    /// can refuse is reported to the user rather than silently doing
    /// nothing.
    pub(super) fn run_analyzer(&mut self, analyzer: fg_extension::AnalyzerHandle, project_root: PathBuf) {
        let settings = self.external_tool_paths.get(analyzer.id()).cloned().unwrap_or_default();
        let binary = match settings.binary.trim() {
            "" => analyzer.in_project(&project_root).unwrap_or_default(),
            binary => PathBuf::from(binary),
        };
        let config = settings.config.trim();
        let needs_config = analyzer.contribution.config_label.is_some();
        if binary.as_os_str().is_empty() || (needs_config && config.is_empty()) {
            let name = analyzer.display_name();
            crate::errors::report(
                &mut self.last_error,
                if needs_config {
                    msg::analyzer_not_configured(name)
                } else {
                    msg::analyzer_binary_not_configured(name)
                },
            );
            return;
        }

        let classes_dir = match analyzer.contribution.input {
            fg_extension::AnalyzerInput::Sources => None,
            fg_extension::AnalyzerInput::BuildOutput => {
                match self
                    .state
                    .languages
                    .detect_build_tool(&project_root)
                    .and_then(|tool| tool.classes_dir(&project_root))
                {
                    Some(dir) if dir.is_dir() => Some(dir),
                    Some(_) => {
                        crate::errors::report(&mut self.last_error, t().errors.no_compiled_classes.to_string());
                        return;
                    }
                    None => {
                        crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages));
                        return;
                    }
                }
            }
        };

        let run = fg_extension::AnalyzerRun {
            binary,
            config: config.to_string(),
            project_root,
            classes_dir,
        };
        self.static_analysis.run(analyzer, run);
    }

    /// What the status bar reports about the active tab: where the caret
    /// is, what the file is, how it indents, and how many problems it has.
    ///
    /// The caret lives in the editor widget's own persisted state (it is
    /// the widget, not the document, that owns a cursor), so this reads it
    /// back through `text_area::peek_caret` rather than duplicating it on
    /// `Document`. `None` when no tab is open — the bar then shows only
    /// background activity, as it always did.
    pub(super) fn document_status(&self, ctx: &egui::Context) -> Option<status_bar::DocumentStatus> {
        let doc = self.state.open_tabs.get(self.state.active_tab?)?;
        let caret = crate::widgets::editor::peek_caret(ctx, egui::Id::new(doc.path.to_string_lossy().into_owned()));
        let offset = caret.map_or(0, |caret| caret.primary).min(doc.buffer.len_chars());
        let line = doc.buffer.char_to_line(offset);
        let column = offset - doc.buffer.line_to_char(line);

        let (mut errors, mut warnings) = (0, 0);
        for diagnostic in doc.all_diagnostics() {
            match diagnostic.severity {
                fg_core::Severity::Error => errors += 1,
                fg_core::Severity::Warning => warnings += 1,
            }
        }

        let source_set = self.state.project.as_ref().and_then(|project| {
            let key = (project.root.clone(), doc.path.clone());
            let mut cache = self.source_set_cache.borrow_mut();
            if cache.as_ref().is_none_or(|(cached, _)| *cached != key) {
                let found = self.state.languages.source_set(&key.0, &key.1);
                *cache = Some((key, found));
            }
            cache.as_ref().and_then(|(_, found)| found.clone())
        });

        Some(status_bar::DocumentStatus {
            source_set,
            line: line + 1,
            column: column + 1,
            language_name: doc
                .language
                .and_then(|language| self.state.languages.language(language.id()))
                .map(|registered| registered.language.display_name.clone()),
            indent: self.indent_settings.for_document(doc),
            errors,
            warnings,
        })
    }
}
