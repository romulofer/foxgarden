use fg_i18n::t;
use std::path::{Path, PathBuf};

use fg_core::{EditorState, FileKind, FileNode, RunConfig, RunConfigKind};
use fg_extension::RunKind;
use syntax::{IncrementalParser, RunMarker};

use crate::widgets::modal::show_wide_modal;

/// Files read when no open tab has an entry point: enough for an ordinary
/// project's sources, few enough that opening the dialog stays instant on a
/// huge one (the walk only happens on that click).
const MAX_SCANNED_FILES: usize = 400;
/// Entry points kept from that walk.
const MAX_ENTRY_POINTS: usize = 8;

/// Something a new configuration can run: an entry point the run gutter
/// would mark, as `label` (the class) and `main_class` (what is launched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryPoint {
    pub label: String,
    pub main_class: String,
    /// The extension whose build tool launches it.
    pub extension_id: String,
    /// The file it is in, from the project's folder, where one was read for it.
    pub file: Option<PathBuf>,
}

impl EntryPoint {
    /// It, with nothing else said.
    pub fn to_config(&self) -> RunConfig {
        RunConfig {
            name: self.label.clone(),
            main_class: self.main_class.clone(),
            file: self.file.clone(),
            ..RunConfig::default()
        }
    }
}

impl From<RunMarker> for EntryPoint {
    fn from(marker: RunMarker) -> Self {
        EntryPoint {
            label: marker.target.label,
            main_class: marker.target.entry_point,
            extension_id: marker.extension_id.to_string(),
            file: None,
        }
    }
}

/// Tests a configuration can run, as an open file declares them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestChoice {
    /// The file's name, or one of its groups or tests.
    pub label: String,
    /// What the build tool's test run takes.
    pub filter: String,
    /// Stands for its whole file, those after it for a part of it.
    pub is_file: bool,
}

/// Transient state for the Run > Edit Configurations… dialog, owned by the
/// caller across frames. `configs` is loaded from disk (`fg_core::
/// load_run_configs`) once, when the dialog opens (`open`), and written
/// back (`fg_core::save_run_configs`) once, when it closes — every field
/// edit in between just mutates this in-memory copy directly, the same
/// "no explicit save step, the fields themselves are the source of truth
/// while open" shape the side panel's rename field already uses, rather
/// than re-writing the file on every keystroke.
#[derive(Default)]
pub struct RunConfigsDialogState {
    open: bool,
    configs: Vec<RunConfig>,
    selected: usize,
    /// A new environment-variable row being typed, not yet added to the
    /// selected config's `env` list.
    new_env_key: String,
    new_env_value: String,
    /// The working-directory "Browse…" dialog, when one is up — on its own
    /// thread (`crate::folder_picker`) so a portal dialog that takes its
    /// time can't freeze the editor underneath this one.
    working_dir_picker: crate::folder_picker::FolderPicker,
    /// What "New" fills a configuration in from, found when the dialog
    /// opened.
    entry_points: Vec<EntryPoint>,
    /// The build tool's tasks that run the project, for a new task.
    run_tasks: Vec<RunConfig>,
    /// The tasks a configuration can run, by the names the command palette has.
    task_choices: Vec<RunConfig>,
    /// The tests of the open files, when the dialog opened.
    test_choices: Vec<TestChoice>,
}

impl RunConfigsDialogState {
    /// Loads whatever's already saved for `project_root` and opens the
    /// dialog on the one named `chosen`. A saved file that cannot be read leaves the dialog
    /// closed and returns the error: opening on an empty list would save
    /// that empty list over the file on close.
    pub fn open(
        &mut self,
        project_root: &Path,
        entry_points: Vec<EntryPoint>,
        run_tasks: Vec<RunConfig>,
        task_choices: Vec<RunConfig>,
        test_choices: Vec<TestChoice>,
        chosen: Option<&str>,
    ) -> Result<(), String> {
        self.configs = fg_core::load_run_configs(project_root)?;
        self.entry_points = entry_points;
        self.run_tasks = run_tasks;
        self.task_choices = task_choices;
        self.test_choices = test_choices;
        self.selected = fg_core::chosen_run_config(&self.configs, chosen).unwrap_or(0);
        self.new_env_key.clear();
        self.new_env_value.clear();
        self.open = true;
        Ok(())
    }
}

