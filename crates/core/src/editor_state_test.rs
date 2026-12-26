use super::*;

#[test]
fn reopening_same_file_focuses_existing_tab_without_duplicating() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    let first_index = state.open_tab(path.clone()).unwrap();
    let second_index = state.open_tab(path).unwrap();

    assert_eq!(first_index, second_index);
    assert_eq!(state.open_tabs.len(), 1);
    assert_eq!(state.active_tab, Some(first_index));
}

#[test]
fn opening_a_tab_within_an_open_project_records_its_root() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_project(dir.path().to_path_buf()).unwrap();
    let index = state.open_tab(a).unwrap();

    assert_eq!(state.open_tabs[index].project_root, Some(dir.path().to_path_buf()));
}

#[test]
fn opening_a_tab_with_no_project_open_records_no_root() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    let index = state.open_tab(a).unwrap();

    assert_eq!(state.open_tabs[index].project_root, None);
}

#[test]
fn closing_active_tab_selects_sensible_neighbor() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let b = test_support::placeholder_java_file(dir.path(), "B.java");
    let c = test_support::placeholder_java_file(dir.path(), "C.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_tab(a).unwrap();
    state.open_tab(b).unwrap();
    state.open_tab(c).unwrap();
    // active_tab is now Some(2) (C.java)

    state.focus_tab(1); // focus B.java
    state.close_tab(1); // close B.java: next tab (C.java, now at index 1) becomes active
    assert_eq!(state.active_tab, Some(1));
    assert_eq!(state.open_tabs[1].path().file_name().unwrap(), "C.java");

    state.close_tab(1); // close C.java, the only remaining tab is A.java at index 0
    assert_eq!(state.active_tab, Some(0));

    state.close_tab(0); // close last tab
    assert_eq!(state.active_tab, None);
    assert!(state.open_tabs.is_empty());
}

#[test]
fn reopen_last_closed_tab_restores_it_and_focuses_it() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let b = test_support::placeholder_java_file(dir.path(), "B.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_tab(a).unwrap();
    state.open_tab(b).unwrap();
    state.close_tab(1); // close B.java
    assert_eq!(state.open_tabs.len(), 1);

    let index = state.reopen_last_closed_tab().unwrap();
    assert_eq!(state.open_tabs.len(), 2);
    assert_eq!(state.active_tab, Some(index));
    assert_eq!(state.open_tabs[index].path().file_name().unwrap(), "B.java");
}

#[test]
fn reopen_last_closed_tab_pops_in_lifo_order() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let b = test_support::placeholder_java_file(dir.path(), "B.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_tab(a).unwrap();
    state.open_tab(b).unwrap();
    state.close_tab(0); // close A.java
    state.close_tab(0); // close B.java (now the only remaining tab)

    let first = state.reopen_last_closed_tab().unwrap();
    assert_eq!(state.open_tabs[first].path().file_name().unwrap(), "B.java");

    let second = state.reopen_last_closed_tab().unwrap();
    assert_eq!(state.open_tabs[second].path().file_name().unwrap(), "A.java");

    assert!(state.reopen_last_closed_tab().is_none());
}

#[test]
fn reopen_last_closed_tab_with_nothing_closed_is_a_no_op() {
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());
    assert!(state.reopen_last_closed_tab().is_none());
}

#[test]
fn reopening_a_tab_already_open_focuses_it_instead_of_duplicating() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_tab(a.clone()).unwrap();
    state.close_tab(0);
    // Reopened manually (e.g. via the side panel) before Ctrl+Shift+T.
    let manual_index = state.open_tab(a).unwrap();

    let index = state.reopen_last_closed_tab().unwrap();
    assert_eq!(index, manual_index);
    assert_eq!(state.open_tabs.len(), 1);
}

