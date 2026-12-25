use super::*;

/// The formatted text of `lines` alone.
fn format(language: &'static str, asked: &str, formatted: &str, lines: RangeInclusive<usize>) -> Option<String> {
    test_support::install_grammars();
    let language = Language::new(language);
    assert!(parse(language, asked).is_some(), "a grammar to check the result with");
    format_lines(asked, formatted, lines, Some(language))
}

const UNTIDY: &str = "class A {\n  int a=1;\n  int b=2;\n\n  int f( ){\n    return a  +b;\n  }\n}\n";
const TIDY: &str = "class A {\n    int a = 1;\n    int b = 2;\n\n    int f() {\n        return a + b;\n    }\n}\n";

#[test]
fn only_the_selected_lines_change() {
    let formatted = format("java", UNTIDY, TIDY, 2..=2).unwrap();
    assert_eq!(formatted, UNTIDY.replace("  int b=2;", "    int b = 2;"));
    let formatted = format("java", UNTIDY, TIDY, 4..=6).unwrap();
    assert_eq!(formatted, "class A {\n  int a=1;\n  int b=2;\n\n    int f() {\n        return a + b;\n    }\n}\n");
}

#[test]
fn everything_selected_is_the_whole_file_formatted() {
    assert_eq!(format("java", UNTIDY, TIDY, 0..=7).as_deref(), Some(TIDY));
    assert_eq!(format("java", UNTIDY, TIDY, 0..=900).as_deref(), Some(TIDY));
    assert_eq!(format("java", "", "", 0..=0).as_deref(), Some(""));
}

#[test]
fn a_selection_that_is_tidy_leaves_the_file_as_it_is() {
    assert_eq!(format("java", UNTIDY, TIDY, 3..=3).as_deref(), Some(UNTIDY));
}

#[test]
fn lines_that_are_broken_up_or_joined_go_together() {
    let asked = "class A {\n    void f() { a(); }\n    void g() {\n        call(1,\n            2);\n        x  ();\n    }\n}\n";
    let tidy = "class A {\n    void f() {\n        a();\n    }\n    void g() {\n        call(1, 2);\n        x();\n    }\n}\n";
    assert_eq!(format("java", asked, tidy, 1..=1).unwrap(), asked.replace("{ a(); }", "{\n        a();\n    }"));
    let joined = asked.replace("1,\n            2", "1, 2");
    assert_eq!(format("java", asked, tidy, 3..=3).unwrap(), joined);
    assert_eq!(format("java", asked, tidy, 4..=4).unwrap(), joined);
}

#[test]
fn new_lines_come_with_the_lines_on_both_sides() {
    let asked = "class A {\n    int a;\n    void f() {}\n}\n";
    let tidy = "class A {\n    int a;\n\n    void f() {}\n}\n";
    assert_eq!(format("java", asked, tidy, 1..=1).as_deref(), Some(asked));
    assert_eq!(format("java", asked, tidy, 1..=2).as_deref(), Some(tidy));
}

/// A formatter puts a value of several lines in parentheses: neither goes in
/// without the other.
#[test]
fn a_selection_grows_to_what_holds_together() {
    let asked = "const a  = 1;\nfunction f() {\n  return call()\n    .one()\n    .two();\n}\nconst b  = 2;\n";
    let tidy = "const a = 1;\nfunction f() {\n  return (\n    call()\n    .one()\n    .two()\n  );\n}\nconst b = 2;\n";
    let grown = asked.replace("return call()\n    .one()\n    .two();", "return (\n    call()\n    .one()\n    .two()\n  );");
    assert_eq!(format("javascript", asked, tidy, 2..=2), Some(grown));
}

#[test]
fn a_block_told_by_its_indentation_stays_whole() {
    let asked = "def f():\n  a  = 1\n  if a:\n    b  = 2\n  return a\n\n\ndef g():\n  c  = 3\n";
    let tidy = "def f():\n    a = 1\n    if a:\n        b = 2\n    return a\n\n\ndef g():\n    c = 3\n";
    let first = format!("{}{}", &tidy[..tidy.find("def g").unwrap()], &asked[asked.find("def g").unwrap()..]);
    for line in [1, 2, 4] {
        assert_eq!(format("python", asked, tidy, line..=line).as_deref(), Some(first.as_str()), "line {line}");
    }
    let inner = asked.replace("    b  = 2", "        b = 2");
    assert_eq!(format("python", asked, tidy, 3..=3), Some(inner), "a block of one line");

    let asked = "a:\n    b:   1\n    c:   2\nd:   3\n";
    let tidy = "a:\n  b: 1\n  c: 2\nd: 3\n";
    assert_eq!(format("yaml", asked, tidy, 1..=1).as_deref(), Some("a:\n  b: 1\n  c: 2\nd:   3\n"));
    assert_eq!(format("yaml", asked, tidy, 3..=3).as_deref(), Some("a:\n    b:   1\n    c:   2\nd: 3\n"));
}

