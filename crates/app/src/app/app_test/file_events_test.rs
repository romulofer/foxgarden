//! Files changed on the disk under open tabs.

use fg_core::ClosedBreakpoints;

use crate::app::files::process_file_events;
use crate::app::*;
use crate::file_watch;

fn modify_event(path: PathBuf) -> notify::Result<notify::Event> {
    Ok(notify::Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Any)).add_path(path))
}

fn remove_event(path: PathBuf) -> notify::Result<notify::Event> {
    Ok(notify::Event::new(notify::EventKind::Remove(notify::event::RemoveKind::Any)).add_path(path))
}

#[test]
fn process_file_events_reloads_a_clean_tab_transparently() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];
    assert!(!state.open_tabs[index].is_dirty());

    std::fs::write(&path, "class Foo { /* changed externally */ }\n").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(modify_event(path.clone())).unwrap();

    let mut conflicts = HashSet::new();
    let mut deleted = HashSet::new();
    process_file_events(
        &rx,
        &mut state,
        &mut parsers,
        &mut conflicts,
        &mut deleted,
        &mut DiffState::default(),
        None,
    );

    assert_eq!(
        state.open_tabs[index].buffer.to_string(),
        "class Foo { /* changed externally */ }\n"
    );
    assert!(
        !state.open_tabs[index].is_dirty(),
        "a transparent reload must leave the tab clean"
    );
    assert!(conflicts.is_empty());
    assert!(deleted.is_empty());
}

#[test]
fn process_file_events_finds_a_closed_files_breakpoints_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let text = std::fs::read_to_string(&path).unwrap();
    let breakpoint = |line| fg_core::Breakpoints::from([(line, fg_core::Breakpoint::OnHit(2))]);
    let mut state = test_support::editor_state();
    state.closed_breakpoints.insert(path.clone(), ClosedBreakpoints::new(breakpoint(0), &text));

    std::fs::write(&path, format!("import a.B;\n\n{text}")).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(modify_event(path.clone())).unwrap();
    process_file_events(
        &rx,
        &mut state,
        &mut [],
        &mut HashSet::new(),
        &mut HashSet::new(),
        &mut DiffState::default(),
        None,
    );

    assert_eq!(*state.closed_breakpoints[&path].current(), breakpoint(2));
}

#[test]
fn process_file_events_flags_a_conflict_for_a_dirty_tab() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];
    state.open_tabs[index].buffer.insert(0, "// my local edit\n");
    assert!(state.open_tabs[index].is_dirty());
    let my_buffer_before = state.open_tabs[index].buffer.to_string();

    std::fs::write(&path, "class Foo { /* changed externally */ }\n").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(modify_event(path.clone())).unwrap();

    let mut conflicts = HashSet::new();
    let mut deleted = HashSet::new();
    process_file_events(
        &rx,
        &mut state,
        &mut parsers,
        &mut conflicts,
        &mut deleted,
        &mut DiffState::default(),
        None,
    );

    assert_eq!(
        state.open_tabs[index].buffer.to_string(),
        my_buffer_before,
        "a conflict must not overwrite local edits"
    );
    assert!(conflicts.contains(&path));
    assert!(deleted.is_empty());
}

#[test]
fn process_file_events_ignores_its_own_recent_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];

    // Simulates this app's own `Document::save()`: the buffer already
    // matches what's now on disk, so the event this triggers must be a
    // no-op, not a spurious reload.
    state.open_tabs[index].save(&fg_core::SaveOptions::default()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(modify_event(path.clone())).unwrap();

    let mut conflicts = HashSet::new();
    let mut deleted = HashSet::new();
    process_file_events(
        &rx,
        &mut state,
        &mut parsers,
        &mut conflicts,
        &mut deleted,
        &mut DiffState::default(),
        None,
    );

    assert!(!state.open_tabs[index].is_dirty());
    assert!(conflicts.is_empty());
    assert!(deleted.is_empty());
}

#[test]
fn process_file_events_marks_an_externally_deleted_tab() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];

    std::fs::remove_file(&path).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(remove_event(path.clone())).unwrap();

    let mut conflicts = HashSet::new();
    let mut deleted = HashSet::new();
    process_file_events(
        &rx,
        &mut state,
        &mut parsers,
        &mut conflicts,
        &mut deleted,
        &mut DiffState::default(),
        None,
    );

    assert!(deleted.contains(&path));
    assert!(conflicts.is_empty());
}

#[test]
fn process_file_events_only_lists_paths_with_no_open_tab() {
    let dir = tempfile::tempdir().unwrap();
    let unrelated = dir.path().join("Unrelated.java");
    std::fs::write(&unrelated, "class Unrelated {}\n").unwrap();
    let mut state = test_support::editor_state();
    let mut parsers = Vec::new();

    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(modify_event(unrelated.clone())).unwrap();
    tx.send(modify_event(unrelated.clone())).unwrap();

    let mut conflicts = HashSet::new();
    let mut deleted = HashSet::new();
    // Must not panic despite there being no open tabs at all.
    let events = process_file_events(
        &rx,
        &mut state,
        &mut parsers,
        &mut conflicts,
        &mut deleted,
        &mut DiffState::default(),
        None,
    );

    assert!(conflicts.is_empty());
    assert!(deleted.is_empty());
    assert!(!events.tree_changed);
    assert_eq!(events.changed, file_watch::ChangedFiles::from([(unrelated, false)]));
}