/// Draws the dialog if `state.open`, saving `state.configs` back to
/// `project_root` and closing it once "Close" is clicked or Escape is
/// pressed. Any save failure is reported through `last_error`, same as
/// every other file-writing failure in this app.
///
/// Closed, it returns the name of the configuration it was left on: the one a
/// plain Run takes from then on, whatever it was called before.
pub fn show(
    ui: &egui::Ui,
    project_root: &Path,
    state: &mut RunConfigsDialogState,
    last_error: &mut Option<String>,
) -> Option<String> {
    let mut close_clicked = false;

    let outcome = show_wide_modal(ui, "run_configs_dialog", state.open.then_some(()), |ui, ()| {
        ui.set_min_width(560.0);
        ui.set_max_width(MAX_WIDTH.min(ui.available_width()));
        ui.heading(t().run_configs.heading);

        ui.horizontal(|ui| {
            show_config_list(ui, state);
            ui.separator();
            show_selected_config_fields(ui, project_root, state);
        });

        ui.separator();
        close_clicked = ui.button(t().common.close).clicked();
    });

    let escape_pressed = outcome.is_some_and(|(_, escape)| escape);
    if close_clicked || escape_pressed {
        state.open = false;
        name_the_unnamed(&mut state.configs);
        if let Err(err) = fg_core::save_run_configs(project_root, &state.configs) {
            crate::errors::report(last_error, format!("failed to save run configurations: {err}"));
        }
        return state.configs.get(state.selected).map(|config| config.name.clone());
    }
    None
}

/// What to call `config` in a list.
pub fn title(config: &RunConfig) -> &str {
    let unnamed = match config.kind {
        RunConfigKind::Tests => t().run_configs.all_tests,
        RunConfigKind::Program | RunConfigKind::Task => t().run_configs.unnamed,
    };
    [&config.name, config.target()].into_iter().find(|text| !text.is_empty()).unwrap_or(unnamed)
}

/// Gives each configuration left without a name its title for one: the chosen
/// one is known by its name. One that says nothing at all stays as it is.
fn name_the_unnamed(configs: &mut [RunConfig]) {
    for index in 0..configs.len() {
        let config = &configs[index];
        if config.name.is_empty() && (config.kind == RunConfigKind::Tests || !config.target().is_empty()) {
            configs[index].name = unique_name(configs, title(config));
        }
    }
}

/// Of the whole dialog, where the window has as much: the list and a form with a
/// variable's name and value in a row.
const MAX_WIDTH: f32 = 860.0;

/// Widths of an environment variable's key and value fields. egui's default
/// (`text_edit_width`, 280) made each row two full-width fields side by side,
/// wider than the rest of the dialog.
const ENV_KEY_WIDTH: f32 = 140.0;
const ENV_VALUE_WIDTH: f32 = 220.0;

/// The tests the open files declare, those of the active tab first.
pub fn test_choices(state: &EditorState, parsers: &[Option<IncrementalParser>]) -> Vec<TestChoice> {
    let mut found: Vec<TestChoice> = Vec::new();
    let mut push = |target: fg_extension::RunTarget, is_file| {
        if !found.iter().any(|choice| choice.filter == target.entry_point) {
            found.push(TestChoice { label: target.label, filter: target.entry_point, is_file });
        }
    };
    for (doc, parser) in open_files(state, parsers) {
        let Some(tree) = parser.tree() else { continue };
        let source = doc.buffer.to_string();
        if let Some(file) = syntax::file_test_marker(tree, &source, parser.language(), doc.path()) {
            push(file.target, true);
        }
        for marker in syntax::main_entries(tree, &source, parser.language(), doc.path()) {
            if marker.target.kind != RunKind::Main {
                push(marker.target, false);
            }
        }
    }
    found
}

/// The open tabs of a known language, the active one first.
fn open_files<'a>(
    state: &'a EditorState,
    parsers: &'a [Option<IncrementalParser>],
) -> impl Iterator<Item = (&'a fg_core::Document, &'a IncrementalParser)> {
    let others = (0..state.open_tabs.len()).filter(|index| Some(*index) != state.active_tab);
    let indices = state.active_tab.into_iter().chain(others);
    indices.filter_map(|index| Some((state.open_tabs.get(index)?, parsers.get(index)?.as_ref()?)))
}

/// The entry points "New" can start from: the open tabs' first, then what the
/// extensions know the project to run, else a walk of the project's files for
/// one.
pub fn entry_points(state: &EditorState, parsers: &[Option<IncrementalParser>]) -> Vec<EntryPoint> {
    let mut found = of_open_files(state, parsers);
    for entry in of_the_project(state) {
        if !found.iter().any(|e| e.main_class == entry.main_class) {
            found.push(entry);
        }
    }
    if found.is_empty() { by_reading_files(state) } else { found }
}

