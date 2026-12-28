//! The Run menu.

use fg_core::EditorState;
use fg_extension::DebugAdapterContribution;
use fg_i18n::{msg, t};

use super::MenuBarOutcome;
use crate::keymap::{self, Action};
use crate::panels::command_palette::Command;
use crate::panels::{exception_filters, run_configs};
use crate::style::icons;

/// The Run menu's list of run configurations, where there is more than one: the
/// one picked is what a plain Run or Debug takes. Read from the project's file,
/// a small one, while the menu is open.
fn show_configuration_choice(ui: &mut egui::Ui, state: &mut EditorState) {
    let Some(root) = state.project.as_ref().map(|project| project.root.clone()) else {
        return;
    };
    let configs = fg_core::load_run_configs(&root).unwrap_or_default();
    let chosen = state.chosen_run_configs.get(&root).map(String::as_str);
    let Some(chosen) = fg_core::chosen_run_config(&configs, chosen).filter(|_| configs.len() > 1) else {
        return;
    };
    ui.menu_button(msg::configuration(run_configs::title(&configs[chosen])), |ui| {
        for (index, config) in configs.iter().enumerate() {
            if ui.radio(index == chosen, run_configs::title(config)).clicked() {
                state.chosen_run_configs.insert(root.clone(), config.name.clone());
                ui.close();
            }
        }
    });
}

/// Which exceptions the debugger of the project's build tool pauses on.
/// That debugger, if its classes of exceptions are to be chosen.
fn show_exception_filters(ui: &mut egui::Ui, state: &mut EditorState) -> Option<DebugAdapterContribution> {
    let tool = state.project.as_ref().and_then(|project| state.languages.detect_build_tool(&project.root));
    let adapter = tool.and_then(|tool| state.languages.debug_adapter_of(tool.id).cloned())?;
    exception_filters::show(ui, state, &adapter).then_some(adapter)
}

/// What is running, for the Run menu: it says so, and offers nothing that would
/// run beside it.
#[derive(Clone, Copy)]
pub(super) struct Running {
    pub(super) build_running: bool,
    pub(super) run_running: bool,
    pub(super) test_running: bool,
    pub(super) coverage_running: bool,
    pub(super) docker_build_run_running: bool,
    pub(super) docker_compose_running: bool,
    pub(super) debug_running: bool,
    pub(super) profile_available: bool,
    pub(super) profiling: bool,
}

impl Running {
    fn any(&self) -> bool {
        self.build_running
            || self.run_running
            || self.test_running
            || self.coverage_running
            || self.docker_build_run_running
            || self.docker_compose_running
            || self.debug_running
    }
}

/// Run, Debug and Stop beside the menus, the last of them first: they are laid
/// out from the right.
pub(super) fn show_run_buttons(ui: &mut egui::Ui, state: &EditorState, running: Running, outcome: &mut MenuBarOutcome) {
    let can_start = state.project.is_some() && !running.any();
    let mut button = |icon: char, is_enabled: bool, hint: String| {
        ui.add_enabled(is_enabled, egui::Button::new(icon.to_string())).on_hover_text(hint).clicked()
    };
    outcome.stop_request |= button(icons::STOP, running.any(), keymap::hint(t().common.stop, Action::Stop));
    outcome.debug_request |= button(icons::DEBUG, can_start, keymap::hint(t().menu.debug_project, Command::DebugProject));
    outcome.run_project_request |= button(icons::RUN, can_start, keymap::hint(t().menu.run_project, Command::RunProject));
}