#[test]
fn closed_tabs_is_capped_and_drops_the_oldest() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    let paths: Vec<PathBuf> = (0..=MAX_CLOSED_TABS)
        .map(|i| test_support::placeholder_java_file(dir.path(), &format!("F{i}.java")))
        .collect();
    for path in &paths {
        state.open_tab(path.clone()).unwrap();
    }
    // Close them oldest-first (F0.java, F1.java, ...) — one more close
    // than the cap allows.
    for _ in 0..paths.len() {
        state.close_tab(0);
    }

    assert_eq!(state.closed_tabs.len(), MAX_CLOSED_TABS);
    assert!(
        state
            .closed_tabs
            .iter()
            .all(|doc| doc.path().file_name().unwrap() != "F0.java"),
        "the oldest closed tab should have been evicted to stay under the cap"
    );
    let most_recent = state
        .closed_tabs
        .last()
        .unwrap()
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(most_recent, format!("F{MAX_CLOSED_TABS}.java"));
}

#[test]
fn open_project_clears_closed_tabs_from_the_previous_project() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_tab(a).unwrap();
    state.close_tab(0);
    assert_eq!(state.closed_tabs.len(), 1);

    let other_project_dir = tempfile::tempdir().unwrap();
    state.open_project(other_project_dir.path().to_path_buf()).unwrap();

    assert!(state.closed_tabs.is_empty());
}

#[test]
fn a_tab_of_the_project_left_behind_cannot_be_reopened_in_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let other = tempfile::tempdir().unwrap();
    let b = test_support::placeholder_java_file(other.path(), "B.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_project(dir.path().to_path_buf()).unwrap();
    state.open_tab(a).unwrap();
    assert!(!state.is_tab_of_another_project(0));
    state.open_project(other.path().to_path_buf()).unwrap();
    state.open_tab(b.clone()).unwrap();
    assert!(state.is_tab_of_another_project(0));
    assert!(!state.is_tab_of_another_project(1));

    state.close_tab(0);
    state.close_tab(0);

    let closed: Vec<&Path> = state.closed_tabs.iter().map(Document::path).collect();
    assert_eq!(closed, [b.as_path()]);
}

#[test]
fn a_tab_opened_without_a_project_belongs_to_none() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_tab(a).unwrap();
    state.open_project(dir.path().to_path_buf()).unwrap();

    assert!(!state.is_tab_of_another_project(0));
}

#[test]
fn new_terminal_tab_appends_and_focuses_it_independently_of_file_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());

    state.open_tab(a).unwrap();
    let index = state.new_terminal_tab();

    assert_eq!(state.terminal_tabs.len(), 1);
    assert_eq!(state.terminal_tabs[index].title, "Terminal 1");
    assert_eq!(state.active_terminal, Some(0));
    // A terminal session never touches the file-tab fields at all.
    assert_eq!(state.active_tab, Some(0));
    assert_eq!(state.open_tabs.len(), 1);
}

#[test]
fn close_terminal_tab_selects_sensible_neighbor() {
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());
    state.new_terminal_tab(); // 0
    state.new_terminal_tab(); // 1
    state.new_terminal_tab(); // 2, active

    state.close_terminal_tab(1); // close the middle one, not the active one
    assert_eq!(state.active_terminal, Some(1), "index 2 shifted down to 1");

    state.close_terminal_tab(1); // now closes the (shifted) active one
    assert_eq!(state.active_terminal, Some(0));

    state.close_terminal_tab(0);
    assert_eq!(state.active_terminal, None);
    assert!(state.terminal_tabs.is_empty());
}

#[test]
fn closing_a_terminal_tab_never_pushes_onto_closed_tabs() {
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());
    state.new_terminal_tab();
    state.close_terminal_tab(0);

    assert!(
        state.closed_tabs.is_empty(),
        "a closed terminal session has nothing to reopen, unlike a file tab"
    );
}

fn state_with_tabs(names: &[&str]) -> (tempfile::TempDir, EditorState) {
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());
    for name in names {
        let path = test_support::placeholder_java_file(dir.path(), name);
        state.open_tab(path).unwrap();
    }
    (dir, state)
}

