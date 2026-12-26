use fg_core::{RunConfig, RunConfigKind};
use fg_i18n::t;

use super::{EntryPoint, TestChoice, choose_tests, name_the_unnamed, new_config, new_task_config, title};

fn entry(label: &str, main_class: &str) -> EntryPoint {
    EntryPoint {
        label: label.to_owned(),
        main_class: main_class.to_owned(),
        extension_id: "spring".to_owned(),
        file: None,
    }
}

fn config(name: &str, main_class: &str) -> RunConfig {
    RunConfig {
        name: name.to_owned(),
        main_class: main_class.to_owned(),
        ..RunConfig::default()
    }
}

#[test]
fn a_new_configuration_runs_the_first_entry_point_found() {
    let made = new_config(&[], &[entry("TaskApp", "com.example.TaskApp")]);
    assert_eq!(made.name, "TaskApp");
    assert_eq!(made.main_class, "com.example.TaskApp");
    assert_eq!(made.working_dir, None, "unset means the project root");
}

#[test]
fn a_new_configuration_prefers_an_entry_point_no_configuration_runs_yet() {
    let existing = [config("TaskApp", "com.example.TaskApp")];
    let entries = [entry("TaskApp", "com.example.TaskApp"), entry("Seeder", "com.example.Seeder")];
    assert_eq!(new_config(&existing, &entries).main_class, "com.example.Seeder");
}

#[test]
fn a_taken_name_gets_a_number() {
    let existing = [config("TaskApp", "com.example.TaskApp"), config("TaskApp (2)", "com.example.TaskApp")];
    let made = new_config(&existing, &[entry("TaskApp", "com.example.TaskApp")]);
    assert_eq!(made.name, "TaskApp (3)");
}

#[test]
fn with_no_entry_point_a_new_configuration_is_empty() {
    assert_eq!(new_config(&[], &[]), RunConfig::default());
}

#[test]
fn chosen_tests_name_the_configuration_until_the_user_does() {
    let choice = |label: &str, filter: &str| TestChoice { label: label.to_owned(), filter: filter.to_owned(), is_file: false };
    let choices = [choice("adds", "a.B#adds"), choice("subtracts", "a.B#subtracts")];
    let mut configs = [RunConfig::of_tests("adds", ""), RunConfig::of_tests(t().run_configs.all_tests, "")];

    choose_tests(&mut configs, 1, &choices, &choices[0]);
    assert_eq!((configs[1].name.as_str(), configs[1].tests.as_str()), ("adds (2)", "a.B#adds"));
    choose_tests(&mut configs, 1, &choices, &choices[1]);
    assert_eq!((configs[1].name.as_str(), configs[1].tests.as_str()), ("subtracts", "a.B#subtracts"));

    configs[1].name = "Slow one".to_owned();
    choose_tests(&mut configs, 1, &choices, &choices[0]);
    assert_eq!((configs[1].name.as_str(), configs[1].tests.as_str()), ("Slow one", "a.B#adds"));
}

/// The chosen one is known by its name, so two may not share an empty one.
#[test]
fn a_configuration_without_a_name_gets_one_of_what_it_runs() {
    let task = |task: &str| RunConfig { kind: RunConfigKind::Task, task: task.to_owned(), ..RunConfig::default() };
    let mut configs = [task("verify"), task("verify"), RunConfig::of_tests("", ""), RunConfig::default()];
    name_the_unnamed(&mut configs);
    let names: Vec<&str> = configs.iter().map(|config| config.name.as_str()).collect();
    assert_eq!(names, ["verify", "verify (2)", t().run_configs.all_tests, ""]);
    assert_eq!(title(&configs[3]), t().run_configs.unnamed);
}

#[test]
fn a_new_task_is_one_that_runs_the_project_and_that_no_configuration_runs_yet() {
    let task = |name: &str, dir: &str| RunConfig {
        name: name.to_string(),
        kind: RunConfigKind::Task,
        task: "run dev".to_string(),
        working_dir: Some(dir.into()),
        ..RunConfig::default()
    };
    let tasks = [task("api", "apps/api"), task("web", "apps/web")];
    assert_eq!(new_task_config(&[], &tasks), tasks[0]);
    assert_eq!(new_task_config(&tasks[..1], &tasks), tasks[1], "the same task in another directory");
    assert_eq!(new_task_config(&tasks, &tasks).name, "api (2)");
    assert_eq!(new_task_config(&[], &[]), RunConfig { kind: RunConfigKind::Task, ..RunConfig::default() });
}