/// Two spaces less would put the lines beside the one they belong to.
#[test]
fn a_block_does_not_end_up_beside_its_head() {
    let asked = "jobs:\n    verify:\n        runs-on: a\n        needs: b\n";
    let tidy = "jobs:\n  verify:\n    runs-on: a\n    needs: b\n";
    assert_eq!(format("yaml", &format!("{asked}x:   1\n"), &format!("{tidy}x: 1\n"), 2..=2), Some(format!("{tidy}x:   1\n")));
}

#[test]
fn a_block_is_told_by_its_outermost_line() {
    let asked = "class A:\n  def f(self):\n    if a:\n      print(\n        'b'\n      )\n    c = 'd'\n\n  x = 1\n\n\ny  = 1\n";
    let tidy = "class A:\n    def f(self):\n        if a:\n            print(\"b\")\n        c = \"d\"\n\n    x = 1\n\n\ny = 1\n";
    assert_eq!(format("python", asked, tidy, 4..=4), Some(tidy.replace("y = 1", "y  = 1")));
}

#[test]
fn a_block_with_its_head_leaves_the_one_above_alone() {
    let asked = "def f():\n  a = 1\n\n\nif 'a':\n  # one\n  b = 1\n";
    let tidy = "def f():\n    a = 1\n\n\nif \"a\":\n    # one\n    b = 1\n";
    assert_eq!(format("python", asked, tidy, 6..=6), Some(tidy.replace("    a =", "  a =")));
}

#[test]
fn a_docstring_is_indented_as_a_whole() {
    let asked = "def f():\n  \"\"\"One.\n\n    Two.\n  \"\"\"\n\n\ny  = 1\n";
    let tidy = "def f():\n    \"\"\"One.\n\n      Two.\n    \"\"\"\n\n\ny = 1\n";
    assert_eq!(format("python", asked, tidy, 3..=3), Some(tidy.replace("y = 1", "y  = 1")));
}

#[test]
fn the_quotes_of_a_text_of_several_lines_change_together() {
    let asked = "a  = 1\nb = '''one\ntwo\nthree'''\n";
    let tidy = "a = 1\nb = \"\"\"one\ntwo\nthree\"\"\"\n";
    let both = "a  = 1\nb = \"\"\"one\ntwo\nthree\"\"\"\n";
    for line in [1, 3] {
        assert_eq!(format("python", asked, tidy, line..=line).as_deref(), Some(both), "line {line}");
    }
}

/// An import moved elsewhere would be gone, or there twice.
#[test]
fn a_line_that_moves_needs_the_whole_file() {
    let asked = "import c from 'c';\nimport b from 'b';\nimport a from 'a';\nconst x  = 1;\n";
    let tidy = "import a from 'a';\nimport b from 'b';\nimport c from 'c';\nconst x = 1;\n";
    assert_eq!(format("javascript", asked, tidy, 0..=0), None);
    assert_eq!(format("javascript", asked, tidy, 3..=3), Some(asked.replace("x  =", "x =")));
}

/// What the formatter itself respells is no text lost.
#[test]
fn a_formatter_may_change_letters_in_the_selected_lines() {
    let asked = "a = 0XAB\nb  = 0XCD\n";
    let tidy = "a = 0xAB\nb = 0xCD\n";
    assert_eq!(format("python", asked, tidy, 1..=1).as_deref(), Some("a = 0XAB\nb = 0xCD\n"));
}

#[test]
fn lines_that_are_spelled_otherwise_are_told_apart() {
    let asked = "const a = 'a'\nconst b = 'b'\nconst c = 'c'\n";
    let tidy = "const a = \"a\";\nconst b = \"b\";\nconst c = \"c\";\n";
    assert_eq!(format("javascript", asked, tidy, 1..=1), Some(asked.replace("'b'", "\"b\";")));
}

/// Without its `;` the second line would go on with the first.
#[test]
fn a_semicolon_that_moves_to_the_line_above_takes_it_along() {
    let asked = "const a = b\n;[1].map(f)\n\nconst c  = 1\n";
    let tidy = "const a = b;\n[1].map(f);\n\nconst c = 1;\n";
    let both = "const a = b;\n[1].map(f);\n\nconst c  = 1\n";
    for line in [0, 1] {
        assert_eq!(format("javascript", asked, tidy, line..=line).as_deref(), Some(both), "line {line}");
    }
}

#[test]
fn a_file_without_a_language_is_formatted_by_its_lines() {
    assert_eq!(format_lines("a  b\nc  d\n", "a b\nc d\n", 1..=1, None).as_deref(), Some("a  b\nc d\n"));
    assert_eq!(format_lines("a\nb\nc\n", "b\nc\na\n", 0..=0, None), None);
}

#[test]
fn line_breaks_of_windows_stay_on_the_other_lines() {
    assert_eq!(format_lines("a  b\r\nc  d\r\n", "a b\r\nc d\r\n", 0..=0, None).as_deref(), Some("a b\r\nc  d\r\n"));
}
