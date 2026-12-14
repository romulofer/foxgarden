use super::*;

const SEMICOLONS: &str = "ts.semicolons";

#[test]
fn an_enabled_action_rewrites_a_file_of_its_language() {
    let enabled = vec![SEMICOLONS.to_string()];
    assert_eq!(
        apply_save_actions(Language::new("typescript"), &enabled, "foo()\n").as_deref(),
        Some("foo();\n")
    );
}

#[test]
fn nothing_changes_when_the_action_is_off_or_not_for_the_language() {
    assert_eq!(apply_save_actions(Language::new("typescript"), &[], "foo()\n"), None);
    let enabled = vec![SEMICOLONS.to_string()];
    assert_eq!(apply_save_actions(Language::Java, &enabled, "class A {}\n"), None);
    assert_eq!(apply_save_actions(Language::new("typescript"), &enabled, "foo();\n"), None);
}
