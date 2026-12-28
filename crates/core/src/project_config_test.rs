use super::*;

fn sample() -> ProjectConfig {
    ProjectConfig {
        runtime_release: Some(17),
        runtime_home: Some(PathBuf::from("/opt/jdk17")),
        language_server_root: Some("services/billing".to_string()),
        language_server_roots: [("kotlin".to_string(), vec!["services/orders".to_string()])].into(),
        settings: [("java.language_level".to_string(), "17".to_string())].into(),
    }
}

#[test]
fn a_config_round_trips() {
    let config = sample();
    let serialized = serialize_project_config(&config);
    assert_eq!(parse_project_config(&serialized), config);
}

#[test]
fn no_runtime_home_round_trips_as_none() {
    let config = ProjectConfig {
        runtime_home: None,
        ..sample()
    };
    let serialized = serialize_project_config(&config);
    assert_eq!(parse_project_config(&serialized), config);
}

#[test]
fn empty_input_parses_to_the_default_config() {
    assert_eq!(parse_project_config(""), ProjectConfig::default());
    assert_eq!(parse_project_config("not json"), ProjectConfig::default());
}

#[test]
fn a_missing_field_defaults_rather_than_failing_the_whole_parse() {
    let config = parse_project_config(r#"{"java_release": 21}"#);
    assert_eq!(config.runtime_release, Some(21));
    assert_eq!(config.runtime_home, None);
}

#[test]
fn unrecognized_keys_are_skipped_rather_than_erroring() {
    let config = parse_project_config(r#"{"java_release": 21, "future_field": "something new"}"#);
    assert_eq!(config.runtime_release, Some(21));
}

#[test]
fn load_project_config_with_no_saved_file_returns_the_default() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_project_config(dir.path()), ProjectConfig::default());
}

#[test]
fn load_project_config_with_malformed_json_returns_the_default_rather_than_panicking() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".foxgarden")).unwrap();
    std::fs::write(dir.path().join(".foxgarden").join("project.json"), "not json").unwrap();
    assert_eq!(load_project_config(dir.path()), ProjectConfig::default());
}

#[test]
fn save_then_load_round_trips_through_the_filesystem() {
    let dir = tempfile::tempdir().unwrap();
    let config = sample();

    save_project_config(dir.path(), &config).unwrap();
    let loaded = load_project_config(dir.path());

    assert_eq!(loaded, config);
    assert!(dir.path().join(".foxgarden").join("project.json").exists());
}

#[test]
fn a_file_written_with_the_current_key_names_reads_back_and_the_old_names_still_do() {
    let current = parse_project_config(r#"{"runtime_release": 17, "runtime_home": "/opt/rt"}"#);
    assert_eq!((current.runtime_release, current.runtime_home), (Some(17), Some(PathBuf::from("/opt/rt"))));

    let legacy = parse_project_config(r#"{"java_release": 11, "jdk_home": "/opt/jdk11"}"#);
    assert_eq!((legacy.runtime_release, legacy.runtime_home), (Some(11), Some(PathBuf::from("/opt/jdk11"))));
}

#[test]
fn no_language_server_root_is_left_out_of_the_file() {
    let config = ProjectConfig {
        language_server_root: None,
        ..sample()
    };
    assert!(!serialize_project_config(&config).contains("\"language_server_root\""));
}

#[test]
fn the_language_server_root_is_a_folder_inside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("services/billing")).unwrap();
    let config = |root: &str| ProjectConfig {
        language_server_root: Some(root.to_string()),
        ..ProjectConfig::default()
    };
    let billing = dir.path().join("services").join("billing");
    assert_eq!(config("services/billing").language_server_root(dir.path()), billing);
    assert_eq!(config("./services/billing/").language_server_root(dir.path()), billing);
    assert_eq!(config("services\\billing").language_server_root(dir.path()), billing);
}