#[test]
fn splitting_opens_a_second_pane_on_the_same_tab_and_focuses_it() {
    let (_dir, mut state) = state_with_tabs(&["A.java", "B.java"]);
    state.focus_tab(0); // pane 0 (and the whole app) on A.java

    state.split_editor();

    assert!(state.is_split());
    assert_eq!(state.focused_pane(), 1, "the new right pane takes focus");
    assert_eq!(state.pane_active(0), Some(0), "left pane still shows A.java");
    assert_eq!(state.pane_active(1), Some(0), "right pane opens on the same tab");
    assert_eq!(state.active_tab, Some(0), "active_tab mirrors the focused (right) pane");
}

#[test]
fn each_pane_switches_tabs_independently() {
    let (_dir, mut state) = state_with_tabs(&["A.java", "B.java", "C.java"]);
    state.focus_tab(0);
    state.split_editor(); // right pane focused, both on A.java

    state.focus_tab(2); // right pane -> C.java
    assert_eq!(state.pane_active(1), Some(2));
    assert_eq!(state.pane_active(0), Some(0), "left pane is untouched");

    state.focus_pane(0);
    assert_eq!(
        state.active_tab,
        Some(0),
        "focusing the left pane restores its own active tab"
    );
    state.focus_tab(1); // left pane -> B.java
    assert_eq!(state.pane_active(0), Some(1));
    assert_eq!(state.pane_active(1), Some(2), "right pane is untouched");
}

#[test]
fn closing_a_tab_reindexes_both_panes() {
    let (_dir, mut state) = state_with_tabs(&["A.java", "B.java", "C.java"]);
    state.focus_tab(0);
    state.split_editor();
    state.focus_tab(2); // right pane on C.java (index 2)
    state.focus_pane(0); // focus left pane, on A.java (index 0)

    state.close_tab(1); // remove B.java; C.java shifts 2 -> 1

    assert_eq!(state.pane_active(0), Some(0), "left pane still on A.java");
    assert_eq!(state.pane_active(1), Some(1), "right pane's C.java followed the shift");
    assert_eq!(state.active_tab, Some(0), "focused (left) pane's active is mirrored");
}

#[test]
fn closing_a_panes_own_active_tab_moves_it_to_a_neighbor() {
    let (_dir, mut state) = state_with_tabs(&["A.java", "B.java"]);
    state.focus_tab(0);
    state.split_editor();
    state.focus_tab(1); // right pane on B.java (index 1)

    state.close_tab(1); // close the right pane's own active tab

    assert_eq!(
        state.pane_active(1),
        Some(0),
        "right pane falls back to the remaining tab"
    );
    assert_eq!(state.pane_active(0), Some(0), "left pane still on A.java");
}

#[test]
fn unsplitting_keeps_the_focused_panes_active_tab() {
    let (_dir, mut state) = state_with_tabs(&["A.java", "B.java"]);
    state.focus_tab(0);
    state.split_editor();
    state.focus_tab(1); // right pane on B.java, focused

    state.unsplit();

    assert!(!state.is_split());
    assert_eq!(state.focused_pane(), 0);
    assert_eq!(
        state.active_tab,
        Some(1),
        "the focused pane's B.java survives the collapse"
    );
    assert_eq!(state.pane_active(1), None, "there is no second pane once collapsed");
}

#[test]
fn split_editor_is_a_no_op_when_already_split() {
    let (_dir, mut state) = state_with_tabs(&["A.java", "B.java"]);
    state.focus_tab(0);
    state.split_editor();
    state.focus_tab(1); // right pane -> B.java

    state.split_editor(); // second call must not reset the panes

    assert_eq!(state.pane_active(1), Some(1), "an already-split editor is left as-is");
}

fn breakpoint_on(line: usize) -> Breakpoints {
    Breakpoints::from([(line, crate::Breakpoint::OnHit(2))])
}

