use super::*;

fn adapter(tool: &str) -> &'static DebugAdapterContribution {
    test_support::languages().debug_adapter_of(tool).unwrap()
}

#[test]
fn an_adapter_pauses_on_its_defaults_until_the_user_chooses_even_none() {
    let mut state = EditorState::default();
    assert_eq!(chosen(&state, adapter("maven")).filters, ["uncaught"]);

    state.exception_filters.insert("java".to_string(), Vec::new());
    assert!(chosen(&state, adapter("maven")).filters.is_empty());
    assert_eq!(chosen(&state, adapter("python")).filters, ["uncaught"], "each adapter has its own");

    // One a later version no longer offers is not sent.
    state.exception_filters.insert("java".to_string(), vec!["gone".to_string(), "caught".to_string()]);
    assert_eq!(chosen(&state, adapter("maven")).filters, ["caught"]);
}

#[test]
fn only_an_adapter_that_can_is_given_the_projects_classes() {
    let dir = test_support::tempdir();
    let mut state = test_support::editor_state();
    let classes = vec!["java.io.IOException".to_string()];
    state.exception_classes = [(dir.path().to_path_buf(), classes.clone())].into();
    assert!(chosen(&state, adapter("maven")).classes.is_empty(), "another project's");

    state.open_project(dir.path().to_path_buf()).unwrap();
    assert_eq!(chosen(&state, adapter("maven")).classes, classes);
    assert!(chosen(&state, adapter("python")).classes.is_empty());
}
