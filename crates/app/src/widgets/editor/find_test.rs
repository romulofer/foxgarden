use super::*;

#[test]
fn find_matches_returns_char_ranges_in_order() {
    assert_eq!(find_matches("foo bar foo", "foo", true, false), vec![0..3, 8..11]);
}

#[test]
fn find_matches_counts_chars_not_bytes() {
    // `é` is two bytes; the match after it starts at char 1, not byte 2.
    assert_eq!(find_matches("éxé", "x", true, false), vec![1..2]);
    assert_eq!(find_matches("ação ação", "ção", true, false), vec![1..4, 6..9]);
}

#[test]
fn find_matches_ignores_case_unless_asked() {
    assert_eq!(
        find_matches("Foo fOO foo", "foo", false, false),
        vec![0..3, 4..7, 8..11]
    );
    assert_eq!(find_matches("Foo fOO foo", "foo", true, false), vec![8..11]);
    assert_eq!(find_matches("AÇÃO ação", "ação", false, false), vec![0..4, 5..9]);
}

#[test]
fn find_matches_whole_word_skips_matches_inside_identifiers() {
    let text = "count counter recount count_x count.";
    assert_eq!(find_matches(text, "count", true, false).len(), 5);
    assert_eq!(find_matches(text, "count", true, true), vec![0..5, 30..35]);
}

#[test]
fn find_matches_does_not_overlap() {
    assert_eq!(find_matches("aaaa", "aa", true, false), vec![0..2, 2..4]);
}

#[test]
fn find_matches_with_an_empty_or_longer_query_finds_nothing() {
    assert!(find_matches("abc", "", true, false).is_empty());
    assert!(find_matches("abc", "abcd", true, false).is_empty());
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

    state.case_sensitive = true;
    state.query = "A".to_string();
    assert!(state.matches(2, || "a a a".to_string()).is_empty());
}
