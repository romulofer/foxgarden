use super::*;

fn adapter(tool: &str) -> &'static DebugAdapterContribution {
    test_support::languages().debug_adapter_of(tool).unwrap()
}

#[test]
fn an_adapter_pauses_on_its_defaults_until_the_user_chooses_even_none() {
    let mut state = EditorState::default();
    assert_eq!(chosen(&state, adapter("maven")), ["uncaught"]);

    state.exception_filters.insert("java".to_string(), Vec::new());
    assert!(chosen(&state, adapter("maven")).is_empty());
    assert_eq!(chosen(&state, adapter("python")), ["uncaught"], "each adapter has its own");

    // One a later version no longer offers is not sent.
    state.exception_filters.insert("java".to_string(), vec!["gone".to_string(), "caught".to_string()]);
    assert_eq!(chosen(&state, adapter("maven")), ["caught"]);
}
