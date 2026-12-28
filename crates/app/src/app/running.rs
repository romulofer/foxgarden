//! Running, debugging and testing: from a button, a marker, a key or a task.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::RunConfigKind;
use fg_i18n::{msg, t};

use super::FoxGardenApp;
use crate::debug_state::ToDebug;
use crate::panels::bottom_dock::BottomTab;
use crate::panels::run_configs::OnlyRun;
use crate::panels::{run_configs, tabs};
use crate::keymap::{self, Action};
use crate::panels::command_palette::Command;

/// What a run in the build panel starts.
#[derive(Clone)]
pub(super) enum Launch {
    /// A run configuration, or what a ▶ or the Run menu runs without one.
    Config(fg_core::RunConfig),
    /// One of the project's extra tasks.
    Task(fg_extension::ProjectTaskHandle),
}

impl Launch {
    /// The tests `filter` names, which failed in this run: with its variables
    /// and VM arguments.
    pub(super) fn of_failed_tests(self, filter: String) -> Self {
        let (env, vm_args) = match self {
            Launch::Config(config) => (config.env, config.vm_args),
            Launch::Task(_) => Default::default(),
        };
        Launch::Config(fg_core::RunConfig { env, vm_args, ..fg_core::RunConfig::of_tests("", filter) })
    }
}

/// The last `Launch`, to be started once more.
#[derive(Clone)]
pub(super) struct LastLaunch {
    root: PathBuf,
    pub(super) tool: fg_extension::BuildToolHandle,
    pub(super) what: Launch,
    debug: bool,
}