/// The program a plain Run starts: the only entry point of the open files, else
/// the only one that the project is known to run, else the only one in its files.
fn only_entry_point(state: &EditorState, parsers: &[Option<IncrementalParser>]) -> Option<EntryPoint> {
    let only = |mut found: Vec<EntryPoint>| (found.len() == 1).then(|| found.remove(0));
    let open = of_open_files(state, parsers);
    let is_any_open = !open.is_empty();
    only(open).or_else(|| only(of_the_project(state))).or_else(|| if is_any_open { None } else { only(by_reading_files(state)) })
}

/// The tasks of the project's build tool that run the project, by what the
/// project itself declares.
pub fn run_tasks(state: &EditorState) -> Vec<RunConfig> {
    let Some(root) = state.project.as_ref().map(|project| &project.root) else { return Vec::new() };
    let tasks = state.languages.detect_build_tool(root).map(|tool| tool.run_tasks(root)).unwrap_or_default();
    tasks
        .into_iter()
        .map(|task| RunConfig {
            name: task.label,
            kind: RunConfigKind::Task,
            task: task.task,
            working_dir: task.dir,
            ..RunConfig::default()
        })
        .collect()
}

/// Every task of the project's build tool that a configuration can be given:
/// [`run_tasks`], then the extra ones an extension offers
/// (`Registry::project_tasks`), such as each target's tests.
pub fn task_choices(state: &EditorState) -> Vec<RunConfig> {
    let mut choices = run_tasks(state);
    let Some(root) = state.project.as_ref().map(|project| &project.root) else { return choices };
    // What the tool is always started with is not the configuration's to say.
    let Some(plain) = state.languages.detect_build_tool(root).and_then(|tool| tool.task_command(root, &[])) else { return choices };
    let offered = state.languages.project_tasks(root).into_iter().map(|handle| handle.task);
    choices.extend(offered.filter(|task| task.command.program == plain.program).map(|task| {
        let own: Vec<&str> = task.command.args.iter().filter(|word| !plain.args.contains(word)).map(String::as_str).collect();
        let cwd = &task.command.cwd;
        RunConfig {
            name: task.label,
            kind: RunConfigKind::Task,
            task: own.join(" "),
            working_dir: (cwd != root).then(|| cwd.strip_prefix(root).unwrap_or(cwd).to_path_buf()),
            ..RunConfig::default()
        }
    }));
    choices
}

/// What a plain Run starts where no configuration says: the only task the
/// project declares to run it, else its only program ([`only_entry_point`]). The
/// program goes first under a debugger that does not debug tasks.
pub fn only_run(state: &EditorState, parsers: &[Option<IncrementalParser>], program_first: bool) -> Option<OnlyRun> {
    let task = || {
        let mut tasks = run_tasks(state);
        (tasks.len() == 1).then(|| OnlyRun::Task(tasks.remove(0)))
    };
    let program = || only_entry_point(state, parsers).map(OnlyRun::Program);
    if program_first { program().or_else(task) } else { task().or_else(program) }
}

/// What [`only_run`] found.
pub enum OnlyRun {
    Program(EntryPoint),
    Task(RunConfig),
}

/// The open file at `index` as a program: by its own entry point, the first
/// where it has more, else as it is, if its language runs files that way. A file
/// of tests is not one. Walks the file's tree, so ask on a click.
pub fn program_of_file(state: &EditorState, parsers: &[Option<IncrementalParser>], index: usize) -> Option<RunMarker> {
    let doc = state.open_tabs.get(index)?;
    let parser = parsers.get(index).and_then(Option::as_ref);
    let marked = parser.and_then(|parser| {
        Some(syntax::main_entries(parser.tree()?, &doc.buffer.to_string(), parser.language(), doc.path()))
    });
    let marked = marked.unwrap_or_default();
    let has_markers = !marked.is_empty();
    if let Some(main) = marked.into_iter().find(|marker| marker.target.kind == RunKind::Main) {
        return Some(main);
    }
    if has_markers {
        return None;
    }
    let (extension_id, target) = state.languages.file_entry_point(&state.project.as_ref()?.root, doc.path())?;
    Some(RunMarker { extension_id: extension_id.into(), target })
}

