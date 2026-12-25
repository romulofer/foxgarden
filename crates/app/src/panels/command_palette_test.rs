
use super::*;

#[test]
fn every_command_has_a_name() {
    for command in Command::ALL {
        assert!(!command.label().is_empty(), "{command:?} has no label");
    }
}

/// A palette that lists the same action twice is worse than the menus:
/// the user has to guess which one they mean.
#[test]
fn no_two_commands_share_a_name() {
    let mut labels: Vec<&str> = Command::ALL.iter().map(|c| c.label()).collect();
    labels.sort_unstable();
    let before = labels.len();
    labels.dedup();
    assert_eq!(labels.len(), before, "two commands share a label");
}

#[test]
fn filtering_is_case_insensitive_and_matches_anywhere_in_the_name() {
    let label = Command::SaveAll.label();
    assert!(matches(label, ""));
    assert!(matches(label, &label.to_uppercase()));
    assert!(!matches(label, "definitely not a command"));
}

#[test]
fn toggle_opens_and_resets_the_query() {
    let mut state = CommandPaletteState::default();
    state.query.push_str("stale");
    state.selected = 7;

    state.toggle();

    assert!(state.open);
    assert!(state.query.is_empty());
    assert_eq!(state.selected, 0);
}

#[test]
fn analyzers_are_listed_right_after_run_tests() {
    let analyzers = vec!["Checkstyle".to_string(), "PMD".to_string()];
    let entries = entries(&analyzers, &[], &[]);
    let tests = entries
        .iter()
        .position(|(picked, ..)| *picked == Picked::Command(Command::RunTests))
        .unwrap();

    assert_eq!(entries[tests + 1].0, Picked::Analyzer(0));
    assert_eq!(entries[tests + 1].1, fg_i18n::msg::run_analyzer("Checkstyle"));
    assert_eq!(entries[tests + 2].0, Picked::Analyzer(1));
    assert_eq!(entries.len(), Command::ALL.len() + 2);
}

#[test]
fn with_no_analyzers_the_list_is_just_the_fixed_commands() {
    assert_eq!(entries(&[], &[], &[]).len(), Command::ALL.len());
}

#[test]
fn project_tasks_follow_the_analyzers() {
    let analyzers = vec!["PMD".to_string()];
    let tasks = vec!["Gradle: jvmTest".to_string(), "Gradle: allTests".to_string()];
    let entries = entries(&analyzers, &tasks, &[]);
    let tests = entries
        .iter()
        .position(|(picked, ..)| *picked == Picked::Command(Command::RunTests))
        .unwrap();

    assert_eq!(entries[tests + 1].0, Picked::Analyzer(0));
    assert_eq!(entries[tests + 2].0, Picked::Task(0));
    assert_eq!(entries[tests + 2].1, "Gradle: jvmTest");
    assert_eq!(entries[tests + 3].0, Picked::Task(1));
    assert_eq!(entries.len(), Command::ALL.len() + 3);
}

#[test]
fn a_run_configuration_is_run_or_debugged_from_the_palette() {
    let config = |name: &str, can_debug| RunConfigEntry { name: name.to_string(), can_debug };
    let entries = entries(&[], &[], &[config("dev", true), config("prod", true), config("verify", false)]);
    let project = entries.iter().position(|(picked, ..)| *picked == Picked::Command(Command::DebugProject)).unwrap();
    assert_eq!(entries[project + 1].1, fg_i18n::msg::run_configuration("dev"));
    assert_eq!(entries[project + 1].0, Picked::RunConfig { index: 0, debug: false });
    assert_eq!(entries[project + 4].1, fg_i18n::msg::debug_configuration("prod"));
    assert_eq!(entries[project + 4].0, Picked::RunConfig { index: 1, debug: true });
    assert_eq!(entries[project + 5].0, Picked::RunConfig { index: 2, debug: false });
    assert_eq!(entries[project + 6].0, Picked::Command(Command::ALL[project + 1]), "a task is not debugged");
}
