use fg_core::RunConfig;

use super::{EntryPoint, new_config};

fn entry(label: &str, main_class: &str) -> EntryPoint {
    EntryPoint {
        label: label.to_owned(),
        main_class: main_class.to_owned(),
        extension_id: "spring".to_owned(),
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