/// Those of the open tabs, the active one before the others, as their parse
/// trees already stand.
fn of_open_files(state: &EditorState, parsers: &[Option<IncrementalParser>]) -> Vec<EntryPoint> {
    let mut found = Vec::new();
    for (doc, parser) in open_files(state, parsers) {
        if let Some(tree) = parser.tree() {
            let source = doc.buffer.to_string();
            push_mains(&mut found, state, doc.path(), syntax::main_entries(tree, &source, parser.language(), doc.path()));
        }
    }
    found
}

/// Those that no file has to be read for.
fn of_the_project(state: &EditorState) -> Vec<EntryPoint> {
    let Some(project) = &state.project else { return Vec::new() };
    let known = state.languages.project_entry_points(&project.root).into_iter();
    known
        .map(|(extension_id, target)| EntryPoint {
            label: target.label,
            main_class: target.entry_point,
            extension_id: extension_id.to_string(),
            file: None,
        })
        .collect()
}

/// Those a walk of the project's files comes upon. A file is parsed only if its
/// text mentions `main`.
fn by_reading_files(state: &EditorState) -> Vec<EntryPoint> {
    let mut found = Vec::new();
    if let Some(project) = &state.project {
        let mut files = Vec::new();
        source_files(&project.tree, &mut files);
        let mut read = 0;
        for path in files {
            if found.len() >= MAX_ENTRY_POINTS || read >= MAX_SCANNED_FILES {
                break;
            }
            let Some(language) = state.languages.language_for_path(&path).map(|l| fg_core::Language::new(l.static_id))
            else {
                continue;
            };
            read += 1;
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            if !source.contains("main") {
                continue;
            }
            let Some(mut parser) = IncrementalParser::new(language) else {
                continue;
            };
            let tree = parser.parse(&source).clone();
            push_mains(&mut found, state, &path, syntax::main_entries(&tree, &source, language, &path));
        }
    }
    found
}

fn push_mains(found: &mut Vec<EntryPoint>, state: &EditorState, path: &Path, markers: Vec<RunMarker>) {
    let root = state.project.as_ref().map(|project| project.root.as_path());
    let file = root.and_then(|root| path.strip_prefix(root).ok()).map(Path::to_path_buf);
    for marker in markers {
        let is_found = found.iter().any(|e| e.main_class == marker.target.entry_point && e.file == file);
        if marker.target.kind == RunKind::Main && !is_found {
            found.push(EntryPoint { file: file.clone(), ..EntryPoint::from(marker) });
        }
    }
}

/// Every file under `node`, in tree order.
fn source_files(node: &FileNode, out: &mut Vec<PathBuf>) {
    match node.kind {
        FileKind::File => out.push(node.path.clone()),
        FileKind::Dir => node.children.iter().for_each(|child| source_files(child, out)),
    }
}

/// A configuration for "New": the first entry point no configuration runs
/// yet (else the first at all), named after it. Empty when nothing was
/// found. The working directory stays unset, which means the project root.
fn new_config(existing: &[RunConfig], entry_points: &[EntryPoint]) -> RunConfig {
    let unused = entry_points
        .iter()
        .find(|entry| fg_core::run_config_for(existing, None, RunConfigKind::Program, &entry.main_class).is_none());
    let Some(entry) = unused.or(entry_points.first()) else {
        return RunConfig::default();
    };
    RunConfig {
        name: unique_name(existing, &entry.label),
        ..entry.to_config()
    }
}

/// A configuration for "New" of a task: the first of `run_tasks` that no
/// configuration runs yet, else the first at all, else one without a task.
fn new_task_config(existing: &[RunConfig], run_tasks: &[RunConfig]) -> RunConfig {
    let runs = |config: &RunConfig, task: &RunConfig| {
        config.kind == task.kind && config.task == task.task && config.working_dir == task.working_dir
    };
    let unused = run_tasks.iter().find(|task| !existing.iter().any(|config| runs(config, task)));
    match unused.or(run_tasks.first()) {
        Some(task) => RunConfig { name: unique_name(existing, &task.name), ..task.clone() },
        None => RunConfig { kind: RunConfigKind::Task, ..RunConfig::default() },
    }
}

/// `base`, or `base (2)`, `base (3)`, … when a configuration already has it.
fn unique_name(existing: &[RunConfig], base: &str) -> String {
    let taken = |name: &str| existing.iter().any(|config| config.name == name);
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} ({n})"))
        .find(|name| !taken(name))
        .expect("some suffix is free")
}

