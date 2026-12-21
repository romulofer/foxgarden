use std::time::{Duration, Instant};

use super::*;
use crate::glob::PathFilter;

fn query(text: &str) -> SearchQuery {
    SearchQuery {
        text: text.to_string(),
        ..SearchQuery::default()
    }
}

fn matcher(query: SearchQuery) -> Matcher {
    Matcher::new(&query).expect("a valid query")
}

fn positions(found: &[LineMatch]) -> Vec<(usize, usize)> {
    found.iter().map(|m| (m.line, m.column)).collect()
}

#[test]
fn matches_carry_their_line_column_and_the_line_without_its_indentation() {
    let text = "class A {\n    int count = 0;\n    void inc() { count++; }\n}\n";
    let found = matcher(query("count")).matches_in(text);
    assert_eq!(positions(&found), [(1, 8), (2, 17)]);
    assert_eq!(found[0].text, "int count = 0;");
    assert_eq!(&found[0].text[found[0].highlight.clone()], "count");
    assert_eq!(&found[1].text[found[1].highlight.clone()], "count");
}

#[test]
fn the_toggles_match_as_the_find_bar_does() {
    let text = "Count count recount\n";
    assert_eq!(matcher(query("count")).matches_in(text).len(), 3, "case is ignored by default");
    let case = SearchQuery {
        case_sensitive: true,
        ..query("count")
    };
    assert_eq!(positions(&matcher(case).matches_in(text)), [(0, 6), (0, 14)]);
    let word = SearchQuery {
        whole_word: true,
        ..query("count")
    };
    assert_eq!(positions(&matcher(word).matches_in(text)), [(0, 0), (0, 6)]);
    let regex = SearchQuery {
        regex: true,
        ..query("^c\\w+")
    };
    assert_eq!(positions(&matcher(regex).matches_in("count\n  cat\ncow\n")), [(0, 0), (2, 0)]);
}

#[test]
fn a_literal_query_is_not_read_as_a_regex() {
    assert_eq!(matcher(query("a.b(")).matches_in("axb( a.b(\n").len(), 1);
}

#[test]
fn an_empty_query_or_a_broken_regex_has_no_matcher() {
    assert!(Matcher::new(&query("")).is_none());
    assert!(Matcher::new(&SearchQuery { regex: true, ..query("(") }).is_none());
}

#[test]
fn columns_count_characters_and_crlf_lines_lose_their_return() {
    let found = matcher(query("x")).matches_in("çãx\r\nyx\r\n");
    assert_eq!(positions(&found), [(0, 2), (1, 1)]);
    assert_eq!(found[0].text, "çãx");
}

#[test]
fn a_long_line_is_cut_around_its_match() {
    let line = format!("{}needle{}", "a".repeat(500), "b".repeat(500));
    let found = matcher(query("needle")).matches_in(&line);
    let shown = &found[0];
    assert!(shown.text.starts_with('\u{2026}'));
    assert!(shown.text.len() < 400, "{}", shown.text.len());
    assert_eq!(&shown.text[shown.highlight.clone()], "needle");
    assert_eq!(shown.column, 500);
}

#[test]
fn a_match_running_past_its_line_is_shown_to_the_line_end() {
    let regex = SearchQuery {
        regex: true,
        ..query("b\\nc")
    };
    let found = matcher(regex).matches_in("ab\ncd\n");
    assert_eq!(positions(&found), [(0, 1)]);
    assert_eq!(&found[0].text[found[0].highlight.clone()], "b");
}

#[test]
fn replacing_rewrites_exactly_the_matches_the_search_found() {
    let text = "total subtotal Total\ntotal_sum total\n";
    let whole = SearchQuery {
        whole_word: true,
        ..query("total")
    };
    let m = matcher(whole);
    assert_eq!(m.matches_in(text).len(), 3);
    assert_eq!(
        m.replace_in(text, "sum"),
        ("sum subtotal sum\ntotal_sum sum\n".to_string(), 3),
        "case-insensitive and whole word, as searched"
    );
}

#[test]
fn a_literal_replacement_is_taken_as_typed_and_a_regex_one_uses_its_groups() {
    let text = "get(a) get(b)\n";
    assert_eq!(
        matcher(query("get(a)")).replace_in(text, "$1 x"),
        ("$1 x get(b)\n".to_string(), 1),
        "no group expansion without the regex option"
    );
    let regex = SearchQuery {
        regex: true,
        ..query(r"get\((\w)\)")
    };
    assert_eq!(matcher(regex).replace_in(text, "fetch(${1}1)"), ("fetch(a1) fetch(b1)\n".to_string(), 2));
}

#[test]
fn replacing_with_no_match_leaves_the_text_alone() {
    assert_eq!(matcher(query("absent")).replace_in("text\r\n", "x"), ("text\r\n".to_string(), 0));
}

