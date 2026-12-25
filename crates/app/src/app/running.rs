//! Running, debugging and testing: from a button, a marker, a key or a task.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::RunConfigKind;
use fg_i18n::{msg, t};

use super::FoxGardenApp;
use crate::panels::bottom_dock::BottomTab;
use crate::panels::run_configs::OnlyRun;
use crate::panels::{run_configs, tabs};
use crate::shortcut;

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
        let tool = match &config {
            Some(config) if config.kind == RunConfigKind::Program => languages.tool_to_run(&root, &config.main_class, None),
            Some(config) if config.kind == RunConfigKind::Tests => languages.tool_to_test(&root, &config.tests, None),
            Some(_) => languages.detect_build_tool(&root),
            None => match run_configs::only_run(&self.state, &self.parsers, debug).or_else(|| self.active_script(&root).map(OnlyRun::Program)) {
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
        run_configs::program_of_file(&self.state, &self.parsers, self.state.active_tab?).map(Into::into)
    }

    /// Runs the active file as a program, whatever the project's run
    /// configurations are.
    pub(super) fn run_file(&mut self, ctx: &egui::Context, debug: bool) {
        let program =
            self.state.active_tab.and_then(|index| run_configs::program_of_file(&self.state, &self.parsers, index));
        match program {
            Some(marker) => self.run_marker(ctx, &marker, debug),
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
    /// one (`Registry::tool_to_test`).
    pub(super) fn run_marker(&mut self, ctx: &egui::Context, marker: &syntax::RunMarker, debug: bool) {
        let Some(root) = self.state.project.as_ref().map(|project| project.root.clone()) else {
            return crate::errors::report(&mut self.last_error, t().errors.no_project_open.to_string());
        };
        let extension_id = Some(marker.extension_id.as_ref());
        let entry_point = &marker.target.entry_point;
        let tool = match marker.target.kind {
            fg_extension::RunKind::Main => self.state.languages.tool_to_run(&root, entry_point, extension_id),
            _ => self.state.languages.tool_to_test(&root, entry_point, extension_id),
        };
        match tool {
            Some(tool) => {
                let launch = Launch::Config(self.config_of_marker(&root, &marker.target));
                self.launch(ctx, &root, &tool, launch, debug);
            }
            None => crate::errors::report(&mut self.last_error, crate::errors::no_build_tool(&self.state.languages)),
        }
    }

    /// What a ▶ on `target` runs: the run configuration of that entry point, with
    /// its arguments and variables, else the entry point alone.
    pub(super) fn config_of_marker(&mut self, root: &Path, target: &fg_extension::RunTarget) -> fg_core::RunConfig {
        let configs = fg_core::load_run_configs(root).unwrap_or_else(|err| {
            crate::errors::report(&mut self.last_error, msg::run_configs_unreadable(&err));
            Vec::new()
        });
        let chosen = self.state.chosen_run_configs.get(root).map(String::as_str);
        let kind = match target.kind {
            fg_extension::RunKind::Main => RunConfigKind::Program,
            fg_extension::RunKind::Test | fg_extension::RunKind::SingleTest => RunConfigKind::Tests,
        };
        fg_core::run_config_for(&configs, chosen, kind, &target.entry_point).cloned().unwrap_or_else(|| match kind {
            RunConfigKind::Tests => fg_core::RunConfig::of_tests(&target.label, &target.entry_point),
            _ => fg_core::RunConfig {
                name: target.label.clone(),
                main_class: target.entry_point.clone(),
                ..fg_core::RunConfig::default()
            },
        })
    }

    /// F5, Ctrl+F5, Ctrl+Shift+F5 and Shift+F5, F10, F11 and Shift+F11, as in VS Code. In a
    /// debug session F11 always steps, even while the program runs on: a step
    /// may take longer than the user takes to press it again.
    pub(super) fn handle_run_keys(&mut self, ctx: &egui::Context) {
        let pressed = |key, command: bool, shift: bool| {
            ctx.input(|i| {
                shortcut::pressed(i, key, |held| held.command == command && held.shift == shift && !held.alt)
            })
        };
        let debugging = self.debug_state.is_running();
        if pressed(egui::Key::F5, true, false) {
            self.run_project(ctx, None, false);
        } else if pressed(egui::Key::F5, true, true) {
            self.run_again(ctx, None);
        } else if pressed(egui::Key::F5, false, true) {
            if debugging {
                self.stop_debugging();
            } else {
                self.build_state.stop();
            }
        } else if pressed(egui::Key::F5, false, false) {
            if debugging {
                self.debug_state.continue_();
            } else {
                self.run_project(ctx, None, true);
            }
        } else if pressed(egui::Key::F10, false, false) {
            self.debug_state.step_over();
        } else if debugging && pressed(egui::Key::F11, false, false) {
            self.debug_state.step_into();
        } else if pressed(egui::Key::F11, false, true) {
            self.debug_state.step_out();
        }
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
        if debug && matches!(&what, Launch::Config(config) if config.kind == RunConfigKind::Task) {
            return crate::errors::report(&mut self.last_error, t().errors.task_cannot_be_debugged.to_string());
        }
        self.last_launch =
            Some(LastLaunch { root: root.to_path_buf(), tool: tool.clone(), what: what.clone(), debug });
        let debug_port = if debug {
            // A second request restarts, the way running again does.
            self.debug_state.stop();
            let ctx = ctx.clone();
            let wake = std::sync::Arc::new(move || ctx.request_repaint());
            let files = self.state.project.as_ref().map(|project| crate::debug_state::files_to_stand_in_for(project, &self.state.languages, tool));
            match self.debug_state.start(&mut self.lsp, &self.state.languages, tool, root, files.unwrap_or_default(), wake) {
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
            Launch::Task(task) => build.start_task(tool, &task),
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
    pub(super) fn stop_debugging(&mut self) {
        self.debug_state.stop();
        if self.build_state.is_debug_running() {
            self.build_state.stop();
        }
    }
}
