//! `Ctrl+Shift+P`: every common action by name, with its shortcut.
//!
//! Without it, an action is reachable only if the user already knows which
//! of five menus holds it, or remembers a shortcut nothing ever showed
//! them. The palette is also the honest answer to this app's shortcuts
//! diverging from what people expect elsewhere (`Ctrl+E` for recent files,
//! `Ctrl+Shift+E` for the HTTP route map): a user who types "recent"
//! finds it and learns the key on the way.
//!
//! Commands are deliberately a fixed, hand-picked list rather than a
//! reflection of the menu tree: the menus contain settings toggles and
//! submenus that make no sense as one-shot commands, and a palette that
//! lists everything is as hard to scan as the menus it replaces.

use fg_i18n::t;

use crate::keymap;

/// One thing the palette can do. Executed by `FoxGardenApp`, which owns the
/// state each action touches — the palette itself only chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Save,
    SaveAll,
    CloseTab,
    ReopenClosedTab,
    OpenFolder,
    NewFile,
    NewProject,
    GoToFile,
    RecentFiles,
    NextDiagnostic,
    GoToCounterpart,
    ShowComponents,
    ToggleSidePanel,
    ToggleTerminal,
    ToggleSourceControl,
    ToggleBuildPanel,
    ToggleProblems,
    ToggleTheme,
    MoveToWindow,
    ZenMode,
    Build,
    RunProject,
    DebugProject,
    RunFile,
    DebugFile,
    RunAgain,
    RunTests,
    RunSourceSetTests,
    FoldAll,
    ExpandAll,
    Find,
    Replace,
    FindInFiles,
    FormatDocument,
    FormatSelection,
    SortLines,
    UniqueLines,
}

impl Command {
    /// Every command, in the order the palette lists them with an empty
    /// query: the file/editing ones first, then panels, then the
    /// build/analysis actions.
    pub const ALL: [Command; 37] = [
        Command::Save,
        Command::SaveAll,
        Command::CloseTab,
        Command::ReopenClosedTab,
        Command::GoToFile,
        Command::RecentFiles,
        Command::NextDiagnostic,
        Command::GoToCounterpart,
        Command::ShowComponents,
        Command::Find,
        Command::Replace,
        Command::FindInFiles,
        Command::NewFile,
        Command::OpenFolder,
        Command::NewProject,
        Command::ToggleSidePanel,
        Command::ToggleTerminal,
        Command::ToggleSourceControl,
        Command::ToggleBuildPanel,
        Command::ToggleProblems,
        Command::ToggleTheme,
        Command::MoveToWindow,
        Command::ZenMode,
        Command::Build,
        Command::RunProject,
        Command::DebugProject,
        Command::RunFile,
        Command::DebugFile,
        Command::RunAgain,
        Command::RunTests,
        Command::RunSourceSetTests,
        Command::FoldAll,
        Command::ExpandAll,
        Command::FormatDocument,
        Command::FormatSelection,
        Command::SortLines,
        Command::UniqueLines,
    ];

    /// The command's name, reusing the exact wording of the menu item it
    /// mirrors — the same action must not be called two different things
    /// depending on where it's found.
    pub fn label(self) -> &'static str {
        let strings = t();
        match self {
            Command::Save => strings.common.save,
            Command::SaveAll => strings.tabs.save_all,
            Command::CloseTab => strings.menu.close_tab,
            Command::ReopenClosedTab => strings.menu.reopen_closed_tab,
            Command::OpenFolder => strings.menu.open_folder,
            Command::NewFile => strings.menu.new_file,
            Command::NewProject => strings.menu.new_project,
            Command::GoToFile => strings.palettes.go_to_file,
            Command::RecentFiles => strings.palettes.go_to_recent_file,
            Command::NextDiagnostic => strings.palettes.next_diagnostic,
            Command::GoToCounterpart => strings.palettes.go_to_counterpart,
            Command::ShowComponents => strings.palettes.component_map,
            Command::ToggleSidePanel => strings.menu.side_panel,
            Command::ToggleTerminal => strings.menu.terminal_panel,
            Command::ToggleSourceControl => strings.menu.source_control,
            Command::ToggleBuildPanel => strings.menu.build_output,
            Command::ToggleProblems => strings.dock.problems,
            Command::ToggleTheme => strings.menu.theme,
            Command::MoveToWindow => strings.tabs.move_to_window,
            Command::ZenMode => strings.menu.zen_mode,
            Command::Build => strings.menu.build,
            Command::RunProject => strings.menu.run_project,
            Command::DebugProject => strings.menu.debug_project,
            Command::RunFile => strings.tabs.run_file,
            Command::DebugFile => strings.tabs.debug_file,
            Command::RunAgain => strings.common.run_again,
            Command::RunTests => strings.menu.run_tests,
            Command::RunSourceSetTests => strings.palettes.run_source_set_tests,
            Command::FoldAll => strings.menu.fold_all,
            Command::ExpandAll => strings.menu.expand_all,
            Command::Find => strings.menu.find,
            Command::Replace => strings.menu.replace,
            Command::FindInFiles => strings.menu.find_in_files,
            Command::FormatDocument => strings.menu.format_document,
            Command::FormatSelection => strings.menu.format_selection,
            Command::SortLines => strings.menu.sort_lines,
            Command::UniqueLines => strings.menu.unique_lines,
        }
    }

    /// Whether its keys are answered where the command belongs, which goes by
    /// more than the key: the focus, or what is open. Those of the others are
    /// all answered in one place, `FoxGardenApp::handle_command_keys`.
    pub fn has_own_key_handler(self) -> bool {
        !matches!(
            self,
            Command::CloseTab
                | Command::ShowComponents
                | Command::OpenFolder
                | Command::NewProject
                | Command::ToggleSourceControl
                | Command::ToggleBuildPanel
                | Command::ToggleTheme
                | Command::MoveToWindow
                | Command::Build
                | Command::RunFile
                | Command::DebugFile
                | Command::RunTests
                | Command::RunSourceSetTests
                | Command::FoldAll
                | Command::ExpandAll
                | Command::SortLines
                | Command::UniqueLines
        )
    }
}