#[test]
fn a_files_breakpoints_outlive_its_tab_however_it_is_opened_again() {
    let (dir, mut state) = state_with_tabs(&["A.java"]);
    let path = dir.path().join("A.java");
    state.open_tabs[0].breakpoints = breakpoint_on(0);

    state.close_tab(0);
    assert_eq!(*state.closed_breakpoints[&path].current(), breakpoint_on(0));
    state.open_tab(path.clone()).unwrap();
    assert_eq!(state.open_tabs[0].breakpoints, breakpoint_on(0));
    assert!(state.closed_breakpoints.is_empty(), "an open file's are its document's alone");

    // The tab closed first still holds the one removed since.
    state.open_tabs[0].breakpoints.clear();
    state.close_tab(0);
    state.reopen_last_closed_tab().unwrap();
    state.close_tab(0);
    state.reopen_last_closed_tab().unwrap();
    assert!(state.open_tabs[0].breakpoints.is_empty());
}

#[test]
fn a_breakpoint_stored_without_its_text_is_dropped_only_past_the_end_of_its_file() {
    let (dir, mut state) = state_with_tabs(&["A.java"]);
    state.close_tab(0);
    let mut breakpoints = breakpoint_on(0);
    breakpoints.extend(breakpoint_on(500));
    state.closed_breakpoints.insert(dir.path().join("A.java"), ClosedBreakpoints::without_text(breakpoints));

    state.open_tab(dir.path().join("A.java")).unwrap();
    assert_eq!(state.open_tabs[0].breakpoints, breakpoint_on(0));
}

#[test]
fn a_debugger_hears_of_open_files_and_of_the_projects_closed_ones() {
    let (dir, mut state) = state_with_tabs(&["A.java"]);
    let (open, closed) = (dir.path().join("A.java"), dir.path().join("B.java"));
    state.closed_breakpoints.insert(closed.clone(), ClosedBreakpoints::without_text(breakpoint_on(3)));
    state.closed_breakpoints.insert(PathBuf::from("/elsewhere/C.java"), ClosedBreakpoints::without_text(breakpoint_on(3)));
    let known = |state: &EditorState| state.breakpoints().map(|(path, _)| path.to_path_buf()).collect::<Vec<_>>();

    assert_eq!(known(&state), std::slice::from_ref(&open), "no project is open");
    state.open_project(dir.path().to_path_buf()).unwrap();
    assert_eq!(known(&state), [open, closed]);
}

#[test]
fn closed_files_breakpoints_follow_a_rename_and_go_with_a_deletion() {
    let mut state = EditorState::new();
    for path in ["/p/a/A.java", "/p/a/B.java", "/p/ab/C.java"] {
        state.closed_breakpoints.insert(PathBuf::from(path), ClosedBreakpoints::without_text(breakpoint_on(1)));
    }
    let paths = |state: &EditorState| state.closed_breakpoints.keys().map(|p| p.display().to_string().replace('\\', "/")).collect::<Vec<_>>();

    state.move_closed_breakpoints(Path::new("/p/a"), Some(Path::new("/p/z")));
    assert_eq!(paths(&state), ["/p/ab/C.java", "/p/z/A.java", "/p/z/B.java"]);
    state.move_closed_breakpoints(Path::new("/p/z/A.java"), Some(Path::new("/p/z/D.java")));
    assert_eq!(paths(&state), ["/p/ab/C.java", "/p/z/B.java", "/p/z/D.java"]);
    state.move_closed_breakpoints(Path::new("/p/z"), None);
    assert_eq!(paths(&state), ["/p/ab/C.java"]);
}

/// Where the closed `path`'s breakpoints are, as a debugger is told.
fn closed_lines(state: &EditorState, path: &Path) -> Vec<usize> {
    state.closed_breakpoints[path].current().keys().copied().collect()
}

