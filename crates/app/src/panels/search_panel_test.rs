use std::time::{Duration, Instant};

use fg_core::Document;

use super::*;

fn no_wake() -> Waker {
    Arc::new(|| {})
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, EditorState) {
    let dir = test_support::tempdir();
    for (name, text) in files {
        let path = dir.path().join(name);
        test_support::write_file(path.parent().unwrap(), path.file_name().unwrap().to_str().unwrap(), text);
    }
    let mut state = EditorState::default();
    state.open_project(dir.path().to_path_buf()).unwrap();
    (dir, state)
}

fn search(panel: &mut SearchPanelState, state: &EditorState, text: &str) {
    panel.query.text = text.to_string();
    panel.start(state, no_wake());
    let deadline = Instant::now() + Duration::from_secs(10);
    while panel.handle.is_some() {
        let events = panel.handle.as_ref().unwrap().poll();
        panel.receive(events);
        assert!(Instant::now() < deadline, "the search never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn results_are_listed_by_file_with_a_row_per_match() {
    let (_dir, state) = project(&[
        ("src/A.java", "int total;\ntotal = 1;\n"),
        ("src/B.java", "class B {}\n"),
        ("README.md", "the total\n"),
    ]);
    let mut panel = SearchPanelState::default();
    search(&mut panel, &state, "total");

    assert_eq!(panel.total, 3);
    assert_eq!(panel.files.len(), 2);
    let first_file = panel.rows.iter().position(|row| matches!(row, Row::File(_))).unwrap();
    assert_eq!(first_file, 0);
    assert_eq!(panel.rows.len(), 5, "two file rows and three match rows: {:?}", panel.rows);
    assert_eq!(panel.summary(), Some(msg::search_summary(3, 2)));
}

#[test]
fn an_unsaved_tab_is_searched_as_the_editor_shows_it() {
    let (dir, mut state) = project(&[("A.java", "class A {}\n")]);
    let path = dir.path().join("A.java");
    let mut doc = Document::open(path.clone(), &state.languages).unwrap();
    doc.buffer.replace(ropey::Rope::from_str("class A { int unsavedField; }\n"));
    state.open_tabs.push(doc);

    let mut panel = SearchPanelState::default();
    search(&mut panel, &state, "unsavedField");
    assert_eq!(panel.files.len(), 1);
    assert_eq!(panel.files[0].path, path);
}

#[test]
fn a_broken_regex_says_so_and_nothing_runs() {
    let (_dir, state) = project(&[("A.java", "class A {}\n")]);
    let mut panel = SearchPanelState::default();
    panel.query.regex = true;
    search(&mut panel, &state, "(");
    assert!(panel.invalid.is_some());
    assert_eq!(panel.summary().as_deref(), Some(t().editor.find_invalid_regex));
}

#[test]
fn the_summary_counts_in_words_that_fit() {
    let (_dir, state) = project(&[("A.java", "one two two\n"), ("B.java", "three\n")]);
    let mut panel = SearchPanelState::default();
    search(&mut panel, &state, "one");
    assert_eq!(panel.summary().as_deref(), Some(t().dock.search_one_result));
    search(&mut panel, &state, "two");
    assert_eq!(panel.summary(), Some(msg::search_summary_one_file(2)));
    search(&mut panel, &state, "e");
    assert_eq!(panel.summary(), Some(msg::search_summary(3, 2)));
}

#[test]
fn nothing_found_says_so() {
    let (_dir, state) = project(&[("A.java", "class A {}\n")]);
    let mut panel = SearchPanelState::default();
    search(&mut panel, &state, "absent");
    assert!(panel.rows.is_empty());
    assert_eq!(panel.summary().as_deref(), Some(t().dock.search_no_results));
}

#[test]
fn opening_with_a_selection_searches_it_at_once() {
    let mut panel = SearchPanelState::default();
    panel.open(Some("needle".to_string()));
    assert_eq!(panel.query.text, "needle");
    assert!(panel.focus_query);
    assert!(panel.edited_at.is_some_and(|at| at.elapsed() >= DEBOUNCE), "no debounce wait");

    // The same selection again keeps the results already shown.
    panel.edited_at = None;
    panel.open(Some("needle".to_string()));
    assert!(panel.edited_at.is_none());
}

#[test]
fn rows_show_paths_relative_to_the_project_with_forward_slashes() {
    let root = Path::new("/work/shop");
    assert_eq!(relative(root, &root.join("src").join("Main.java")), "src/Main.java");
}

#[test]
fn replace_all_is_offered_only_for_a_finished_search_with_every_match_listed() {
    let (_dir, state) = project(&[("a.txt", "one two one\n")]);
    let mut panel = SearchPanelState::default();
    assert!(!panel.can_replace(), "nothing searched yet");
    search(&mut panel, &state, "one");
    assert!(panel.can_replace());

    panel.edited_at = Some(Instant::now());
    assert!(!panel.can_replace(), "the query was edited since: the list is stale");
    panel.edited_at = None;
    panel.capped = true;
    assert!(!panel.can_replace(), "past the cap some matches are not listed");
}

#[test]
fn the_replace_request_names_the_listed_files_and_reads_escapes_only_for_a_regex() {
    let (dir, state) = project(&[("a.txt", "one\n"), ("b.txt", "one\n"), ("c.txt", "two\n")]);
    let mut panel = SearchPanelState {
        replacement: r"1\n".to_string(),
        ..SearchPanelState::default()
    };
    search(&mut panel, &state, "one");
    let request = panel.replace_all_request().expect("a valid query");
    let mut files = request.files.clone();
    files.sort();
    assert_eq!(files, [dir.path().join("a.txt"), dir.path().join("b.txt")]);
    assert_eq!(request.replacement, r"1\n", "a literal query takes the replacement as typed");

    panel.query.regex = true;
    assert_eq!(panel.replace_all_request().unwrap().replacement, "1\n");
}

#[test]
fn a_replace_says_what_it_did_and_searches_again() {
    let (_dir, state) = project(&[("a.txt", "one\n")]);
    let mut panel = SearchPanelState::default();
    search(&mut panel, &state, "one");
    panel.replaced(3, 2);
    assert_eq!(panel.notice.as_deref(), Some(msg::replaced_in_files(&msg::search_summary(3, 2)).as_str()));
    assert!(panel.edited_at.is_some_and(|at| at.elapsed() >= DEBOUNCE), "searched again on the next frame");
}

#[test]
fn the_exclude_field_leaves_its_files_out_and_a_broken_pattern_says_so() {
    let (_dir, state) = project(&[("src/A.java", "needle\n"), ("target/A.java", "needle\n"), ("b.txt", "needle\n")]);
    let mut panel = SearchPanelState {
        exclude: "target, *.txt".to_string(),
        ..SearchPanelState::default()
    };
    search(&mut panel, &state, "needle");
    assert_eq!(panel.summary().as_deref(), Some(t().dock.search_one_result));
    assert!(panel.files[0].path.ends_with("src/A.java"));

    panel.include = "{java".to_string();
    search(&mut panel, &state, "needle");
    assert_eq!(panel.summary(), Some(msg::search_invalid_glob("**/{java")));
    assert!(panel.handle.is_none() && !panel.can_replace());
}