#[test]
fn replacing_one_match_rewrites_only_the_one_listed_there() {
    let text = "naïve total\ntotal subtotal total\n";
    let m = matcher(query("total"));
    let found = m.matches_in(text);
    assert_eq!(positions(&found), [(0, 6), (1, 0), (1, 9), (1, 15)]);
    assert_eq!(
        m.replace_one_in(text, "sum", 1, 15),
        ("naïve total\ntotal subtotal sum\n".to_string(), 1)
    );
    assert_eq!(
        m.replace_one_in(text, "sum", 0, 6),
        ("naïve sum\ntotal subtotal total\n".to_string(), 1),
        "the column counts characters, not bytes"
    );
    let regex = SearchQuery {
        regex: true,
        ..query(r"(\w+)tal")
    };
    assert_eq!(
        matcher(regex).replace_one_in(text, "${1}tals", 1, 6),
        ("naïve total\ntotal subtotals total\n".to_string(), 1),
        "a regex replacement uses its groups"
    );
}

#[test]
fn a_match_no_longer_where_it_was_listed_is_left_alone() {
    let text = "total\nsub\n";
    let m = matcher(query("total"));
    for (line, column) in [(0, 1), (1, 0), (0, 9), (5, 0)] {
        assert_eq!(m.replace_one_in(text, "sum", line, column), (text.to_string(), 0), "{line}:{column}");
    }
    let whole = SearchQuery {
        whole_word: true,
        ..query("total")
    };
    assert_eq!(
        matcher(whole).replace_one_in("subtotal\n", "sum", 0, 3),
        ("subtotal\n".to_string(), 0),
        "a match the query would not list is not replaced either"
    );
}

fn collect(handle: &SearchHandle) -> (Vec<FileMatches>, bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut files = Vec::new();
    loop {
        for event in handle.poll() {
            match event {
                SearchEvent::File(file) => files.push(file),
                SearchEvent::Done { capped } => return (files, capped),
            }
        }
        assert!(Instant::now() < deadline, "the search never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn no_wake() -> Waker {
    Arc::new(|| {})
}

#[test]
fn a_search_reads_files_but_prefers_an_open_buffer_and_skips_binaries() {
    let dir = test_support::tempdir();
    let saved = test_support::write_file(dir.path(), "A.java", "needle on disk\n");
    let edited = test_support::write_file(dir.path(), "B.java", "nothing on disk\n");
    let binary = dir.path().join("blob.bin");
    std::fs::write(&binary, b"needle\0\x01").unwrap();
    let none = test_support::write_file(dir.path(), "C.java", "hay\n");
    let buffers = HashMap::from([(edited.clone(), "an unsaved needle\n".to_string())]);

    let handle = start(
        vec![saved.clone(), edited.clone(), binary, none],
        Scope::default(),
        buffers,
        matcher(query("needle")),
        no_wake(),
    );
    let (files, capped) = collect(&handle);
    assert!(!capped);
    let paths: Vec<&PathBuf> = files.iter().map(|f| &f.path).collect();
    assert_eq!(paths, [&saved, &edited]);
    assert_eq!(files[1].matches[0].text, "an unsaved needle");
}

#[test]
fn a_search_stops_at_the_match_cap() {
    let dir = test_support::tempdir();
    let line = "x\n".repeat(MAX_MATCHES * 2 / 3);
    let first = test_support::write_file(dir.path(), "a.txt", &line);
    let second = test_support::write_file(dir.path(), "b.txt", &line);
    let third = test_support::write_file(dir.path(), "c.txt", &line);

    let handle = start(vec![first, second, third], Scope::default(), HashMap::new(), matcher(query("x")), no_wake());
    let (files, capped) = collect(&handle);
    assert!(capped);
    assert_eq!(files.len(), 2);
    assert_eq!(files.iter().map(|f| f.matches.len()).sum::<usize>(), MAX_MATCHES);
}

#[test]
fn the_include_and_exclude_fields_narrow_the_files_read() {
    let dir = test_support::tempdir();
    let main = test_support::write_file(&dir.path().join("src"), "Main.java", "needle\n");
    let built = test_support::write_file(&dir.path().join("target/classes"), "Main.java", "needle\n");
    let notes = test_support::write_file(dir.path(), "notes.txt", "needle\n");
    let scope = Scope {
        root: dir.path().to_path_buf(),
        include: PathFilter::parse("*.java").unwrap(),
        exclude: PathFilter::parse("target").unwrap(),
    };

    let handle = start(vec![main.clone(), built, notes], scope, HashMap::new(), matcher(query("needle")), no_wake());

    let (files, _) = collect(&handle);
    assert_eq!(files.iter().map(|f| &f.path).collect::<Vec<_>>(), [&main]);
}

#[test]
fn a_match_knows_its_whole_length_even_past_its_line() {
    let regex = SearchQuery {
        regex: true,
        ..query(r"tot\w+\s+x")
    };
    let found = matcher(regex).matches_in("a total\nx\n");
    assert_eq!(found[0].length, "total\nx".chars().count());
    assert_eq!(matcher(query("é")).matches_in("café")[0].length, 1, "counted in characters");
}
