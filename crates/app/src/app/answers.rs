//! What one frame does, once painted, with what was asked for in it.

use std::path::PathBuf;

use fg_i18n::{msg, t};

use super::FoxGardenApp;
use super::frame::PanelRequests;
use crate::app::commands::{close_terminal_session, new_terminal_session};
use crate::app::files::{close_tabs_under, handle_rename, open_path};
use crate::app::running::Launch;
use crate::debug_state;
use crate::goto_definition::Target as GotoDefinitionTarget;
use crate::panels::bottom_dock::BottomTab;
use crate::panels::build_panel::BuildPanelAction;
use crate::panels::{build_panel, debug_toolbar, menu_bar, run_configs};
use crate::widgets::editor::QuickFix;
use crate::workspace_edit::ProjectFixOutcome;

impl FoxGardenApp {
    /// Does what was asked for in the panels. Whether the project is to be built
    /// anew.
    pub(super) fn answer_panels(
        &mut self,
        ui: &mut egui::Ui,
        asked: PanelRequests,
        menu_outcome: &menu_bar::MenuBarOutcome,
        now: f64,
        diff_root: &Option<PathBuf>,
    ) -> bool {
        let PanelRequests { outcome, mut terminal_outcome, build_click, debug_click, search_action, problem_click } = asked;
        // Outside the `!zen_mode` chrome block on purpose: a coverage run
        // finishes whether or not its own tab happens to be the one on
        // screen (or the chrome is hidden at all), and what it produces is
        // gutter marks in the editor, not panel content. The pre-dock code
        // read this inside `if self.build_panel_visible`, which with a
        // tabbed dock would silently drop a finished run the moment the
        // user switched to the Terminal tab while it was still going.
        if let Some(result) = self.build_state.take_coverage_result() {
            match result {
                Ok(files) => build_panel::apply_coverage_results(&mut self.state, &files),
                Err(err) => crate::errors::report(&mut self.last_error, msg::coverage_report_failed(&err.to_string())),
            }
        }

        // Reaching the Terminal tab starts a shell, the same way a
        // restored-open dock does in `FoxGardenApp::new` — otherwise the
        // tab opens to an empty "No terminal session" panel and needs a
        // second click just to get a session going (VSCode's own
        // terminal-toggle behavior, which `Ctrl+\`` has always followed
        // here). One check, at the one place every trigger has already
        // funneled through by now: the shortcut, the View menu, the command
        // palette, and the dock's own tab strip.
        //
        // Deliberately a *cross-frame* transition (`terminal_tab_showing_
        // last_frame`, updated just below) rather than a snapshot taken
        // earlier in this same frame — several of those triggers are
        // handled before this function ever reads the dock, so a
        // within-frame "was it showing?" would already be `true` by here
        // and never fire. The transition also keeps a shell that fails to
        // spawn from being retried on every single frame for as long as the
        // tab stays open.
        let terminal_tab_showing = self.bottom_dock.shows(BottomTab::Terminal);
        if terminal_tab_showing && !self.terminal_tab_showing_last_frame && self.state.terminal_tabs.is_empty() {
            terminal_outcome.new_session_requested = true;
        }
        self.terminal_tab_showing_last_frame = terminal_tab_showing;
        if terminal_outcome.new_session_requested {
            new_terminal_session(
                &mut self.state,
                &mut self.terminal_sessions,
                ui.ctx(),
                &mut self.last_error,
            );
        }
        if let Some(index) = terminal_outcome.close_request {
            close_terminal_session(&mut self.state, &mut self.terminal_sessions, index);
        }

        if let Some(path) = outcome.open {
            let already_open = self.state.open_tabs.iter().any(|doc| doc.path == path);
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            // A file picked in the tree takes the keyboard, so typing goes
            // straight into it: an open one keeps its caret, a newly opened
            // one starts at the top. Both apply next frame, before its
            // editor is drawn.
            if already_open {
                self.pending_focus = Some(path);
            } else if self.state.open_tabs.iter().any(|doc| doc.path == path) {
                self.pending_navigation = Some((path, 0));
            }
        }
        // `build_panel::show` only hands back the compiler's own 1-based
        // line/column, not a byte offset (`pending_navigation`'s own unit) —
        // unlike the HTTP route map, which already knows a raw byte
        // offset at scan time, a build-output row has no buffer to convert
        // against until its file is actually open. `open_path` first, then
        // read the byte offset straight off that now-live `Rope` — no
        // separate on-disk read, and correct even if the buffer's content
        // differs slightly from what was just compiled (an unsaved edit
        // since the build started).
        // A find-in-files row: a 0-based line and character column.
        let (search_click, search_replace) = match search_action {
            Some(crate::panels::search_panel::SearchAction::Open(click)) => (Some(click), None),
            Some(crate::panels::search_panel::SearchAction::Replace(request)) => (None, Some(request)),
            None => (None, None),
        };
        if let Some(request) = search_replace {
            self.replace_in_files(ui.ctx(), &request);
        }
        if let Some((path, line, column, length)) = search_click {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                let byte = fg_core::line_col_to_byte(&doc.buffer, line + 1, Some(column + 1));
                self.pending_selection = Some((path.clone(), length));
                self.pending_navigation = Some((path, byte));
            }
        }
        if let Some((path, position)) = problem_click {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                self.pending_navigation = Some((path, position.byte_in(doc)));
            }
        }
        if menu_outcome.format_document_request {
            self.format_document(ui.ctx());
        }
        if menu_outcome.format_selection_request {
            self.format_selection(ui.ctx());
        }
        if menu_outcome.find_in_files_request {
            self.open_find_in_files(ui.ctx());
        }
        let mut rebuild_request = false;
        if let Some(BuildPanelAction::Fix(fix)) = &build_click {
            let file = fix.file.clone().unwrap_or_default();
            match self.apply_project_fix(ui.ctx(), fix, &file) {
                // The build reads the file from disk.
                Ok(ProjectFixOutcome::LeftUnsaved) => {}
                Ok(_) => rebuild_request = true,
                Err(err) => crate::errors::report(&mut self.last_error, msg::failed_to_apply_code_action(&err)),
            }
        }
        match &build_click {
            Some(BuildPanelAction::RunAgain) => self.run_again(ui.ctx(), None),
            Some(BuildPanelAction::RunFailedTests(filter)) => self.run_again(ui.ctx(), Some(filter.clone())),
            _ => {}
        }
        if let Some(BuildPanelAction::Open(path, line, column)) = build_click {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                let byte = fg_core::line_col_to_byte(&doc.buffer, line, Some(column));
                self.pending_navigation = Some((path, byte));
            }
        }

        // A call-stack frame row's own `line` (`debug_state::
        // SourceLocation::line`) is already 0-indexed, unlike `build_
        // click`'s compiler-reported one above — `line_col_to_byte` still
        // wants 1-based input, so `+ 1` undoes that before conversion.
        // A program that just paused brings up where, the same way.
        // A library class's source is fetched first, unless a tab has it.
        let debug_location = debug_click.or_else(|| self.debug_state.take_new_pause());
        if let Some(debug_state::SourceLocation { path, virtual_uri: Some(uri), line }) = &debug_location
            && self.state.find_tab(path).is_none()
        {
            self.goto_definition.open_virtual_document(uri, *line, &mut self.lsp);
        } else if let Some(debug_state::SourceLocation { path, line, .. }) = debug_location {
            // An earlier pause's source must not open over this one.
            self.goto_definition.cancel();
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            if let Some(doc) = self.state.open_tabs.iter().find(|d| d.path() == path.as_path()) {
                let byte = fg_core::line_col_to_byte(&doc.buffer, line + 1, None);
                self.pending_navigation = Some((path, byte));
            }
        }

        for (old, new) in &outcome.renamed {
            handle_rename(&mut self.state, &mut self.parsers, old, new);
        }
        for path in &outcome.deleted {
            close_tabs_under(&mut self.state, &mut self.parsers, path);
        }
        if outcome.tree_changed {
            // Scheduled rather than walked here, so an in-app file
            // operation goes through the same debounced background refresh
            // an external one does — see `TREE_REFRESH_DEBOUNCE_SECONDS`.
            self.tree_refresh_due = Some(now);
        }
        if let Some(err) = outcome.error {
            crate::errors::report(&mut self.last_error, err);
        }
        if let Some(change) = outcome.server_root
            && let Some(root) = self.state.project.as_ref().map(|project| project.root.clone())
            && let Err(err) = self.lsp.set_server_root(&root, &change)
        {
            crate::errors::report(&mut self.last_error, msg::server_root_unsaved(&err.to_string()));
        }
        rebuild_request
    }

    /// Does what the menus ask of builds, runs, containers and the profiler.
    pub(super) fn answer_run_requests(
        &mut self,
        ui: &mut egui::Ui,
        menu_outcome: &mut menu_bar::MenuBarOutcome,
        rebuild_request: bool,
    ) {
        if menu_outcome.open_run_configs_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
            && let Err(err) = self
                .run_configs_dialog
                .open(
                    &root,
                    run_configs::entry_points(&self.state, &self.parsers),
                    run_configs::run_tasks(&self.state),
                    run_configs::task_choices(&self.state),
                    run_configs::test_choices(&self.state, &self.parsers),
                    self.state.chosen_run_configs.get(&root).map(String::as_str),
                )
        {
            crate::errors::report(&mut self.last_error, msg::run_configs_unreadable(&err));
        }

        if let Some(adapter) = menu_outcome.open_exception_classes_request.take() {
            self.exception_classes.open(adapter);
        }

        if menu_outcome.open_project_settings_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            self.project_settings_ui.open(&root, &self.state.languages);
        }

        if (menu_outcome.build_request || rebuild_request)
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match self.state.languages.detect_build_tool(&root) {
                Some(tool) => {
                    self.save_before_build(ui.ctx());
                    let started = if rebuild_request {
                        self.build_state.start_rebuild(&root, &tool)
                    } else {
                        self.build_state.start_build(&root, &tool)
                    };
                    match started {
                        Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                        Err(err) => {
                            crate::errors::report(&mut self.last_error, msg::failed_to_start_build(&err.to_string()))
                        }
                    }
                }
                None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
            }
        }

        if menu_outcome.run_project_request {
            self.run_project(ui.ctx(), None, false);
        }

        if menu_outcome.run_file_request {
            self.run_file(ui.ctx(), false);
        }

        if menu_outcome.run_tests_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match self.state.languages.detect_build_tool(&root) {
                Some(tool) => self.launch(ui.ctx(), &root, &tool, Launch::Config(fg_core::RunConfig::of_tests("", "")), false),
                None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
            }
        }

        if menu_outcome.run_with_coverage_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match self.state.languages.detect_build_tool(&root) {
                Some(tool) if tool.command(&root, fg_core::BuildTask::Coverage).is_some() => {
                    self.save_before_build(ui.ctx());
                    match self.build_state.start_coverage(&root, &tool) {
                        Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                        Err(err) => {
                            crate::errors::report(&mut self.last_error, msg::failed_to_start_build(&err.to_string()))
                        }
                    }
                }
                Some(tool) => {
                    crate::errors::report(&mut self.last_error, msg::coverage_unsupported(&tool.display_name))
                }
                None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
            }
        }

        if menu_outcome.docker_build_run_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            if fg_core::has_dockerfile(&root) {
                self.save_before_build(ui.ctx());
                match self.build_state.start_docker_build_and_run(&root) {
                    Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                    Err(err) => {
                        crate::errors::report(&mut self.last_error, msg::failed_to_start_docker(&err.to_string()))
                    }
                }
            } else {
                crate::errors::report(&mut self.last_error, t().errors.no_dockerfile_detected.to_string());
            }
        }

        if menu_outcome.docker_compose_up_request
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            match fg_core::compose_file(&root) {
                Some(compose_file) => match self.build_state.start_docker_compose_up(&compose_file) {
                    Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
                    Err(err) => {
                        crate::errors::report(&mut self.last_error, msg::failed_to_start_docker(&err.to_string()))
                    }
                },
                None => crate::errors::report(&mut self.last_error, t().errors.no_compose_file_detected.to_string()),
            }
        }

        if menu_outcome.debug_request {
            self.run_project(ui.ctx(), None, true);
        }
        if menu_outcome.stop_request {
            self.stop_running();
        }

        // Profile Running Process (`PLAN.md` Track 26 Phase 1): attach the
        // contributed profiler to the launched run's PID and capture a CPU
        // profile. The menu entry is only enabled when a run has reached its
        // launched stage, so `run_pid()` is expected to be `Some` here; if the
        // profiler isn't cached yet, kick off its download and tell the user to
        // retry rather than blocking the UI on the fetch.
        if menu_outcome.profile_request
            && let Some(pid) = self.build_state.run_pid()
        {
            match self.state.languages.profilers().into_iter().next() {
                None => crate::errors::report(&mut self.last_error, t().errors.no_profiler.to_string()),
                Some(profiler) if profiler.contribution.install.is_none() => {
                    crate::errors::report(&mut self.last_error, msg::profiler_unavailable(profiler.display_name()));
                }
                Some(profiler) => match self.archived_tools.installed_launcher(&profiler.archived_tool()) {
                    Some(launcher) => {
                        let secs = crate::profiler_state::DEFAULT_DURATION_SECS;
                        self.profiler_state
                            .start_capture(profiler, launcher, pid, fg_extension::ProfileEvent::Cpu, secs);
                        self.toasts.push_progress(msg::profiling_pid(pid, secs));
                    }
                    None => {
                        self.toasts.push_progress(msg::profiler_installing(profiler.display_name()));
                        if !self.archived_tools.installing() {
                            self.archived_tools.install(profiler.archived_tool());
                        }
                    }
                },
            }
        }
    }

    pub(super) fn answer_debug_toolbar(&mut self, debug_toolbar_outcome: &debug_toolbar::DebugToolbarOutcome) {
        // Debug toolbar dispatch (`PLAN.md` Track 23 Phase 2) — each button
        // maps straight to its matching `DebugState` method, all of which
        // are harmless no-ops outside a paused session (Continue/Step) or
        // an idle one (Stop), so no extra guard is needed here.
        if debug_toolbar_outcome.continue_request {
            self.debug_state.continue_();
        }
        if debug_toolbar_outcome.step_over_request {
            self.debug_state.step_over();
        }
        if debug_toolbar_outcome.step_into_request {
            self.debug_state.step_into();
        }
        if debug_toolbar_outcome.step_out_request {
            self.debug_state.step_out();
        }
        if debug_toolbar_outcome.stop_request {
            self.stop_debugging();
        }
    }

    /// Opens the dialogs the menus ask for, and starts an analyzer.
    pub(super) fn answer_settings_requests(&mut self, ctx: &egui::Context, menu_outcome: &menu_bar::MenuBarOutcome) {
        if menu_outcome.open_external_tools_settings_request {
            self.static_analysis.open_settings();
        }
        if menu_outcome.open_lsp_servers_settings_request {
            self.lsp_servers.open_settings(
                &self.lsp_settings,
                self.state.project.as_ref().map(|p| p.root.as_path()),
                &self.state.languages,
            );
        }
        if let Some(index) = menu_outcome.open_runtime_request
            && let Some(handle) = self.state.languages.runtimes().into_iter().nth(index)
        {
            self.runtimes_ui.open_settings(handle.id());
        }
        if menu_outcome.open_extensions_request {
            self.extensions_ui.open();
        }
        if menu_outcome.component_map_request {
            self.component_map.open(ctx, &self.state);
        }
        if menu_outcome.keyboard_shortcuts_request {
            self.keyboard_shortcuts.open();
        }
        if menu_outcome.open_new_project_wizard_request {
            self.new_project_wizard.open(&self.state.languages);
        }
        if let Some(index) = menu_outcome.run_analyzer_request
            && let Some(analyzer) = self.state.languages.analyzers().into_iter().nth(index)
            && let Some(root) = self.state.project.as_ref().map(|p| p.root.clone())
        {
            self.run_analyzer(analyzer, root);
        }
    }

    /// Does what was asked for in the editors: renames, quick fixes, formatting,
    /// places to go to.
    pub(super) fn answer_editors(&mut self, ui: &mut egui::Ui, diff_root: &Option<PathBuf>) {
        // Find references (`PLAN.md` Track 20 Phase 6): a row clicked in
        // `find_references`'s own results popup inside `tabs::show` just
        // above hands its target straight back here, rather than owning
        // `pending_navigation`/`open_path` itself — same cross-tab jump
        // primitive Ctrl+Click uses just below, and already a real byte
        // offset (each `ReferenceHit` resolved its own target file's text
        // once, back when the reply first landed), so no further UTF-16
        // conversion is needed the way `goto_definition`'s own `Target::
        // File` still requires below.
        if let Some((path, byte)) = self.find_references.take_navigation() {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            self.pending_navigation = Some((path, byte));
        }

        // Rename symbol (`PLAN.md` Track 20 Phase 7): a confirmed Enter
        // inside `rename_box`'s own popup (`tabs::show` above) fires the
        // actual request here, against the focused tab's own `Document`
        // — the widget itself has no way to reach that other than
        // through this exact `(char_offset, new_name)` handoff.
        if let Some((char_offset, new_name)) = self.rename_box.take_confirmed()
            && let Some(index) = self.state.active_tab
        {
            self.rename.request(&mut self.state, index, char_offset, &new_name, &mut self.lsp);
        }
        if let Some(Err(err)) = self.rename.poll(ui.ctx(), &mut self.state, &mut self.parsers) {
            crate::errors::report(&mut self.last_error, msg::failed_to_rename(&err));
        }

        let is_trusted = self.trust.is_trusted(self.state.project.as_ref().map(|project| project.root.as_path()));
        if !is_trusted {
            for doc in &mut self.state.open_tabs {
                if doc.format_request == Some(fg_core::FormatRequest::Saved) {
                    doc.format_request = None;
                    self.trust.want();
                }
            }
        }
        self.formatting
            .start_requested(ui.ctx(), &mut self.state, &mut self.lsp, self.indent_settings, &mut self.last_error);
        let saved = self
            .formatting
            .poll(ui.ctx(), &mut self.state, &mut self.parsers, &mut self.last_error, &self.save_options);
        // Changed and saved within this frame: `check_for_saves` never sees
        // such a file unsaved.
        for path in saved {
            if let Some(root) = diff_root.clone() {
                self.diff.run(path, root);
            }
        }

        // Quick-fix intention actions (`PLAN.md` Track 15 Phase 1): a
        // title picked in `code_action_gutter`'s own popup (`tabs::show`
        // above) hands back the offer's already-resolved `WorkspaceEdit`
        // directly — unlike rename, no further request is needed here,
        // just the same shared `workspace_edit::apply` primitive
        // `rename.rs`'s own `apply_reply` uses.
        // An extension's fix rewrites a project file instead.
        let applied = match self.code_action_gutter.take_confirmed() {
            Some(QuickFix::Edit(edit)) => {
                crate::workspace_edit::apply(ui.ctx(), edit, &mut self.state, &mut self.parsers).map(|_| ())
            }
            Some(QuickFix::Text { path, edits }) => {
                let change = |text: &str| fg_extension::apply_save_edits(text, &edits).ok_or_else(|| t().menu.fix_no_longer_fits.to_string());
                self.linting.check_again(&path);
                crate::workspace_edit::rewrite_file(ui.ctx(), &path, &mut self.state, &mut self.parsers, change).map(|_| ())
            }
            Some(QuickFix::AllOfLinter { path, command }) => {
                if let Some(doc) = self.state.open_tabs.iter_mut().find(|doc| doc.path == path) {
                    doc.format_request = Some(fg_core::FormatRequest::Fixes(command));
                }
                Ok(())
            }
            Some(QuickFix::Project { fix, source_file }) => {
                self.apply_project_fix(ui.ctx(), &fix, &source_file).map(|_| ())
            }
            // The picker's own.
            Some(QuickFix::Search(_)) | None => Ok(()),
        };
        if let Err(err) = applied {
            crate::errors::report(&mut self.last_error, msg::failed_to_apply_code_action(&err));
        }

        if self.view_settings.show_linter_problems && !is_trusted {
            self.trust.want();
        }
        self.linting.update(ui.ctx(), &mut self.state, self.view_settings.show_linter_problems && is_trusted, &mut self.last_error);

        // Go to definition (`PLAN.md` Track 20 Phase 4): a Ctrl+Click inside
        // `tabs::show` just above (this frame, or an earlier one still
        // awaiting a reply) may have just resolved. `open_path` first, same
        // "no buffer to convert a server's line/column against until the
        // target file is actually open" shape `build_click` below already
        // has; a `Target::Ready` decompiled-source file needs no such
        // conversion (its own byte offset was already computed against the
        // exact text just written to it) but still gets marked `read_only`
        // — editing a jdt.ls decompilation and expecting Save to do
        // anything meaningful would be actively misleading.
        if let Some(target) = self.goto_definition.poll(&mut self.lsp, diff_root.as_deref()) {
            let is_decompiled = matches!(target, GotoDefinitionTarget::Ready { .. });
            let (path, byte_offset, range) = match target {
                GotoDefinitionTarget::Ready { path, byte_offset }
                | GotoDefinitionTarget::Source { path, byte_offset } => (path, Some(byte_offset), None),
                GotoDefinitionTarget::File { path, range } => (path, None, Some(range)),
            };
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            // Converted only now that `open_path` has run: a target in a
            // file with no tab yet has no buffer to convert against before.
            let byte = byte_offset.or_else(|| {
                let range = range?;
                self.state
                    .open_tabs
                    .iter()
                    .find(|doc| doc.path() == path.as_path())
                    .and_then(|doc| crate::lsp_state::utf16_range_to_bytes(&doc.buffer.to_string(), range))
                    .map(|range| range.start)
            });
            if let Some(byte) = byte {
                self.pending_navigation = Some((path.clone(), byte));
            }
            if is_decompiled && let Some(doc) = self.state.open_tabs.iter_mut().find(|doc| doc.path() == path.as_path())
            {
                crate::goto_definition::mark_virtual_document(doc);
            }
        }
    }
}
