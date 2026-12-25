//! What of a session is there again after a restart.

use std::path::Path;

use eframe::Storage as _;

use super::FakeStorage;
use crate::app::session::parse_breakpoints;
use crate::app::storage_keys::OPEN_TABS_KEY;
use crate::app::*;

#[test]
fn breakpoints_stored_before_their_lines_were_are_still_read() {
    let stored = r#"{"/p/A.java":{"11":"Always","12":{"OnHit":3}}}"#;
    let read = parse_breakpoints(stored);
    let expected = [(11, fg_core::Breakpoint::Always), (12, fg_core::Breakpoint::OnHit(3))].into();
    assert_eq!(*read[Path::new("/p/A.java")].current(), expected);
    assert!(parse_breakpoints("not json").is_empty());
}

#[test]
fn an_open_file_changed_between_two_sessions_opens_with_its_breakpoints_on_their_code() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "A.java");
    let mut state = test_support::editor_state();
    state.open_tab(path.clone()).unwrap();
    state.open_tabs[0].breakpoints = [(0, fg_core::Breakpoint::Always)].into();
    let mut storage = FakeStorage::default();
    persist_session(&mut storage, &state, &[]);

    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("import a.B;\n{text}")).unwrap();
    let mut restored = test_support::editor_state();
    restore_session(&storage, &mut restored, &mut Vec::new(), &mut None);

    assert_eq!(restored.open_tabs[0].breakpoints, [(1, fg_core::Breakpoint::Always)].into());
}

#[test]
fn persisted_session_round_trips_open_tabs_and_active_tab() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let b = test_support::placeholder_java_file(dir.path(), "B.java");

    let mut state = test_support::editor_state();
    state.open_tab(a.clone()).unwrap();
    state.open_tab(b.clone()).unwrap();
    state.focus_tab(0); // B was opened last (and thus focused); explicitly refocus A

    let mut storage = FakeStorage::default();
    persist_session(&mut storage, &state, &[]);

    let mut restored_state = test_support::editor_state();
    let mut restored_parsers: Vec<Option<IncrementalParser>> = Vec::new();
    restore_session(&storage, &mut restored_state, &mut restored_parsers, &mut None);

    let restored_paths: Vec<&Path> = restored_state.open_tabs.iter().map(|doc| doc.path()).collect();
    assert_eq!(restored_paths, vec![a.as_path(), b.as_path()]);
    assert_eq!(restored_parsers.len(), 2);
    assert_eq!(restored_state.active_tab, Some(0));
    assert_eq!(restored_state.open_tabs[0].path(), a.as_path());
}

#[test]
fn breakpoints_survive_a_restart_in_open_and_closed_files_and_watches_do_too() {
    use fg_core::{Breakpoint, Breakpoints, ClosedBreakpoints};
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");
    let closed = dir.path().join("Closed.java");
    let kinds = Breakpoints::from([
        (2, Breakpoint::Always),
        (3, Breakpoint::When("a == \"b\"".to_string())),
        (4, Breakpoint::OnHit(7)),
        (5, Breakpoint::Log("é {x}\n".to_string())),
    ]);
    let mut state = test_support::editor_state();
    state.open_tab(a).unwrap();
    state.open_tabs[0].breakpoints = Breakpoints::from([(0, Breakpoint::OnHit(2))]);
    let text = "0\n1\n2\n3\n4\n5\n";
    state.closed_breakpoints.insert(closed.clone(), ClosedBreakpoints::new(kinds.clone(), text));
    let watches = vec!["a == \"b\"".to_string(), "é".to_string()];
    state.watches = [(dir.path().to_path_buf(), watches), (closed.clone(), Vec::new())].into();
    state.chosen_run_configs = [(dir.path().to_path_buf(), "dev".to_string())].into();
    let classes = vec!["java.io.IOException".to_string()];
    state.exception_classes = [("java".to_string(), [(dir.path().to_path_buf(), classes), (closed.clone(), Vec::new())].into())].into();
    state.exception_filters = [("java".to_string(), vec!["caught".to_string()]), ("debugpy".to_string(), Vec::new())].into();

    let mut storage = FakeStorage::default();
    persist_session(&mut storage, &state, &[]);
    let mut restored = test_support::editor_state();
    restore_session(&storage, &mut restored, &mut Vec::new(), &mut None);

    assert_eq!(restored.open_tabs[0].breakpoints, state.open_tabs[0].breakpoints);
    let restored_closed = &restored.closed_breakpoints[&closed];
    assert_eq!(restored_closed.within(text), kinds);
    assert_eq!(restored_closed.within(&format!("new\n{text}")).into_keys().collect::<Vec<_>>(), [3, 4, 5, 6]);
    state.watches.retain(|_, watches| !watches.is_empty());
    assert_eq!(restored.watches, state.watches);
    assert_eq!(restored.chosen_run_configs, state.chosen_run_configs);
    assert_eq!(restored.exception_filters, state.exception_filters);
    state.exception_classes.get_mut("java").unwrap().retain(|_, classes| !classes.is_empty());
    assert_eq!(restored.exception_classes, state.exception_classes);
}

#[test]
fn a_librarys_source_is_read_only_again_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let own = test_support::placeholder_java_file(dir.path(), "Own.java");
    let uri = "jdt://contents/lib.jar/org.library/ReadOnlyAfterRestart.class?=x";
    let library = crate::goto_definition::virtual_cache_path(uri, "java").unwrap();
    std::fs::create_dir_all(library.parent().unwrap()).unwrap();
    std::fs::write(&library, "class ReadOnlyAfterRestart {}\n").unwrap();

    let mut storage = FakeStorage::default();
    storage.set_string(OPEN_TABS_KEY, format!("{}\n{}", own.display(), library.display()));
    let mut restored = test_support::editor_state();
    restore_session(&storage, &mut restored, &mut Vec::new(), &mut None);
    std::fs::remove_file(&library).unwrap();

    let read_only: Vec<bool> = restored.open_tabs.iter().map(|doc| doc.read_only).collect();
    assert_eq!(read_only, [false, true]);
}

#[test]
fn restore_session_skips_tabs_whose_file_no_longer_exists() {
    let dir = tempfile::tempdir().unwrap();
    let kept = test_support::placeholder_java_file(dir.path(), "Kept.java");
    let deleted = dir.path().join("Deleted.java");

    let mut storage = FakeStorage::default();
    let open_tabs = format!("{}\n{}", kept.display(), deleted.display());
    storage.set_string(OPEN_TABS_KEY, open_tabs);

    let mut state = test_support::editor_state();
    let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();
    restore_session(&storage, &mut state, &mut parsers, &mut None);

    assert_eq!(state.open_tabs.len(), 1);
    assert_eq!(state.open_tabs[0].path(), kept.as_path());
    assert_eq!(parsers.len(), 1);
}

#[test]
fn restore_session_with_no_saved_keys_is_a_no_op() {
    let storage = FakeStorage::default();
    let mut state = test_support::editor_state();
    let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();

    restore_session(&storage, &mut state, &mut parsers, &mut None);

    assert!(state.open_tabs.is_empty());
    assert!(parsers.is_empty());
    assert_eq!(state.active_tab, None);
}
