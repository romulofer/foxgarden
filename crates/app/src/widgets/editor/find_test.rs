// Lists holding one match range are what several of these tests compare.
#![allow(clippy::single_range_in_vec_init)]

use super::*;

fn o(case_sensitive: bool, whole_word: bool) -> FindOptions {
    FindOptions {
        case_sensitive,
        whole_word,
        regex: false,
    }
}

fn re(case_sensitive: bool, whole_word: bool) -> FindOptions {
    FindOptions {
        regex: true,
        ..o(case_sensitive, whole_word)
    }
}

#[test]
fn find_matches_returns_char_ranges_in_order() {
    assert_eq!(find_matches("foo bar foo", "foo", o(true, false)).unwrap(), vec![0..3, 8..11]);
}

#[test]
fn find_matches_counts_chars_not_bytes() {
    // `é` is two bytes; the match after it starts at char 1, not byte 2.
    assert_eq!(find_matches("éxé", "x", o(true, false)).unwrap(), vec![1..2]);
    assert_eq!(find_matches("ação ação", "ção", o(true, false)).unwrap(), vec![1..4, 6..9]);
}

#[test]
fn find_matches_ignores_case_unless_asked() {
    assert_eq!(
        find_matches("Foo fOO foo", "foo", o(false, false)).unwrap(),
        vec![0..3, 4..7, 8..11]
    );
    assert_eq!(find_matches("Foo fOO foo", "foo", o(true, false)).unwrap(), vec![8..11]);
    assert_eq!(find_matches("AÇÃO ação", "ação", o(false, false)).unwrap(), vec![0..4, 5..9]);
}

#[test]
fn find_matches_whole_word_skips_matches_inside_identifiers() {
    let text = "count counter recount count_x count.";
    assert_eq!(find_matches(text, "count", o(true, false)).unwrap().len(), 5);
    assert_eq!(find_matches(text, "count", o(true, true)).unwrap(), vec![0..5, 30..35]);
}

#[test]
fn find_matches_does_not_overlap() {
    assert_eq!(find_matches("aaaa", "aa", o(true, false)).unwrap(), vec![0..2, 2..4]);
}

#[test]
fn find_matches_with_an_empty_or_longer_query_finds_nothing() {
    assert!(find_matches("abc", "", o(true, false)).unwrap().is_empty());
    assert!(find_matches("abc", "abcd", o(true, false)).unwrap().is_empty());
}

#[test]
fn next_goes_past_the_selected_match_and_wraps() {
    let matches = [0..3, 8..11, 20..23];
    assert_eq!(target(&matches, 0..3, Step::Next), Some(8..11));
    assert_eq!(target(&matches, 5..5, Step::Next), Some(8..11));
    assert_eq!(target(&matches, 20..23, Step::Next), Some(0..3));
}

#[test]
fn previous_goes_before_the_selected_match_and_wraps() {
    let matches = [0..3, 8..11, 20..23];
    assert_eq!(target(&matches, 8..11, Step::Previous), Some(0..3));
    assert_eq!(target(&matches, 15..15, Step::Previous), Some(8..11));
    assert_eq!(target(&matches, 0..3, Step::Previous), Some(20..23));
}

#[test]
fn typing_keeps_a_match_that_starts_at_the_selection() {
    let matches = [0..4, 8..12];
    assert_eq!(target(&matches, 8..11, Step::FromSelectionStart), Some(8..12));
    assert_eq!(target(&matches, 9..9, Step::FromSelectionStart), Some(0..4));
    assert_eq!(target(&[], 0..0, Step::Next), None);
}

#[test]
fn current_index_is_set_only_on_an_exact_match() {
    let matches = [0..3, 8..11];
    assert_eq!(current_index(&matches, &(8..11)), Some(1));
    assert_eq!(current_index(&matches, &(8..10)), None);
    assert_eq!(current_index(&matches, &(4..4)), None);
}

#[test]
fn matches_are_cached_until_the_revision_or_query_changes() {
    let mut state = FindState {
        open: true,
        query: "a".to_string(),
        ..Default::default()
    };
    let first = state.matches(1, || "a a".to_string());
    let again = state.matches(1, || panic!("a cached answer must not reread the text"));
    assert!(Arc::ptr_eq(&first, &again));

    let edited = state.matches(2, || "a a a".to_string());
    assert_eq!(edited.len(), 3);

    state.options.case_sensitive = true;
    state.query = "A".to_string();
    assert!(state.matches(2, || "a a a".to_string()).is_empty());
}

