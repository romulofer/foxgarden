//! What one frame paints: the panels around the editors, the editors, the
//! dialogs over them.

use std::path::PathBuf;

use fg_core::RunConfigKind;
use fg_i18n::msg;

use super::FoxGardenApp;
use crate::app::files::{open_path, show_external_change_banner};
use crate::debug_state;
use crate::panels::bottom_dock::BottomTab;
use crate::panels::build_panel::BuildPanelAction;
use crate::panels::{
    bottom_dock, build_panel, debug_panel, debug_toolbar, exception_classes, exception_filters,
    extensions as extensions_ui, git_stage, go_to_file, http_routes, lsp_servers, menu_bar, new_project,
    project_settings as project_settings_ui, quick_switcher, run_configs, runtimes as runtimes_ui, side_panel,
    static_analysis, status_bar, tabs, terminal_panel,
};

/// What was asked for in the panels in one frame, done once all is painted.
pub(super) struct PanelRequests {
    pub(super) outcome: side_panel::SidePanelOutcome,
    pub(super) terminal_outcome: terminal_panel::TerminalPanelOutcome,
    pub(super) build_click: Option<BuildPanelAction>,
    pub(super) debug_click: Option<debug_state::SourceLocation>,
    pub(super) search_action: Option<crate::panels::search_panel::SearchAction>,
    pub(super) problem_click: Option<crate::panels::problems::ProblemClick>,
}

impl FoxGardenApp {
    /// Whether something was picked in the command palette. What a menu can ask
    /// for too goes into `menu_outcome`.
    pub(super) fn show_command_palette(&mut self, ui: &mut egui::Ui, menu_outcome: &mut menu_bar::MenuBarOutcome) -> bool {
        // Drawn before the panels so a command picked this frame is acted
        // on by the very same code paths the menus feed, rather than a
        // frame later.
        let analyzers = self.state.languages.analyzers();
        let analyzer_names: Vec<String> = analyzers.iter().map(|a| a.display_name().to_string()).collect();
        if !self.command_palette.is_open() {
            self.palette_tasks = None;
        } else if self.palette_tasks.is_none() {
            self.palette_tasks = Some(
                self.state
                    .project
                    .as_ref()
                    .map(|project| self.state.languages.project_tasks(&project.root))
                    .unwrap_or_default(),
            );
            let root = self.state.project.as_ref().map(|project| project.root.as_path());
            let configs = root.map(|root| fg_core::load_run_configs(root).unwrap_or_default());
            self.palette_run_configs = configs.filter(|configs| configs.len() > 1).unwrap_or_default();
        }
        let task_labels: Vec<String> = self
            .palette_tasks
            .iter()
            .flatten()
            .map(|task| task.task.label.clone())
            .collect();
        let run_configs: Vec<crate::panels::command_palette::RunConfigEntry> = self
            .palette_run_configs
            .iter()
            .map(|config| crate::panels::command_palette::RunConfigEntry {
                name: run_configs::title(config).to_string(),
                can_debug: config.kind != RunConfigKind::Task,
            })
            .collect();
        let picked = crate::panels::command_palette::show(
            ui,
            &mut self.command_palette,
            &analyzer_names,
            &task_labels,
            &run_configs,
        );
        match picked {
            Some(crate::panels::command_palette::Picked::Command(command)) => {
                self.run_command(ui.ctx(), command, menu_outcome);
            }
            Some(crate::panels::command_palette::Picked::Analyzer(index)) => {
                menu_outcome.run_analyzer_request = Some(index);
            }
            Some(crate::panels::command_palette::Picked::Task(index)) => {
                if let Some(task) = self.palette_tasks.as_ref().and_then(|tasks| tasks.get(index)).cloned() {
                    self.run_project_task(ui.ctx(), &task);
                }
            }
            Some(crate::panels::command_palette::Picked::RunConfig { index, debug }) => {
                let name = self.palette_run_configs.get(index).map(|config| config.name.clone());
                self.run_project(ui.ctx(), name, debug);
            }
            None => {}
        }
        picked.is_some()
    }