pub(super) fn show_run_menu(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    running: Running,
    outcome: &mut MenuBarOutcome,
) {
    let Running {
        build_running,
        run_running,
        test_running,
        coverage_running,
        docker_build_run_running,
        docker_compose_running,
        debug_running: _,
        profile_available,
        profiling,
    } = running;
    if ui
        .add_enabled(state.project.is_some(), egui::Button::new(t().menu.edit_configurations))
        .clicked()
    {
        outcome.open_run_configs_request = true;
        ui.close();
    }
    show_configuration_choice(ui, state);
    let any_running = running.any();
    if ui
        .add_enabled(
            state.project.is_some() && !any_running,
            egui::Button::new(if build_running {
                t().common.running_build
            } else {
                t().menu.build
            }),
        )
        .clicked()
    {
        outcome.build_request = true;
        ui.close();
    }
    if ui
        .add_enabled(
            state.project.is_some() && !any_running,
            egui::Button::new(if run_running {
                t().common.running_run
            } else {
                t().menu.run_project
            })
            .shortcut_text(keymap::shown(Command::RunProject)),
        )
        .clicked()
    {
        outcome.run_project_request = true;
        ui.close();
    }
    let has_file = state.project.is_some() && state.active_tab.is_some();
    if ui.add_enabled(has_file && !any_running, keymap::menu_button(t().tabs.run_file, Command::RunFile)).clicked() {
        outcome.run_file_request = true;
        ui.close();
    }
    if ui
        .add_enabled(
            state.project.is_some() && !any_running,
            egui::Button::new(if test_running {
                t().common.running_tests
            } else {
                t().menu.run_tests
            }),
        )
        .clicked()
    {
        outcome.run_tests_request = true;
        ui.close();
    }
    if ui
        .add_enabled(
            state.project.is_some() && !any_running,
            egui::Button::new(if coverage_running {
                t().common.running_coverage
            } else {
                t().menu.run_with_coverage
            }),
        )
        .clicked()
    {
        outcome.run_with_coverage_request = true;
        ui.close();
    }
    // Each Docker entry's own enabled-ness additionally requires
    // the file it would act on to actually exist at the project
    // root (`fg_core::has_dockerfile`/`compose_file`) — offering a
    // button that can only ever fail with "no Dockerfile found"
    // would be worse than just not showing it as clickable.
    let docker_root = state.project.as_ref().map(|p| p.root.clone());
    let has_dockerfile = docker_root.as_deref().is_some_and(fg_core::has_dockerfile);
    let has_compose_file = docker_root.as_deref().and_then(fg_core::compose_file).is_some();
    if ui
        .add_enabled(
            has_dockerfile && !any_running,
            egui::Button::new(if docker_build_run_running {
                t().common.running_docker_build
            } else {
                t().menu.docker_build_and_run
            }),
        )
        .clicked()
    {
        outcome.docker_build_run_request = true;
        ui.close();
    }
    if ui
        .add_enabled(
            has_compose_file && !any_running,
            egui::Button::new(if docker_compose_running {
                t().common.running_docker_compose
            } else {
                t().menu.docker_compose_up
            }),
        )
        .clicked()
    {
        outcome.docker_compose_up_request = true;
        ui.close();
    }
    let debug = keymap::menu_button(t().menu.debug_project, Command::DebugProject);
    if ui.add_enabled(state.project.is_some() && !any_running, debug).clicked() {
        outcome.debug_request = true;
        ui.close();
    }
    if ui.add_enabled(any_running, keymap::menu_button(t().common.stop, Action::Stop)).clicked() {
        outcome.stop_request = true;
        ui.close();
    }
    outcome.open_exception_classes_request = show_exception_filters(ui, state);
    // Profiling attaches to the already-launched `java` run, so —
    // unlike the mutually-exclusive Build/Run/Test entries above — it
    // is deliberately *not* gated by `any_running`: a Run being in
    // flight is exactly its precondition. `profile_available` is the
    // caller's own "a `java` run has reached its launched stage and
    // has a PID" answer; `profiling` relabels the entry while a
    // capture is sampling.
    if ui
        .add_enabled(
            profile_available && !profiling,
            egui::Button::new(if profiling {
                t().common.profiling
            } else {
                t().menu.profile
            }),
        )
        .clicked()
    {
        outcome.profile_request = true;
        ui.close();
    }
}