#[test]
fn a_closed_files_breakpoints_follow_what_it_says_on_disk() {
    let (dir, mut state) = state_with_tabs(&["A.java"]);
    let path = dir.path().join("A.java");
    state.open_tabs[0].buffer.replace(ropey::Rope::from_str("one\ntwo\nthree\n"));
    state.open_tabs[0].saved_buffer = state.open_tabs[0].buffer.rope().clone();
    state.open_tabs[0].breakpoints = breakpoint_on(1);
    state.close_tab(0);

    std::fs::write(&path, "zero\none\ntwo\nthree\n").unwrap();
    state.follow_closed_file(&path, "zero\none\ntwo\nthree\n");
    assert_eq!(closed_lines(&state, &path), [2]);

    // Changed while its project was not open, so with nobody looking.
    std::fs::write(&path, "x\ny\nzero\none\ntwo\nthree\n").unwrap();
    state.open_project(dir.path().to_path_buf()).unwrap();
    assert_eq!(closed_lines(&state, &path), [4]);

    std::fs::write(&path, "two\nthree\n").unwrap();
    state.open_tab(path).unwrap();
    assert_eq!(state.open_tabs[0].breakpoints, breakpoint_on(0));
}

#[test]
fn closing_a_tab_without_saving_puts_its_breakpoints_where_the_file_has_them() {
    let (dir, mut state) = state_with_tabs(&["A.java"]);
    let path = dir.path().join("A.java");
    let on_disk = std::fs::read_to_string(&path).unwrap();
    state.open_tabs[0].buffer.replace(ropey::Rope::from_str(&format!("// unsaved\n{on_disk}")));
    state.open_tabs[0].breakpoints = breakpoint_on(1);

    state.close_tab(0);
    assert_eq!(closed_lines(&state, &path), [0]);
    state.reopen_last_closed_tab().unwrap();
    assert_eq!(state.open_tabs[0].breakpoints, breakpoint_on(1), "the unsaved line is back too");
}

/// Four tabs, `A` to `D`, the last one active.
fn four_tabs(dir: &tempfile::TempDir) -> EditorState {
    let mut state = EditorState::with_languages(fg_languages::builtin_registry());
    for name in ["A.java", "B.java", "C.java", "D.java"] {
        state.open_tab(test_support::placeholder_java_file(dir.path(), name)).unwrap();
    }
    state
}

#[test]
fn a_tab_with_a_window_of_its_own_leaves_the_main_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = four_tabs(&dir);

    state.move_to_window(3);

    assert_eq!(state.windows(), [3]);
    assert_eq!(state.active_tab, Some(3), "its window is the one used");
    assert_eq!(state.pane_active(0), Some(2), "the main one shows a neighbor");
    assert_eq!(state.shown_tabs().collect::<Vec<_>>(), [2, 3]);

    state.focus_main_window();
    assert_eq!(state.active_tab, Some(2));
    state.focus_tab(0);
    assert_eq!((state.active_tab, state.pane_active(0)), (Some(0), Some(0)));
    state.focus_tab(3);
    assert_eq!((state.active_tab, state.pane_active(0)), (Some(3), Some(0)), "opened again: its window");

    state.move_to_main_window(3);
    assert!(state.windows().is_empty());
    assert_eq!((state.active_tab, state.pane_active(0)), (Some(3), Some(3)));
}

#[test]
fn closing_tabs_keeps_the_windows_on_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = four_tabs(&dir);
    state.move_to_window(1);
    state.move_to_window(3);

    state.close_tab(0);
    assert_eq!(state.windows(), [0, 2]);
    assert_eq!((state.active_tab, state.pane_active(0)), (Some(2), Some(1)), "D's window, and C");

    // The main window has none left: a window's is not taken for it.
    state.close_tab(1);
    assert_eq!(state.windows(), [0, 1]);
    assert_eq!((state.active_tab, state.pane_active(0)), (Some(1), None));

    // A closed tab's window goes with it.
    state.close_tab(1);
    assert_eq!(state.windows(), [0]);
    assert_eq!(state.active_tab, None);
}

#[test]
fn a_split_goes_on_beside_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = four_tabs(&dir);
    state.split_editor();
    state.focus_tab(1);

    state.move_to_window(3);
    assert_eq!([state.pane_active(0), state.pane_active(1)], [Some(2), Some(1)]);

    state.focus_pane(0);
    assert_eq!(state.active_tab, Some(2), "a press in the main window");
    state.focus_tab(3);
    state.unsplit();
    assert_eq!((state.active_tab, state.pane_active(0)), (Some(3), Some(2)));
}