#[test]
fn a_language_server_root_that_is_missing_or_escapes_falls_back_to_the_project_root() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("services")).unwrap();
    std::fs::write(dir.path().join("services/notes.txt"), "").unwrap();
    for root in ["gone", "services/notes.txt", "../elsewhere", "services/../..", "/etc", "", "."] {
        let config = ProjectConfig {
            language_server_root: Some(root.to_string()),
            ..ProjectConfig::default()
        };
        assert_eq!(config.language_server_root(dir.path()), dir.path(), "{root:?}");
    }
    assert_eq!(ProjectConfig::default().language_server_root(dir.path()), dir.path());
}

#[test]
fn a_server_of_its_own_root_overrides_the_shared_one() {
    let dir = tempfile::tempdir().unwrap();
    let billing = dir.path().join("services").join("billing");
    let web = dir.path().join("web");
    std::fs::create_dir_all(&billing).unwrap();
    std::fs::create_dir_all(&web).unwrap();
    let config = ProjectConfig {
        language_server_root: Some("services/billing".to_string()),
        language_server_roots: [
            ("typescript".to_string(), vec!["web".to_string()]),
            ("lua".to_string(), vec!["../elsewhere".to_string()]),
        ]
        .into(),
        ..ProjectConfig::default()
    };
    assert_eq!(config.language_server_roots_for(dir.path(), "typescript"), std::slice::from_ref(&web));
    assert_eq!(config.language_server_roots_for(dir.path(), "jdtls"), std::slice::from_ref(&billing), "no entry: the shared root");
    assert_eq!(config.language_server_roots_for(dir.path(), "lua"), std::slice::from_ref(&billing), "an entry escaping the project is ignored");

    let only_one = ProjectConfig {
        language_server_roots: [("typescript".to_string(), vec!["web".to_string()])].into(),
        ..ProjectConfig::default()
    };
    assert_eq!(only_one.language_server_roots_for(dir.path(), "jdtls"), [dir.path()]);
    assert!(!serialize_project_config(&ProjectConfig::default()).contains("language_server_roots"));
}

#[test]
fn a_folder_is_stored_relative_to_the_project_with_forward_slashes() {
    let project = Path::new("/work/shop");
    assert_eq!(
        relative_language_server_root(project, &project.join("services").join("billing")).as_deref(),
        Some("services/billing")
    );
    assert_eq!(relative_language_server_root(project, project), None);
    assert_eq!(relative_language_server_root(project, Path::new("/work/other")), None);
}

#[test]
fn settings_round_trip_and_stay_out_of_a_file_that_has_none() {
    let mut config = ProjectConfig::default();
    assert!(!serialize_project_config(&config).contains("settings"));

    config.settings.insert("java.language_level".to_owned(), "21".to_owned());
    assert_eq!(parse_project_config(&serialize_project_config(&config)), config);
}

#[test]
fn a_server_has_several_roots_none_within_another() {
    let dir = test_support::tempdir();
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let (orders, billing) = (folder("services/orders"), folder("services/billing"));
    folder("services/billing/api");
    let read = |roots: &str| parse_project_config(&format!(r#"{{ "language_server_roots": {{ "jdtls": {roots} }} }}"#));

    let several = read(r#"["services/orders", "services/gone", "services/billing/api", "services/billing"]"#);
    let api = billing.join("api");
    assert_eq!(several.language_server_roots_for(dir.path(), "jdtls"), [orders.clone(), api]);
    assert_eq!(parse_project_config(&serialize_project_config(&several)), several);

    let one = read(r#""services/orders""#);
    assert_eq!(one.language_server_roots_for(dir.path(), "jdtls"), [orders]);
    assert!(serialize_project_config(&one).contains(r#""jdtls": "services/orders""#), "as it was written before");
    assert_eq!(read("[]").language_server_roots_for(dir.path(), "jdtls"), [dir.path()]);
}

#[test]
fn a_config_with_a_typo_is_not_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = project_config_path(dir.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ \"settings\": { \"a\": \"b\", } }").unwrap();
    assert_eq!(load_project_config(dir.path()), ProjectConfig::default());
    let err = save_project_config(dir.path(), &ProjectConfig::default()).unwrap_err();
    assert!(err.to_string().contains("project.json"), "{err}");
    assert!(std::fs::read_to_string(&path).unwrap().contains("\"b\""));
}