#[test]
fn a_regex_query_matches_as_char_ranges_and_skips_empty_matches() {
    assert_eq!(find_matches("é1 x22", r"\d+", re(true, false)).unwrap(), vec![1..2, 4..6]);
    // `^` and `x*` match empty strings everywhere; none of them is a match.
    assert!(find_matches("abc", "^", re(true, false)).unwrap().is_empty());
    assert_eq!(find_matches("axxb", "x*", re(true, false)).unwrap(), vec![1..3]);
}

#[test]
fn a_regex_anchors_at_each_line_and_honors_the_other_options() {
    assert_eq!(find_matches("let a\nlet b", "^let", re(true, false)).unwrap(), vec![0..3, 6..9]);
    assert_eq!(find_matches("Foo foo", "foo", re(false, false)).unwrap(), vec![0..3, 4..7]);
    assert_eq!(find_matches("Foo foo", "foo", re(true, false)).unwrap(), vec![4..7]);
    assert_eq!(find_matches("count recount", "count", re(true, true)).unwrap(), vec![0..5]);
}

#[test]
fn a_regex_that_does_not_compile_is_none_not_an_empty_list() {
    assert_eq!(find_matches("abc", "(", re(true, false)), None);
    // The same text is an ordinary query without the option.
    assert_eq!(find_matches("f(x)", "(", o(true, false)), Some(vec![1..2]));
}

#[test]
fn an_invalid_regex_is_reported_until_the_query_changes() {
    let mut state = FindState {
        open: true,
        query: "(".to_string(),
        options: re(true, false),
        ..Default::default()
    };
    assert!(state.matches(1, || "(a)".to_string()).is_empty());
    assert!(state.invalid_regex());
    state.query = r"\(".to_string();
    assert_eq!(state.matches(1, || "(a)".to_string()).len(), 1);
    assert!(!state.invalid_regex());
}

#[test]
fn replacing_matches_reports_where_each_replacement_landed() {
    let (text, placed) = replace_matches("a é a", &[0..1, 4..5], "a", o(true, false), "xyz");
    assert_eq!(text, "xyz é xyz");
    assert_eq!(placed, vec![0..3, 6..9]);

    let (text, placed) = replace_matches("total = total", &[8..13], "total", o(true, false), "t");
    assert_eq!(text, "total = t");
    assert_eq!(placed, vec![8..9]);
}

#[test]
fn a_regex_replacement_expands_groups_and_escapes() {
    let text = "let a = 1;\nlet bb = 22;";
    let query = r"let (\w+) = (\d+);";
    let matches = find_matches(text, query, re(true, false)).unwrap();
    let (out, _) = replace_matches(text, &matches, query, re(true, false), r"const ${1}: i32 = $2;\t\\");
    assert_eq!(out, "const a: i32 = 1;\t\\\nconst bb: i32 = 22;\t\\");

    let (out, _) = replace_matches("a,b", &[1..2], ",", re(true, false), r"\n");
    assert_eq!(out, "a\nb");
}

#[test]
fn a_regex_replacement_sees_the_text_around_its_match() {
    // `^` holds only at the line start: the group lookup must run on the
    // whole text, not on the matched slice alone.
    let text = "ab\nab";
    let matches = find_matches(text, "^a", re(true, false)).unwrap();
    assert_eq!(matches, vec![0..1, 3..4]);
    let (out, _) = replace_matches(text, &matches, "^a", re(true, false), "[$0]");
    assert_eq!(out, "[a]b\n[a]b");
}

#[test]
fn a_literal_replacement_takes_dollars_and_backslashes_as_typed() {
    let (out, _) = replace_matches("price", &[0..5], "price", o(true, false), r"$1\n");
    assert_eq!(out, r"$1\n");
}

#[test]
fn the_lines_of_all_carets_are_joined_where_they_meet() {
    let (_dir, mut doc) = test_support::temp_document("A.java", "a\nb\nc\nd\ne\nf\n");
    doc.extra_selections = vec![10..10, 2..4, 0..0];
    assert_eq!(lines_of_carets(&doc, 4..5), [(0, 2), (5, 5)]);
}