impl FoxGardenApp {
    /// Runs the tests the active file's source set covers.
    pub(super) fn run_source_set_tests(&mut self, ctx: &egui::Context) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(path) = self.state.active_tab.and_then(|i| self.state.open_tabs.get(i)).map(|d| d.path.clone()) else {
            return;
        };
        match self.state.languages.file_task(&root, &path) {
            Some(task) => self.run_project_task(ctx, &task),
            None => self.toasts.push(t().palettes.no_source_set_tests.to_string()),
        }
    }

    /// Runs one of the project's extra tasks in the build panel, its output
    /// read by the project's build tool.
    pub(super) fn run_project_task(&mut self, ctx: &egui::Context, task: &fg_extension::ProjectTaskHandle) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let Some(tool) = self.state.languages.detect_build_tool(&root) else {
            crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages));
            return;
        };
        self.launch(ctx, &root, &tool, Launch::Task(task.clone()), false);
    }

    /// Whether anything of this project was run that can be run again.
    pub(super) fn can_run_again(&self) -> bool {
        let root = self.state.project.as_ref().map(|project| &project.root);
        self.last_launch.as_ref().is_some_and(|last| Some(&last.root) == root)
    }

    /// Starts what was run last once more, or only the tests `failed` names of
    /// it. It goes by its run configuration as that is now.
    pub(super) fn run_again(&mut self, ctx: &egui::Context, failed: Option<String>) {
        if !self.can_run_again() {
            return;
        }
        let Some(LastLaunch { root, tool, mut what, debug }) = self.last_launch.clone() else {
            return;
        };
        if let Launch::Config(config) = &mut what {
            let saved = fg_core::load_run_configs(&root).unwrap_or_default();
            let same = |other: &&fg_core::RunConfig| {
                other.name == config.name && other.kind == config.kind && other.target() == config.target()
            };
            if let Some(current) = saved.iter().find(same) {
                *config = current.clone();
            }
        }
        if let Some(filter) = failed {
            what = what.of_failed_tests(filter);
        }
        self.launch(ctx, &root, &tool, what, debug);
    }

    /// Saves every dirty tab, not just the one being run: the build compiles
    /// what's on disk, and a `main` that calls a class edited in another tab
    /// would otherwise silently run against the last-saved version of it. Same
    /// "Run saves your work" behavior IntelliJ has.
    pub(super) fn save_before_build(&mut self, ctx: &egui::Context) {
        tabs::save_all_dirty_tabs(
            ctx,
            &mut self.state,
            &mut self.parsers,
            &mut self.last_error,
            &HashSet::new(),
            &self.save_options,
        );
    }

    /// Runs the project, under the debugger when `debug`: by the run
    /// configuration `name`, which is the chosen one from then on, else by the
    /// one chosen before. A project without any runs what it declares itself
    /// (`Extension::run_tasks`), else its only entry point. An
    /// extension may run it with a tool other than the project's
    /// (`Registry::tool_to_run`).
    pub(super) fn run_project(&mut self, ctx: &egui::Context, name: Option<String>, debug: bool) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let configs = match fg_core::load_run_configs(&root) {
            Ok(configs) => configs,
            Err(err) => return crate::errors::report(&mut self.last_error, msg::run_configs_unreadable(&err)),
        };
        if let Some(name) = name {
            self.state.chosen_run_configs.insert(root.clone(), name);
        }
        let chosen = self.state.chosen_run_configs.get(&root).map(String::as_str);
        let mut config = fg_core::chosen_run_config(&configs, chosen).map(|index| configs[index].clone());
        let languages = &self.state.languages;
        let program_first = debug && !languages.detect_build_tool(&root).is_some_and(|tool| tool.debugs_tasks(&root));
        let tool = match &config {
            Some(config) if config.kind == RunConfigKind::Program => languages.tool_to_run(&root, &config.main_class, None),
            Some(config) if config.kind == RunConfigKind::Tests => languages.tool_to_test(&root, &config.tests, None),
            Some(_) => languages.detect_build_tool(&root),
            None => match run_configs::only_run(&self.state, &self.parsers, program_first).or_else(|| self.active_script(&root).map(OnlyRun::Program)) {
                Some(OnlyRun::Program(only)) => {
                    config = Some(only.to_config());
                    languages.tool_to_run(&root, &only.main_class, Some(&only.extension_id))
                }
                Some(OnlyRun::Task(task)) => {
                    config = Some(task);
                    languages.detect_build_tool(&root)
                }
                None => languages.detect_build_tool(&root),
            },
        };
        match (tool, config) {
            (Some(tool), Some(config)) => self.launch(ctx, &root, &tool, Launch::Config(config), debug),
            (Some(_), None) => crate::errors::report(&mut self.last_error, t().errors.no_run_config.to_string()),
            (None, _) => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
        }
    }

    /// The active file, in a folder that is no project of any tool: a script by
    /// itself, which a plain Run runs even where it holds no entry point.
    fn active_script(&self, root: &Path) -> Option<run_configs::EntryPoint> {
        if self.state.languages.detect_build_tool(root).is_some() {
            return None;
        }
        let index = self.state.active_tab?;
        let program = run_configs::program_of_file(&self.state, &self.parsers, index)?;
        let file = self.state.open_tabs.get(index)?.path().strip_prefix(root).ok().map(Path::to_path_buf);
        Some(run_configs::EntryPoint { file, ..program.into() })
    }

    /// Runs the active file as a program, whatever the project's run
    /// configurations are.
    pub(super) fn run_file(&mut self, ctx: &egui::Context, debug: bool) {
        let program =
            self.state.active_tab.and_then(|index| run_configs::program_of_file(&self.state, &self.parsers, index));
        let file = self.state.active_tab.and_then(|index| self.state.open_tabs.get(index)).map(|doc| doc.path().to_path_buf());
        match program.zip(file) {
            Some((marker, file)) => self.run_marker(ctx, &marker, &file, debug),
            None => crate::errors::report(&mut self.last_error, t().errors.file_does_not_run.to_string()),
        }
    }

    /// Runs an entry point or tests of a file, as a ▶ or a tab's menu asks:
    /// through the same compile-then-launch machinery Run > Run Project uses, by
    /// the run configuration of that entry point where there is one
    /// (`config_of_marker`).
    ///
    /// The build tool is looked up among the marker's own extension's tools
    /// only: the entry point is in that extension's notation, and another
    /// extension's tool claiming the directory first could not launch it. A
    /// program that needs no build runs in a project of any kind
    /// (`Registry::tool_to_run`); tests are the project's own tool's, if it has
    /// one (`Registry::tool_to_test`). An extension may have a task of its own for
    /// what `file` marks (`Registry::target_task`).
    pub(super) fn run_marker(&mut self, ctx: &egui::Context, marker: &syntax::RunMarker, file: &Path, debug: bool) {
        let Some(root) = self.state.project.as_ref().map(|project| project.root.clone()) else {
            return crate::errors::report(&mut self.last_error, t().errors.no_project_open.to_string());
        };
        if marker.target.kind != fg_extension::RunKind::Main
            && let Some(task) = self.state.languages.target_task(&root, file, &marker.target, &marker.extension_id)
        {
            if debug {
                return crate::errors::report(&mut self.last_error, t().errors.task_cannot_be_debugged.to_string());
            }
            return self.run_project_task(ctx, &task);
        }
        let extension_id = Some(marker.extension_id.as_ref());
        let entry_point = &marker.target.entry_point;
        // The build a task is of may be one inside the project.
        let folder = file.parent().unwrap_or(&root);
        let tool = match marker.target.kind {
            fg_extension::RunKind::Main => self.state.languages.tool_to_run(&root, entry_point, extension_id),
            fg_extension::RunKind::Task => self.state.languages.detect_build_tool_of(folder, &marker.extension_id),
            _ => self.state.languages.tool_to_test(&root, entry_point, extension_id),
        };
        match tool {
            Some(tool) => {
                let mut config = self.config_of_marker(&root, &marker.target, file);
                if config.kind == RunConfigKind::Task {
                    let relative = folder.strip_prefix(&root).unwrap_or(folder);
                    config.working_dir = (!relative.as_os_str().is_empty()).then(|| relative.to_path_buf());
                }
                let launch = Launch::Config(config);
                self.launch(ctx, &root, &tool, launch, debug);
            }
            None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
        }
    }

    /// What a ▶ on `target` runs: the run configuration of that entry point, with
    /// its arguments and variables, else the entry point alone.
    pub(super) fn config_of_marker(&mut self, root: &Path, target: &fg_extension::RunTarget, file: &Path) -> fg_core::RunConfig {
        let file = file.strip_prefix(root).unwrap_or(file).to_path_buf();
        let mut configs = fg_core::load_run_configs(root).unwrap_or_else(|err| {
            crate::errors::report(&mut self.last_error, msg::run_configs_unreadable(&err));
            Vec::new()
        });
        configs.retain(|config| config.may_be_of(&file));
        let chosen = self.state.chosen_run_configs.get(root).map(String::as_str);
        let kind = match target.kind {
            fg_extension::RunKind::Main => RunConfigKind::Program,
            fg_extension::RunKind::Test | fg_extension::RunKind::SingleTest => RunConfigKind::Tests,
            fg_extension::RunKind::Task => {
                return fg_core::RunConfig {
                    name: target.label.clone(),
                    kind: RunConfigKind::Task,
                    task: target.entry_point.clone(),
                    ..fg_core::RunConfig::default()
                };
            }
        };
        let mut config = fg_core::run_config_for(&configs, chosen, kind, &target.entry_point).cloned().unwrap_or_else(|| match kind {
            RunConfigKind::Tests => fg_core::RunConfig::of_tests(&target.label, &target.entry_point),
            _ => fg_core::RunConfig {
                name: target.label.clone(),
                main_class: target.entry_point.clone(),
                ..fg_core::RunConfig::default()
            },
        });
        config.file = Some(file);
        config
    }

    /// F5, Ctrl+F5, Ctrl+Shift+F5 and Shift+F5, F10, F11 and Shift+F11, as in VS Code. In a
    /// debug session F11 always steps, even while the program runs on: a step
    /// may take longer than the user takes to press it again.
    pub(super) fn handle_run_keys(&mut self, ctx: &egui::Context) {
        let pressed = |action: Action| ctx.input(|i| keymap::pressed(i, action));
        let debugging = self.debug_state.is_running();
        // The steps go first: their keys may be another command's otherwise.
        if debugging && pressed(Action::StepOver) {
            self.debug_state.step_over();
        } else if debugging && pressed(Action::StepInto) {
            self.debug_state.step_into();
        } else if debugging && pressed(Action::StepOut) {
            self.debug_state.step_out();
        } else if pressed(Command::RunProject.into()) {
            self.run_project(ctx, None, false);
        } else if pressed(Command::RunAgain.into()) {
            self.run_again(ctx, None);
        } else if pressed(Action::Stop) {
            self.stop_running();
        } else if pressed(Command::DebugProject.into()) {
            if debugging {
                self.debug_state.continue_();
            } else {
                self.run_project(ctx, None, true);
            }
        }
    }

    /// The program of the debugger for what `tool` runs, where that is one that is
    /// downloaded. An error is the one to install first.
    fn debugger_of(&self, tool: &fg_extension::BuildToolHandle) -> Result<Option<PathBuf>, Box<fg_extension::ArchivedTool>> {
        let adapter = self.state.languages.debug_adapter_of(tool.id);
        let Some(archived) = adapter.and_then(|adapter| adapter.archived_tool()) else { return Ok(None) };
        self.archived_tools.installed_launcher(archived).map(Some).ok_or_else(|| Box::new(archived.clone()))
    }

    /// Runs `what` in the build panel, under the debugger when `debug`.
    pub(super) fn launch(
        &mut self,
        ctx: &egui::Context,
        root: &Path,
        tool: &fg_extension::BuildToolHandle,
        what: Launch,
        debug: bool,
    ) {
        if debug && matches!(&what, Launch::Config(config) if config.kind == RunConfigKind::Task) && !tool.debugs_tasks(root) {
            return crate::errors::report(&mut self.last_error, t().errors.task_cannot_be_debugged.to_string());
        }
        // The user runs it, so what it brings along may run by itself too.
        self.trust.trust(root);
        self.last_launch =
            Some(LastLaunch { root: root.to_path_buf(), tool: tool.clone(), what: what.clone(), debug });
        let debug_port = if debug {
            // A second request restarts, the way running again does.
            self.debug_state.stop();
            let ctx = ctx.clone();
            let wake = std::sync::Arc::new(move || ctx.request_repaint());
            let files = self.state.project.as_ref().map(|project| crate::debug_state::files_to_stand_in_for(project, &self.state.languages, tool));
            let file = match &what {
                Launch::Config(config) => config.file.as_ref().map(|file| root.join(file)),
                Launch::Task(_) => None,
            };
            let launcher = match self.debugger_of(tool) {
                Ok(launcher) => launcher,
                Err(tool) => {
                    self.toasts.push_progress(msg::debugger_installing(&tool.display_name));
                    if !self.archived_tools.installing() {
                        self.archived_tools.install(*tool);
                    }
                    return;
                }
            };
            let what = ToDebug { tool, root, files: files.unwrap_or_default(), file, launcher, wake };
            match self.debug_state.start(&mut self.lsp, &self.state.languages, what) {
                Ok(port) => Some(port),
                Err(err) => return crate::errors::report(&mut self.last_error, err),
            }
        } else {
            None
        };
        self.save_before_build(ctx);
        let build = &mut self.build_state;
        let started = match what {
            Launch::Config(config) => build.start_config(root, tool, config, debug_port),
            Launch::Task(mut task) => {
                task.task.command = self.state.languages.with_project_settings(root, task.task.command);
                build.start_task(tool, &task)
            }
        };
        match started {
            Ok(()) => self.bottom_dock.open_tab(BottomTab::Build),
            Err(err) => {
                self.debug_state.stop();
                crate::errors::report(&mut self.last_error, msg::failed_to_start_build(&err.to_string()));
            }
        }
    }

    /// Ends the debug session and the program it was for.
    /// Ends whatever was built, run or debugged.
    pub(super) fn stop_running(&mut self) {
        if self.debug_state.is_running() {
            self.stop_debugging();
        } else {
            self.build_state.stop();
        }
    }

    pub(super) fn stop_debugging(&mut self) {
        self.debug_state.stop();
        if self.build_state.is_debug_running() {
            self.build_state.stop();
        }
    }
}
