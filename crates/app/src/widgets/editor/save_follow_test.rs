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

fn rewritten(before: &str, after: &str, offset: usize) -> usize {
    offset_after_rewrite(before, after)(offset)
}

#[test]
fn an_import_added_above_moves_the_caret_along() {
    let before = "package é;\n\nclass A {}\n";
    let after = "package é;\n\nimport b.C;\n\nclass A {}\n";
    let added = after.chars().count() - before.chars().count();
    let name = before.chars().position(|c| c == 'A').unwrap();
    assert_eq!(rewritten(before, after, name), name + added);
    assert_eq!(rewritten(before, after, 3), 3);
    assert_eq!(rewritten(before, before, 3), 3);
}

#[test]
fn a_rename_in_several_places_keeps_the_caret_on_its_line() {
    // On the second `ab`, after it, then behind the last one.
    let (before, after) = ("ab = 1\nab + 2\nab", "long = 1\nlong + 2\nlong");
    assert_eq!(rewritten(before, after, 9), 13);
    assert_eq!(rewritten(before, after, 13), 17);
    assert_eq!(rewritten(before, after, 16), 22);
}

/// `|` marks the caret.
fn followed(before: &str, after: &str) {
    let offset = |marked: &str| marked.chars().position(|c| c == '|').unwrap();
    let plain = |marked: &str| marked.replace('|', "");
    assert_eq!(rewritten(&plain(before), &plain(after), offset(before)), offset(after), "{before:?}");
}

#[test]
fn formatting_keeps_the_caret_on_its_code() {
    // Moved down and indented otherwise.
    followed("import b\nclass A{\n  int x|y;\n}\nend", "import b\n\nclass A {\n    int x|y;\n}\n\nend");
    // Broken up into several lines, and joined.
    followed("a\nf(one, t|wo)\nb c\nd", "a\nf(\n  one,\n  t|wo\n)\nb  c\nd");
    followed("a\nf(\n  one,\n  t|wo\n)\nb c\nd", "a\nf(one, t|wo)\nb  c\nd");
}

#[test]
fn a_caret_between_two_changes_far_apart_stays_with_its_line() {
    followed("a\nkeep |me\nb\nc", "new\na\nkeep |me\nc c");
    followed("a\n|\nb b", "new\na\n|\nb");
}
