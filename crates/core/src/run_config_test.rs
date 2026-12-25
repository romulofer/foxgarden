use super::*;

fn sample() -> RunConfig {
    RunConfig {
        name: "Run App".to_string(),
        main_class: "com.example.Main".to_string(),
        vm_args: "-Xmx512m".to_string(),
        program_args: "--debug".to_string(),
        env: vec![
            ("DEBUG".to_string(), "true".to_string()),
            ("PORT".to_string(), "8080".to_string()),
        ],
        working_dir: Some(PathBuf::from("/home/user/project")),
        ..RunConfig::default()
    }
}

#[test]
fn a_single_config_round_trips() {
    let configs = vec![sample()];
    let serialized = serialize_run_configs(&configs);
    assert_eq!(parse_run_configs(&serialized).unwrap(), configs);
}

#[test]
fn multiple_configs_round_trip() {
    let mut second = sample();
    second.name = "Run Tests".to_string();
    second.working_dir = None;
    second.env.clear();
    let configs = vec![sample(), second];

    let serialized = serialize_run_configs(&configs);
    assert_eq!(parse_run_configs(&serialized).unwrap(), configs);
}

#[test]
fn an_env_value_containing_equals_signs_round_trips() {
    let mut config = RunConfig::default();
    config.env.push((
        "JDBC_URL".to_string(),
        "jdbc:postgresql://host/db?user=a&pass=b".to_string(),
    ));

    let serialized = serialize_run_configs(&[config.clone()]);
    assert_eq!(parse_run_configs(&serialized).unwrap(), vec![config]);
}

#[test]
fn no_working_dir_round_trips_as_none() {
    let mut config = sample();
    config.working_dir = None;

    let serialized = serialize_run_configs(&[config.clone()]);
    assert_eq!(parse_run_configs(&serialized).unwrap(), vec![config]);
}

#[test]
fn empty_input_parses_to_no_configs() {
    assert_eq!(parse_run_configs("").unwrap(), vec![]);
    assert_eq!(parse_run_configs("   \n\n  ").unwrap(), vec![]);
}

#[test]
fn unrecognized_keys_are_skipped_rather_than_erroring() {
    let input = r#"[{"name": "Foo", "future_field": "something new", "main_class": "Foo"}]"#;
    let configs = parse_run_configs(input).unwrap();
    assert_eq!(configs.len(), 1);
    assert_eq!(configs[0].name, "Foo");
    assert_eq!(configs[0].main_class, "Foo");
}

#[test]
fn a_missing_field_defaults_rather_than_failing_the_whole_parse() {
    let input = r#"[{"name": "Foo"}]"#;
    let configs = parse_run_configs(input).unwrap();
    assert_eq!(configs.len(), 1);
    assert_eq!(configs[0].name, "Foo");
    assert_eq!(configs[0].main_class, "");
    assert_eq!(configs[0].env, vec![]);
    assert_eq!(configs[0].working_dir, None);
}

#[test]
fn load_run_configs_with_no_saved_file_returns_empty() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_run_configs(dir.path()).unwrap(), vec![]);
}

#[test]
/// A hand-edit gone wrong must surface as an error naming the file, never
/// as "no configs" — the dialog would otherwise save over the file with an
/// empty list and every config in it would be gone.
fn load_run_configs_with_malformed_json_is_an_error_naming_the_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".foxgarden")).unwrap();
    std::fs::write(dir.path().join(".foxgarden").join("run_configs.json"), r#"[{"name": "Foo"},]"#).unwrap();
    let error = load_run_configs(dir.path()).unwrap_err();
    assert!(error.contains("run_configs.json"), "{error}");
}

#[test]
fn save_then_load_round_trips_through_the_filesystem() {
    let dir = tempfile::tempdir().unwrap();
    let configs = vec![sample()];

    save_run_configs(dir.path(), &configs).unwrap();
    let loaded = load_run_configs(dir.path()).unwrap();

    assert_eq!(loaded, configs);
    assert!(dir.path().join(".foxgarden").join("run_configs.json").exists());
}

fn named(name: &str, main_class: &str) -> RunConfig {
    RunConfig { name: name.to_string(), main_class: main_class.to_string(), ..RunConfig::default() }
}

#[test]
fn the_chosen_configuration_is_the_one_of_that_name_else_the_first() {
    let configs = [named("dev", "a.App"), named("prod", "a.App")];
    assert_eq!(chosen_run_config(&configs, None), Some(0));
    assert_eq!(chosen_run_config(&configs, Some("prod")), Some(1));
    assert_eq!(chosen_run_config(&configs, Some("deleted")), Some(0));
    assert_eq!(chosen_run_config(&[], Some("dev")), None);
}

#[test]
fn a_main_class_runs_by_the_chosen_configuration_if_that_is_of_it() {
    let configs = [named("seed", "a.Seeder"), named("dev", "a.App"), named("prod", "a.App")];
    let name = |chosen, main_class| run_config_for(&configs, chosen, RunConfigKind::Program, main_class).map(|config| config.name.as_str());
    assert_eq!(name(Some("prod"), "a.App"), Some("prod"));
    assert_eq!(name(Some("seed"), "a.App"), Some("dev"));
    assert_eq!(name(None, "a.Seeder"), Some("seed"));
    assert_eq!(name(None, "a.Other"), None);
}

#[test]
fn a_test_filter_runs_by_the_configuration_of_those_tests_and_no_other_kind() {
    let configs = [named("app", "a.B"), RunConfig::of_tests("all", ""), RunConfig::of_tests("b", "a.B")];
    let name = |kind, target| run_config_for(&configs, None, kind, target).map(|config| config.name.as_str());
    assert_eq!(name(RunConfigKind::Tests, "a.B"), Some("b"));
    assert_eq!(name(RunConfigKind::Program, "a.B"), Some("app"));
    assert_eq!(name(RunConfigKind::Tests, "a.C"), None);
}

#[test]
fn tests_and_tasks_round_trip_and_a_program_is_written_as_before() {
    let task = RunConfig {
        name: "Verify".to_string(),
        kind: RunConfigKind::Task,
        task: "clean verify".to_string(),
        ..RunConfig::default()
    };
    let configs = vec![RunConfig::of_tests("Failing", "a.js\nadds|subtracts"), task];
    assert_eq!(parse_run_configs(&serialize_run_configs(&configs)).unwrap(), configs);

    let program = serialize_run_configs(&[sample()]);
    assert!(!["kind", "tests", "task"].iter().any(|key| program.contains(&format!("\"{key}\""))), "{program}");
}

#[test]
fn a_relative_working_directory_is_the_projects() {
    let mut config = sample();
    assert_eq!(config.working_dir_in(Path::new("/p")), Some(PathBuf::from("/home/user/project")));
    config.working_dir = Some(PathBuf::from("api"));
    assert_eq!(config.to_run_spec(Path::new("/p")).working_dir, Some(PathBuf::from("/p/api")));
}
