use super::*;

fn split(line: &str) -> Vec<String> {
    split_arguments(line)
}

#[test]
fn whitespace_separates_plain_arguments() {
    assert_eq!(split("  -Xmx512m   --verbose\tfile.txt "), ["-Xmx512m", "--verbose", "file.txt"]);
    assert!(split("").is_empty());
    assert!(split("   ").is_empty());
}

#[test]
fn double_quotes_keep_a_spaced_value_in_one_argument() {
    assert_eq!(split(r#"-Dgreeting="hello world" next"#), ["-Dgreeting=hello world", "next"]);
    assert_eq!(split(r#""it's here""#), ["it's here"]);
}

#[test]
fn single_quotes_are_literal() {
    assert_eq!(split(r#"'a "b" \c' d"#), [r#"a "b" \c"#, "d"]);
}

#[test]
fn a_backslash_escapes_quotes_backslashes_and_spaces() {
    assert_eq!(split(r#"a\ b \"q\" "in \"side\"" x\\y"#), ["a b", "\"q\"", "in \"side\"", r"x\y"]);
}

#[test]
fn a_windows_path_needs_no_escaping() {
    assert_eq!(split(r"C:\work\app --out C:\tmp"), [r"C:\work\app", "--out", r"C:\tmp"]);
}

#[test]
fn an_empty_quoted_pair_is_an_empty_argument() {
    assert_eq!(split(r#"--name "" --flag"#), ["--name", "", "--flag"]);
}

#[test]
fn an_unclosed_quote_runs_to_the_end() {
    assert_eq!(split(r#"--msg "never closed"#), ["--msg", "never closed"]);
}