fn show_config_list(ui: &mut egui::Ui, state: &mut RunConfigsDialogState) {
    ui.vertical(|ui| {
        ui.set_width(160.0);
        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
            for (index, config) in state.configs.iter().enumerate() {
                if ui.selectable_label(index == state.selected, title(config)).clicked() {
                    state.selected = index;
                }
            }
        });

        ui.horizontal(|ui| {
            ui.menu_button(t().run_configs.new, |ui| {
                let made = if ui.button(t().run_configs.program).clicked() {
                    new_config(&state.configs, &state.entry_points)
                } else if ui.button(t().run_configs.tests).clicked() {
                    RunConfig::of_tests(unique_name(&state.configs, t().run_configs.all_tests), "")
                } else if ui.button(t().run_configs.task).clicked() {
                    new_task_config(&state.configs, &state.run_tasks)
                } else {
                    return;
                };
                state.configs.push(made);
                state.selected = state.configs.len() - 1;
                ui.close();
            });
            let has_selection = !state.configs.is_empty();
            if ui
                .add_enabled(has_selection, egui::Button::new(t().run_configs.duplicate))
                .clicked()
            {
                let mut copy = state.configs[state.selected].clone();
                copy.name = unique_name(&state.configs, &copy.name);
                state.configs.insert(state.selected + 1, copy);
                state.selected += 1;
            }
            if ui
                .add_enabled(has_selection, egui::Button::new(t().common.delete))
                .clicked()
            {
                state.configs.remove(state.selected);
                state.selected = state.selected.min(state.configs.len().saturating_sub(1));
            }
        });
    });
}

/// Has `config` run the tests of `choice`, and be called after them unless the
/// user gave it a name of their own.
fn choose_tests(configs: &mut [RunConfig], selected: usize, choices: &[TestChoice], choice: &TestChoice) {
    let config = &configs[selected];
    let before = choices.iter().find(|other| other.filter == config.tests);
    let given = before.map_or(t().run_configs.all_tests, |before| &before.label);
    // `(2)` and so on, where the name was taken.
    let is_given = config.name.strip_prefix(given).is_some_and(|rest| rest.is_empty() || rest.starts_with(" ("));
    let name = (config.name.is_empty() || is_given).then(|| unique_name(configs, &choice.label));
    let config = &mut configs[selected];
    config.name = name.unwrap_or_else(|| std::mem::take(&mut config.name));
    config.tests = choice.filter.clone();
}

/// The menu of the open files' tests. Returns the one picked.
fn show_test_choices<'a>(ui: &mut egui::Ui, choices: &'a [TestChoice]) -> Option<&'a TestChoice> {
    let mut picked = None;
    ui.add_enabled_ui(!choices.is_empty(), |ui| {
        ui.menu_button(t().run_configs.choose_tests, |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for choice in choices {
                    let label = if choice.is_file { choice.label.clone() } else { format!("    {}", choice.label) };
                    if ui.button(label).clicked() {
                        picked = Some(choice);
                        ui.close();
                    }
                }
            });
        });
    })
    .response
    .on_disabled_hover_text(t().run_configs.no_tests_open);
    picked
}

/// Has `config` run `choice`, and be called after it unless the user gave it a
/// name of their own.
fn choose_task(configs: &mut [RunConfig], selected: usize, choices: &[RunConfig], choice: &RunConfig) {
    let config = &configs[selected];
    let is_given = config.name.is_empty()
        || config.name == config.task
        || choices.iter().any(|other| config.name.strip_prefix(&other.name).is_some_and(|rest| rest.is_empty() || rest.starts_with(" (")));
    let name = is_given.then(|| unique_name(configs, &choice.name));
    let config = &mut configs[selected];
    config.name = name.unwrap_or_else(|| std::mem::take(&mut config.name));
    config.task = choice.task.clone();
    config.working_dir = choice.working_dir.clone();
}

/// The menu of the project's tasks. Returns the one picked.
fn show_task_choices<'a>(ui: &mut egui::Ui, choices: &'a [RunConfig]) -> Option<&'a RunConfig> {
    let mut picked = None;
    if !choices.is_empty() {
        ui.menu_button(t().run_configs.choose_tests, |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for choice in choices {
                    if ui.button(&choice.name).clicked() {
                        picked = Some(choice);
                        ui.close();
                    }
                }
            });
        });
    }
    picked
}

