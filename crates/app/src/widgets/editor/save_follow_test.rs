use super::*;

fn moved(before: &str, after: &str, offset: usize) -> usize {
    offset_after_line_edits(&Rope::from_str(before), &Rope::from_str(after), offset)
}

#[test]
fn a_semicolon_added_at_the_caret_leaves_the_caret_after_it() {
    assert_eq!(moved("foo()\nbar()", "foo();\nbar();", 5), 6);
}

#[test]
fn a_caret_on_a_later_line_keeps_its_column() {
    // `bar()` starts at 6 before and at 7 after; the caret sat after `ba`.
    assert_eq!(moved("foo()\nbar()", "foo();\nbar();", 8), 9);
}

#[test]
fn a_caret_before_the_change_on_its_line_stays() {
    assert_eq!(moved("foo() // c", "foo(); // c", 2), 2);
    assert_eq!(moved("foo() // c", "foo(); // c", 9), 10);
}

#[test]
fn trailing_spaces_removed_under_the_caret_pull_it_to_the_line_end() {
    assert_eq!(moved("a   \nb  \nc", "a\nb\nc", 3), 1);
    assert_eq!(moved("a   \nb  \nc", "a\nb\nc", 8), 3);
}

#[test]
fn a_final_newline_moves_nothing() {
    assert_eq!(moved("a\nb", "a\nb\n", 3), 3);
}