    /// Everything around the editors, from the menu bar to the status bar. What
    /// was asked for there is done by `answer_panels`, once all is painted.
    pub(super) fn show_panels(
        &mut self,
        ui: &mut egui::Ui,
        menu_outcome: &mut menu_bar::MenuBarOutcome,
        is_picked: bool,
        can_run_again: bool,
        source_control_was_visible: bool,
        diff_root: &Option<PathBuf>,
    ) -> (PanelRequests, debug_toolbar::DebugToolbarOutcome) {
        let mut outcome = side_panel::SidePanelOutcome::default();
        let mut terminal_outcome = terminal_panel::TerminalPanelOutcome::default();
        let mut debug_toolbar_outcome = debug_toolbar::DebugToolbarOutcome::default();
        // Set by `build_panel::show` the frame something in it is clicked. A
        // compiler-error row is resolved into `pending_navigation` further down,
        // once `open_path` has made the target file's real buffer available
        // to convert its line/column into a byte offset (see that call
        // site's own comment).
        let mut build_click: Option<BuildPanelAction> = None;
        // Set by `debug_panel::show` the frame a clickable call-stack frame
        // row is clicked (`PLAN.md` Track 23 Phase 3) — resolved the same
        // way `build_click` is below, just with an already-0-indexed line
        // (`debug_state::SourceLocation::line`) instead of a compiler's
        // 1-based one, so no `line_col_to_byte` column argument is needed.
        let mut debug_click: Option<debug_state::SourceLocation> = None;
        let mut search_action: Option<crate::panels::search_panel::SearchAction> = None;
        let mut problem_click: Option<crate::panels::problems::ProblemClick> = None;
        let analyzers = self.state.languages.analyzers();
        let runtime_names: Vec<String> = self
            .state
            .languages
            .runtimes()
            .iter()
            .map(|runtime| runtime.display_name().to_string())
            .collect();
        let save_actions = self.state.languages.save_actions().to_vec();
        // Compared against `self.ui_scale` right after `menu_bar::show`
        // returns, to tell "the Accessibility dialog's slider moved" (which
        // has to be pushed into egui) apart from "egui's own Ctrl+= moved
        // it" (already applied, and adopted at the top of this function).
        let ui_scale_before_menu = self.ui_scale;
        if let Some(folder) = self.side_panel.picked_folder()
            && let Err(err) = self.state.open_project(folder)
        {
            crate::errors::report(&mut self.last_error, msg::failed_to_open_project(&err.to_string()));
        }
        if !self.zen_mode {
            let of_menu = egui::Panel::top("menu_bar")
                .show(ui, |ui| {
                    menu_bar::show(
                        ui,
                        &mut self.state,
                        &mut self.side_panel,
                        &mut self.parsers,
                        &mut self.pending_close,
                        &mut self.menu_bar,
                        &mut self.editor_font,
                        &mut self.font_size,
                        &mut self.dark_mode,
                        &mut self.ui_scale,
                        &mut self.indent_settings,
                        &mut self.view_settings,
                        &mut self.auto_save_settings,
                        &mut self.save_options,
                        &mut self.zen_mode,
                        &mut self.side_panel_visible,
                        &mut self.bottom_dock,
                        &mut self.source_control_visible,
                        &mut self.last_error,
                        &mut self.custom_templates,
                        &analyzers
                            .iter()
                            .map(|analyzer| menu_bar::AnalyzerEntry {
                                name: analyzer.display_name().to_string(),
                                running: self.static_analysis.running(analyzer.id()),
                            })
                            .collect::<Vec<_>>(),
                        &runtime_names,
                        &save_actions,
                        self.build_state.is_build_running(),
                        self.build_state.is_run_running(),
                        self.build_state.is_test_running(),
                        self.build_state.is_coverage_running(),
                        self.build_state.is_docker_build_run_running(),
                        self.build_state.is_docker_compose_running(),
                        self.debug_state.is_running(),
                        self.build_state.run_pid().is_some(),
                        self.profiler_state.is_capturing(),
                    )
                })
                .inner;
            // A command picked in the palette this frame stands.
            if !is_picked {
                *menu_outcome = of_menu;
            }
            for command in std::mem::take(&mut menu_outcome.commands) {
                self.run_command(ui.ctx(), command, menu_outcome);
            }
            if menu_outcome.open_command_palette_request {
                self.command_palette.toggle();
            }

            if (self.ui_scale - ui_scale_before_menu).abs() > f32::EPSILON {
                ui.ctx().set_zoom_factor(self.ui_scale);
            }

            // Shown exactly while a debug session is live (`PLAN.md` Track
            // 23 Phase 2) — not a `View`-menu-toggled dock like the build/
            // terminal panels below, since its whole purpose is 1:1 tied to
            // `self.debug_state` actually running.
            if self.debug_state.is_running() {
                egui::Panel::top("debug_toolbar").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        debug_toolbar_outcome = debug_toolbar::show(ui, self.debug_state.is_paused());
                        if let Some(adapter) = self.debug_state.adapter()
                            && exception_filters::show(ui, &mut self.state, adapter)
                        {
                            self.exception_classes.open(adapter.clone());
                        }
                    });
                });
            }

            // Same "tied 1:1 to a live session" visibility rule as the
            // toolbar above (`PLAN.md` Track 23 Phase 3) — see `debug_panel`'s
            // own header for why this isn't a `View`-menu-toggled dock.
            if self.debug_state.is_running() {
                egui::Panel::right("debug_panel")
                    .resizable(true)
                    .min_size(200.0)
                    .default_size(280.0)
                    .show(ui, |ui| {
                        let root = self.state.project.as_ref().map(|project| project.root.clone()).unwrap_or_default();
                        let watches = self.state.watches.entry(root).or_default();
                        debug_click = debug_panel::show(ui, &mut self.debug_state, &mut self.expression_inputs, watches);
                    });
            }

            // Added before every other bottom/side panel so it spans the
            // full window width along the very bottom edge, underneath the
            // project tree and the terminal both — egui gives each panel
            // the outermost strip of whatever space is left when it's
            // added, so anything registered earlier would push the bar
            // inward. Hidden in zen mode along with the rest of the chrome.
            //
            // What it reports is gathered here rather than after this
            // frame's own polls further down: a job that finished this
            // frame therefore stays on the bar for one more frame (~16ms),
            // exactly as the Tools menu's own "Running Checkstyle…" label
            // already does, and one frame of staleness is invisible next to
            // jobs that run for seconds or minutes.
            let work = status_bar::BackgroundWork::gather(
                &self.lsp,
                &self.lsp_servers,
                &self.static_analysis,
                &analyzers,
                &self.config_properties,
                &self.git_stage,
                &self.diff,
                &self.debug_state,
                &self.build_state,
            );
            let has_failed = self.build_state.has_failed();
            let activities = status_bar::activities(&work);
            let document_status = self.document_status(ui.ctx());
            let clicked = egui::Panel::bottom("status_bar")
                .show(ui, |ui| status_bar::show(ui, &activities, has_failed, document_status.as_ref(), self.bottom_dock.is_open()))
                .inner;
            match clicked {
                Some(status_bar::StatusClick::BottomPanel) => self.bottom_dock.toggle_open(),
                Some(status_bar::StatusClick::Problems) => self.bottom_dock.toggle(BottomTab::Problems),
                Some(status_bar::StatusClick::Build) => self.bottom_dock.open_tab(BottomTab::Build),
                None => {}
            }

            if self.side_panel_visible {
                let no_roots = crate::lsp_state::ServerRoots::default();
                let (server_roots, problems) = match self.state.project.as_ref() {
                    Some(project) => self.lsp.tree_marks(&project.root, &self.state.languages),
                    None => (&no_roots, self.lsp.problems()),
                };
                let panel_response = egui::Panel::left("project_panel")
                    .default_size(self.side_panel_width)
                    .show(ui, |ui| side_panel::show(ui, &mut self.state, &mut self.side_panel, server_roots, problems));
                // Tracks a live drag, not just the size at the frame the
                // resize handle is released — so `self.side_panel_width`
                // (what `save()` persists) always reflects exactly what's on
                // screen.
                self.side_panel_width = panel_response.response.rect.width();
                outcome = panel_response.inner;
            }

            // One dock, one tab strip, one panel height — the three panels
            // below used to be three stacked `egui::Panel::bottom`s with a
            // visibility flag each (see `panels::bottom_dock`'s own header
            // for why that went). The strip is drawn first inside the panel
            // and can change `self.bottom_dock` in the same frame, so the
            // content below it renders whatever tab this frame's own click
            // selected rather than lagging a frame behind.
            if self.bottom_dock.is_open() {
                bottom_dock::panel(ui).show(ui, |ui| {
                    let tab = bottom_dock::show_tabs(ui, &mut self.bottom_dock);
                    bottom_dock::show_content(ui, self.bottom_dock, |ui| match tab {
                        BottomTab::Terminal => {
                            terminal_outcome = terminal_panel::show(
                                ui,
                                &mut self.state,
                                &mut self.terminal_sessions,
                                self.bottom_dock.font,
                                self.bottom_dock.font_size,
                                self.dark_mode,
                                self.view_settings.cursor_blink,
                            );
                        }
                        BottomTab::Build => {
                            build_click = build_panel::show(ui, &mut self.build_state, can_run_again);
                        }
                        BottomTab::Profiler => {
                            crate::panels::profiler_panel::show(ui, &self.profiler_state, &mut self.flame_graph);
                        }
                        BottomTab::Search => {
                            search_action = crate::panels::search_panel::show(ui, &mut self.search_panel, &self.state);
                        }
                        BottomTab::Problems => {
                            problem_click =
                                crate::panels::problems::show(ui, &mut self.problems_panel, &self.state, self.lsp.problems());
                        }
                    });
                });
            }

            if self.source_control_visible
                && let Some(root) = diff_root.clone()
            {
                if !source_control_was_visible {
                    self.git_stage.refresh(root.clone());
                    self.git_stage.load_committer_first_name(&root);
                }
                egui::Panel::right("source_control_panel")
                    .resizable(true)
                    .default_size(280.0)
                    .show(ui, |ui| {
                        git_stage::show(
                            ui,
                            &mut self.git_stage,
                            &root,
                            self.editor_font,
                            self.font_size,
                            self.dark_mode,
                        );
                    });
            }
        }
        let asked = PanelRequests { outcome, terminal_outcome, build_click, debug_click, search_action, problem_click };
        (asked, debug_toolbar_outcome)
    }

    /// The tabs with their editors, and what was asked for in their gutters.
    pub(super) fn show_editors(
        &mut self,
        ui: &mut egui::Ui,
        mut menu_outcome: menu_bar::MenuBarOutcome,
        jump_target: Option<(PathBuf, usize)>,
    ) {
        // A tab's "Reveal in Tree", raised inside `tabs::show` below and
        // applied to the side panel on the next frame (the panel is drawn
        // before the tab bar, so this frame's own tree is already laid out
        // by the time the request exists).
        let mut reveal_in_tree: Option<PathBuf> = None;
        // Set when the run gutter's ▶ is clicked; acted on below, after the
        // central panel closes, so starting a run borrows `self` freely
        // rather than from inside the editor's own closure.
        let mut run_request: Option<crate::widgets::editor::RunRequest> = None;
        // Set when an expect/actual gutter marker is clicked, to the line it
        // is on; acted on below for the same reason.
        let mut counterpart_request: Option<usize> = None;
        let mut welcome = crate::panels::welcome::WelcomeOutcome::default();
        // Everything but the project already open — reopening that one is
        // not a thing anyone needs offered.
        let recent_to_offer: Vec<PathBuf> = self
            .recent_projects
            .iter()
            .filter(|path| Some(*path) != self.state.project.as_ref().map(|project| &project.root))
            .cloned()
            .collect();
        egui::CentralPanel::default().show(ui, |ui| {
            self.trust.show_question(ui);
            show_external_change_banner(
                ui,
                &mut self.state,
                &mut self.parsers,
                &mut self.external_conflicts,
                &mut self.externally_deleted,
                &mut self.diff,
                &mut self.last_error,
            );
            tabs::show(
                ui,
                &mut self.state,
                &mut self.pending_close,
                &mut self.parsers,
                self.editor_font,
                self.font_size,
                self.indent_settings,
                self.view_settings,
                menu_outcome.generate_request,
                &mut self.generate_dialog,
                menu_outcome.generate_method_request,
                &mut self.generate_method_dialog,
                menu_outcome.override_method_request,
                &mut self.override_method_dialog,
                &mut self.completion,
                &mut self.hover,
                &mut self.parameter_info,
                &mut self.goto_definition,
                &mut self.peek,
                crate::widgets::editor::EditorRequests {
                    case_conversion: menu_outcome.case_conversion_request,
                    sort_lines: menu_outcome.sort_lines_request,
                    unique_lines: menu_outcome.unique_lines_request,
                    doc_comment: menu_outcome.generate_doc_comment_request,
                    fold_all: menu_outcome.fold_all_request,
                    expand_all: menu_outcome.expand_all_request,
                    find: menu_outcome.find_request,
                },
                &mut self.last_error,
                &mut self.pending_editor_input,
                &mut self.cached_clipboard_text,
                jump_target.as_ref().map(|(_, char_offset)| *char_offset),
                &self.custom_templates,
                &mut self.config_properties,
                &mut self.lsp,
                &mut self.find_references,
                &mut self.rename_box,
                &mut self.code_action_gutter,
                &self.debug_state,
                &mut self.file_history,
                self.dark_mode,
                &self.save_options,
                &mut reveal_in_tree,
                &mut welcome,
                &mut run_request,
                &mut counterpart_request,
                &recent_to_offer,
                &mut self.editor_windows,
            );
            // For the next frame, in which the editor has the keyboard again.
            if !menu_outcome.editor_input.is_empty() {
                self.pending_editor_input.append(&mut menu_outcome.editor_input);
                self.pending_focus = self.state.active_tab.and_then(|active| self.state.open_tabs.get(active)).map(|doc| doc.path.clone());
                ui.ctx().request_repaint();
            }
            if welcome.open_folder {
                self.side_panel
                    .open_folder_picker(self.state.project.as_ref().map(|p| p.root.clone()));
            }
            if welcome.new_project {
                self.new_project_wizard.open(&self.state.languages);
            }
            if let Some(path) = welcome.open_recent.take()
                && let Err(err) = self.state.open_project(path)
            {
                crate::errors::report(&mut self.last_error, msg::failed_to_open_project(&err.to_string()));
            }
            if let Some(path) = reveal_in_tree.take() {
                // Handled on the *next* frame by the panel itself: the side
                // panel is drawn before the tab bar, so its tree for this
                // frame is already laid out by the time the request exists.
                self.side_panel.request_reveal(path);
                self.side_panel_visible = true;
            }
        });

        if let Some(line) = counterpart_request.take() {
            self.go_to_counterpart_at(line);
        }
        if let Some(request) = run_request.take() {
            self.run_marker(ui.ctx(), &request.marker, &request.file, request.debug);
        }
    }

    /// The dialogs and pickers over everything else.
    pub(super) fn show_dialogs(&mut self, ui: &mut egui::Ui, diff_root: &Option<PathBuf>) {
        self.keyboard_shortcuts.show(ui);
        if let Some(left) = self.go_to_line.show(ui) {
            self.answer_go_to_line(ui.ctx(), left);
        }
        if let Some(left) = self.type_rename_dialog.show(ui) {
            self.answer_type_rename(ui.ctx(), left);
        }
        if let Some(path) = quick_switcher::show(ui, &self.state, &mut self.quick_switcher) {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path,
            );
        }
        if let Some((path, byte)) = crate::panels::counterparts::show(ui, &mut self.counterparts)
            && let Some(root) = diff_root.clone()
        {
            self.open_counterpart(root, path, byte);
        }
        if let Some(path) = go_to_file::show(ui, &self.state, &mut self.go_to_file) {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path,
            );
        }
        if let Some((path, route)) = http_routes::show(ui, &self.state, &mut self.http_routes) {
            open_path(
                &mut self.state,
                &mut self.parsers,
                &mut self.last_error,
                &mut self.diff,
                diff_root.clone(),
                path.clone(),
            );
            let handler_byte = http_routes::handler_byte_in_open_buffer(&self.state, &path, &route);
            self.pending_navigation = Some((path, handler_byte));
        }
        if let Some((path, byte)) = crate::panels::component_map::show(ui, &mut self.component_map)
            && let Some(root) = diff_root.clone()
        {
            self.open_counterpart(root, path, byte);
        }
        exception_classes::show(ui, &mut self.state, &mut self.exception_classes, &mut self.config_properties);
        if let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) {
            let left_on = run_configs::show(ui, &root, &mut self.run_configs_dialog, &mut self.last_error);
            if let Some(name) = left_on {
                self.state.chosen_run_configs.insert(root.clone(), name);
            }
            let saved = project_settings_ui::show(
                ui,
                &root,
                &mut self.project_settings_ui,
                &self.state.languages.runtimes(),
                &self.runtimes,
            );
            if let Some(Err(err)) = saved {
                crate::errors::report(&mut self.last_error, msg::project_settings_unsaved(&err.to_string()));
            }
        }
        static_analysis::show_settings(
            ui,
            &mut self.static_analysis,
            &mut self.external_tool_paths,
            &self.state.languages.analyzers(),
            &mut self.archived_tools,
            &self.state.languages.archived_tools(),
            self.profiler_state.is_capturing() || self.debug_state.is_running(),
        );
        let uninstalled = lsp_servers::show_settings(ui, &mut self.lsp_servers, &mut self.lsp_settings);
        self.lsp.note_uninstalled(uninstalled);
        runtimes_ui::show_settings(ui, &mut self.runtimes_ui, &self.state.languages.runtimes(), &mut self.runtimes);
        extensions_ui::show(ui, &mut self.extensions_ui);
        let root_of = |state: &fg_core::EditorState| state.project.as_ref().map(|project| project.root.clone());
        let before = root_of(&self.state);
        new_project::show(ui, &mut self.new_project_wizard, &mut self.state);
        // Its files are ours.
        if let Some(created) = root_of(&self.state).filter(|root| before.as_ref() != Some(root)) {
            self.trust.trust(&created);
        }
    }
}