fn show_vm_args(ui: &mut egui::Ui, config: &mut RunConfig) {
    ui.label(t().run_configs.vm_args);
    ui.add(egui::TextEdit::singleline(&mut config.vm_args).hint_text(t().run_configs.vm_args_hint));
    ui.end_row();
}

fn show_selected_config_fields(ui: &mut egui::Ui, project_root: &Path, state: &mut RunConfigsDialogState) {
    let mut picked = None;
    let mut picked_task = None;
    let Some(config) = state.configs.get_mut(state.selected) else {
        ui.weak(t().run_configs.empty_hint);
        return;
    };

    ui.vertical(|ui| {
        egui::Grid::new("run_config_fields").num_columns(2).show(ui, |ui| {
            ui.label(t().run_configs.name);
            ui.add(egui::TextEdit::singleline(&mut config.name).hint_text(t().run_configs.name_hint));
            ui.end_row();

            match config.kind {
                RunConfigKind::Program => {
                    ui.label(t().run_configs.main_class);
                    let typed = ui.add(egui::TextEdit::singleline(&mut config.main_class).hint_text(t().run_configs.main_class_hint));
                    if typed.changed() {
                        // Another class is in another file.
                        config.file = None;
                    }
                    ui.end_row();

                    show_vm_args(ui, config);
                    ui.label(t().run_configs.program_args);
                    ui.add(egui::TextEdit::singleline(&mut config.program_args).hint_text(t().run_configs.program_args_hint));
                    ui.end_row();
                }
                RunConfigKind::Tests => {
                    ui.label(t().run_configs.tests);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut config.tests).hint_text(t().run_configs.all_tests));
                        picked = show_test_choices(ui, &state.test_choices);
                    });
                    ui.end_row();
                    show_vm_args(ui, config);
                    // The build tool runs them where the project is.
                    return;
                }
                RunConfigKind::Task => {
                    ui.label(t().run_configs.task);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut config.task).hint_text(t().run_configs.task_hint));
                        picked_task = show_task_choices(ui, &state.task_choices);
                    });
                    ui.end_row();
                }
            }

            ui.label(t().run_configs.working_dir);
            ui.horizontal(|ui| {
                let mut dir_text = config
                    .working_dir
                    .as_ref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                if ui
                    .add(egui::TextEdit::singleline(&mut dir_text).hint_text(format!(
                        "{} ({})",
                        t().run_configs.working_dir_hint,
                        project_root.display()
                    )))
                    .changed()
                {
                    config.working_dir = (!dir_text.is_empty()).then(|| PathBuf::from(&dir_text));
                }
                if ui
                    .add_enabled(
                        !state.working_dir_picker.is_open(),
                        egui::Button::new(t().run_configs.browse),
                    )
                    .clicked()
                {
                    state.working_dir_picker.open(Some(project_root.to_path_buf()));
                }
                if let Some(dir) = state.working_dir_picker.poll() {
                    config.working_dir = Some(dir);
                }
            });
            ui.end_row();
        });

        ui.separator();
        ui.label(t().run_configs.env_vars);
        let mut remove_index = None;
        for (index, (key, value)) in config.env.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(key).desired_width(ENV_KEY_WIDTH));
                ui.label("=");
                ui.add(egui::TextEdit::singleline(value).desired_width(ENV_VALUE_WIDTH));
                if ui.small_button(crate::style::icons::CLOSE.to_string()).clicked() {
                    remove_index = Some(index);
                }
            });
        }
        if let Some(index) = remove_index {
            config.env.remove(index);
        }

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.new_env_key)
                    .hint_text(t().run_configs.env_key_hint)
                    .desired_width(ENV_KEY_WIDTH),
            );
            ui.label("=");
            ui.add(
                egui::TextEdit::singleline(&mut state.new_env_value)
                    .hint_text(t().run_configs.env_value_hint)
                    .desired_width(ENV_VALUE_WIDTH),
            );
            if ui.button(t().run_configs.add).clicked() && !state.new_env_key.is_empty() {
                let key = std::mem::take(&mut state.new_env_key);
                let value = std::mem::take(&mut state.new_env_value);
                config.env.push((key, value));
            }
        });
    });
    if let Some(choice) = picked {
        choose_tests(&mut state.configs, state.selected, &state.test_choices, choice);
    }
    if let Some(choice) = picked_task {
        choose_task(&mut state.configs, state.selected, &state.task_choices, choice);
    }
}

#[cfg(test)]
#[path = "run_configs_test.rs"]
mod run_configs_test;