#[derive(Default)]
pub struct CommandPaletteState {
    open: bool,
    query: String,
    selected: usize,
}

impl CommandPaletteState {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.query.clear();
        self.selected = 0;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// What the palette can pick: a fixed command, or one of the analyzers an
/// extension contributed (an index into the list `show` was given — they
/// are only known at runtime, so they can't be `Command` variants).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    Command(Command),
    Analyzer(usize),
    /// One of the project's extra tasks (`Registry::project_tasks`), by
    /// index into the list `show` was given.
    Task(usize),
    /// One of the project's run configurations, by index into the list `show`
    /// was given, run or debugged.
    RunConfig { index: usize, debug: bool },
}

/// A run configuration as the palette lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunConfigEntry {
    pub name: String,
    /// A build tool's task only runs.
    pub can_debug: bool,
}

/// Case-insensitive substring match on the command's own name, the same
/// rule the other palettes in this app use.
fn matches(label: &str, query: &str) -> bool {
    query.is_empty() || label.to_lowercase().contains(&query.to_lowercase())
}

/// Every entry in listing order, with its name and shortcut: the fixed
/// commands, with the run configurations right after Debug Project, and the
/// analyzers' "Run <analyzer>" entries and then the project's task labels
/// where the build and analysis actions sit — right after Run Tests.
fn entries(analyzers: &[String], tasks: &[String], configs: &[RunConfigEntry]) -> Vec<(Picked, String, String)> {
    let mut entries = Vec::new();
    for command in Command::ALL {
        entries.push((Picked::Command(command), command.label().to_string(), keymap::shown(command)));
        if command == Command::DebugProject {
            for (index, RunConfigEntry { name, can_debug }) in configs.iter().enumerate() {
                let picked = |debug| Picked::RunConfig { index, debug };
                entries.push((picked(false), fg_i18n::msg::run_configuration(name), String::new()));
                if *can_debug {
                    entries.push((picked(true), fg_i18n::msg::debug_configuration(name), String::new()));
                }
            }
        }
        if command == Command::RunTests {
            for (index, name) in analyzers.iter().enumerate() {
                entries.push((Picked::Analyzer(index), fg_i18n::msg::run_analyzer(name), String::new()));
            }
            for (index, label) in tasks.iter().enumerate() {
                entries.push((Picked::Task(index), label.clone(), String::new()));
            }
        }
    }
    entries
}

/// Draws the palette, returning whichever entry was picked this frame.
/// `analyzers` are the display names of the contributed analyzers, `tasks`
/// the labels of the project's extra tasks, `configs` its run configurations.
pub fn show(
    ui: &egui::Ui,
    state: &mut CommandPaletteState,
    analyzers: &[String],
    tasks: &[String],
    configs: &[RunConfigEntry],
) -> Option<Picked> {
    if !state.open {
        return None;
    }

    let candidates: Vec<(Picked, String, String)> = entries(analyzers, tasks, configs)
        .into_iter()
        .filter(|(_, label, _)| matches(label, &state.query))
        .collect();
    if !candidates.is_empty() {
        state.selected = state.selected.min(candidates.len() - 1);
    }

    let ctx = ui.ctx().clone();
    let mut chosen = None;
    let mut escaped = false;

    egui::Modal::new(egui::Id::new("command_palette")).show(&ctx, |ui| {
        ui.set_min_width(460.0);
        ui.label(t().palettes.run_a_command);

        let response = ui.text_edit_singleline(&mut state.query);
        response.request_focus();

        escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) && !candidates.is_empty() {
            state.selected = (state.selected + 1).min(candidates.len() - 1);
        }
        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            state.selected = state.selected.saturating_sub(1);
        }
        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));

        ui.separator();
        if candidates.is_empty() {
            ui.weak(t().common.no_matches);
        }
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (index, (picked, label, shortcut)) in candidates.iter().enumerate() {
                let is_selected = index == state.selected;
                let response = ui
                    .horizontal(|ui| {
                        let clicked = ui.selectable_label(is_selected, label).clicked();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(shortcut);
                        });
                        clicked
                    })
                    .inner;
                if response || (is_selected && enter_pressed) {
                    chosen = Some(*picked);
                }
            }
        });
    });

    if chosen.is_some() || escaped {
        state.open = false;
    }
    chosen
}

#[cfg(test)]
#[path = "command_palette_test.rs"]
mod command_palette_test;
