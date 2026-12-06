use super::{DetectedIndent, detect_indent};

fn spaces(width: usize) -> Option<DetectedIndent> {
    Some(DetectedIndent { use_tabs: false, width })
}

#[test]
fn a_two_space_yaml_file_reads_as_two_spaces() {
    let yaml = "spring:\n  datasource:\n    url: jdbc:h2:mem\n    username: sa\n  jpa:\n    show-sql: true\n";
    assert_eq!(detect_indent(yaml), spaces(2));
}

#[test]
fn a_four_space_java_file_reads_as_four_even_with_javadoc_and_deep_nesting() {
    let java = "class A {\n    /**\n     * Docs.\n     */\n    void f() {\n        if (x) {\n            y();\n        }\n    }\n}\n";
    assert_eq!(detect_indent(java), spaces(4));
}

#[test]
fn a_tab_indented_file_reads_as_tabs() {
    let makefile = "all:\n\tcc -o a a.c\n\tstrip a\nclean:\n\trm a\n";
    assert_eq!(
        detect_indent(makefile),
        Some(DetectedIndent {
            use_tabs: true,
            width: 0
        })
    );
}

#[test]
fn blank_lines_do_not_reset_the_step() {
    let json = "{\n  \"a\": {\n\n    \"b\": 1\n  }\n}\n";
    assert_eq!(detect_indent(json), spaces(2));
}

#[test]
fn crlf_line_endings_are_read_the_same() {
    assert_eq!(detect_indent("a:\r\n  b: 1\r\n  c: 2\r\n"), spaces(2));
}

#[test]
fn a_file_with_no_indentation_says_nothing() {
    assert_eq!(detect_indent(""), None);
    assert_eq!(detect_indent("a=1\nb=2\n"), None);
}

/// One space steps are alignment, not a level, so a file of nothing else has
/// no style to report.
#[test]
fn single_space_steps_alone_say_nothing() {
    assert_eq!(detect_indent("/**\n * a\n * b\n */\n"), None);
}

#[test]
fn a_tie_goes_to_the_narrower_step() {
    assert_eq!(detect_indent("a\n  b\nc\n    d\n"), spaces(2));
}

/// A small, mostly 4-space Java file (its first members tab-indented, as
/// a real one was) whose continuation lines step in 8 at a time (the
/// arguments under `new Task(`) more often than its blocks step in 4. Read
/// as 8, Enter after a `{` indented 4 spaces too far.
#[test]
fn continuation_lines_do_not_make_a_four_space_file_read_as_eight() {
    let java = "class TaskService {\n\tprivate final Repo repo;\n\n\tList<Task> all() {\n        return repo.findAll();\n    }\n\n    Task get(Long id) {\n        return repo.find(id);\n    }\n\n    Task update(Long id) {\n            Task task = new Task(\n                    id,\n                    title\n            );\n            return repo.save(task);\n    }\n}\n";
    assert_eq!(detect_indent(java), spaces(4));
}

/// The same rule must leave a file that really is 8 wide alone.
#[test]
fn an_eight_space_file_still_reads_as_eight() {
    let c = "int main() {\n        if (x) {\n                y();\n        }\n        return 0;\n}\n";
    assert_eq!(detect_indent(c), spaces(8));
}

/// Closing two blocks at once steps out 4 in a 2-space file; that must not
/// outvote the 2-space steps in.
#[test]
fn closing_two_levels_at_once_does_not_make_a_two_space_file_read_as_four() {
    let ts = "function f() {\n  if (a) {\n    if (b) {\n      g();\n    }\n  }\n  if (c) {\n    for (;;) {\n      h();\n    }\n  }\n}\n";
    assert_eq!(detect_indent(ts), spaces(2));
}
