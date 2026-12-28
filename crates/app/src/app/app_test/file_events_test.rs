//! Files changed on the disk under open tabs.

use fg_core::ClosedBreakpoints;

use crate::app::disk_changes::{DiskChanges, FileEvents};
use crate::app::*;
use crate::file_watch;

/// Takes in the events queued in `rx`, waiting for the files to be read.
fn process_file_events(
    rx: &std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    conflicts: &mut HashSet<PathBuf>,
    deleted: &mut HashSet<PathBuf>,
) -> FileEvents {
    let mut changes = DiskChanges::default();
    let events = changes.observe(rx, state);
    follow(&mut changes, state, parsers, conflicts, deleted);
    follow(&mut changes, state, parsers, conflicts, deleted);
    assert_eq!(changes.unread().count(), 0);
    events
}

/// One frame of `changes`, and the wait for what it has read.
fn follow(
    changes: &mut DiskChanges,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    conflicts: &mut HashSet<PathBuf>,
    deleted: &mut HashSet<PathBuf>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    changes.follow(state, parsers, conflicts, deleted, &mut DiffState::default(), None, move || {
        let _ = tx.send(());
    });
    // Without anything to read `tx` is dropped, which ends the wait too.
    let _ = rx.recv();
}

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
    );

    assert!(conflicts.is_empty());
    assert!(deleted.is_empty());
    assert!(!events.tree_changed);
    assert_eq!(events.changed, file_watch::ChangedFiles::from([(unrelated, false)]));
}

/// What was read may be older than the save that came meanwhile.
#[test]
fn a_file_saved_while_it_was_being_read_is_not_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];
    let (mut conflicts, mut deleted) = (HashSet::new(), HashSet::new());
    let mut changes = DiskChanges::default();
    let (tx, rx) = std::sync::mpsc::channel();

    std::fs::write(&path, "class Theirs {}\n").unwrap();
    tx.send(modify_event(path.clone())).unwrap();
    changes.observe(&rx, &state);
    follow(&mut changes, &mut state, &mut parsers, &mut conflicts, &mut deleted);
    assert_eq!(changes.unread().collect::<Vec<_>>(), [&path], "not to be saved over by itself");

    state.open_tabs[index].buffer.insert(0, "// mine\n");
    state.open_tabs[index].save(&fg_core::SaveOptions::default()).unwrap();
    let saved = state.open_tabs[index].buffer.to_string();
    follow(&mut changes, &mut state, &mut parsers, &mut conflicts, &mut deleted);

    assert_eq!(state.open_tabs[index].buffer.to_string(), saved);
    assert!(conflicts.is_empty() && deleted.is_empty());
    assert_eq!(changes.unread().count(), 0);
}

/// Edits made while the file was being read count: it is a conflict then.
#[test]
fn a_file_edited_while_it_was_being_read_is_a_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];
    let (mut conflicts, mut deleted) = (HashSet::new(), HashSet::new());
    let mut changes = DiskChanges::default();
    let (tx, rx) = std::sync::mpsc::channel();

    std::fs::write(&path, "class Theirs {}\n").unwrap();
    tx.send(modify_event(path.clone())).unwrap();
    changes.observe(&rx, &state);
    follow(&mut changes, &mut state, &mut parsers, &mut conflicts, &mut deleted);
    state.open_tabs[index].buffer.insert(0, "// mine\n");
    follow(&mut changes, &mut state, &mut parsers, &mut conflicts, &mut deleted);

    assert!(conflicts.contains(&path));
    assert!(state.open_tabs[index].buffer.to_string().starts_with("// mine\n"));
}

#[test]
fn process_file_events_sees_a_rename_as_a_change_of_the_tree() {
    use notify::event::{ModifyKind, RenameMode};
    let dir = tempfile::tempdir().unwrap();
    let new = test_support::placeholder_java_file(dir.path(), "New.java");
    let old = dir.path().join("Old.java");
    let (tx, rx) = std::sync::mpsc::channel();
    let kind = notify::EventKind::Modify(ModifyKind::Name(RenameMode::Both));
    tx.send(Ok(notify::Event::new(kind).add_path(old.clone()).add_path(new.clone()))).unwrap();
    let events =
        process_file_events(&rx, &mut test_support::editor_state(), &mut [], &mut HashSet::new(), &mut HashSet::new());
    assert!(events.tree_changed);
    assert_eq!(events.changed.get(&new), Some(&true), "the new name is a file that came to be");
    assert_eq!(events.changed.get(&old), Some(&false));
}

/// Neither is the file gone, nor may auto-save write over it.
#[test]
fn process_file_events_leaves_a_file_that_is_no_text_any_more_to_the_user() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];
    std::fs::write(&path, b"\xe7\xe3o").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(modify_event(path.clone())).unwrap();
    let (mut conflicts, mut deleted) = (HashSet::new(), HashSet::new());
    process_file_events(&rx, &mut state, &mut parsers, &mut conflicts, &mut deleted);
    assert!(conflicts.contains(&path));
    assert!(deleted.is_empty());
}

#[test]
fn process_file_events_follows_the_line_endings_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "one\ntwo\n").unwrap();
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    std::fs::write(&path, "one\r\ntwo\r\n").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(modify_event(path.clone())).unwrap();
    process_file_events(&rx, &mut state, &mut [None], &mut HashSet::new(), &mut HashSet::new());
    let doc = &mut state.open_tabs[index];
    assert_eq!(doc.buffer.to_string(), "one\ntwo\n");
    doc.save(&fg_core::SaveOptions::default()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\r\ntwo\r\n");
}
