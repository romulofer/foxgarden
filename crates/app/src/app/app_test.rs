//! Unit tests for [`super`](app.rs), extracted verbatim from that
//! file's colocated `#[cfg(test)] mod tests` so the module file stays focused
//! on the code under test. Behavior-identical to the inline module it replaced.

mod auto_save_test;
mod file_events_test;
mod session_test;
mod settings_test;

use super::*;
use std::collections::HashMap;

use std::path::Path;

use crate::app::files::{close_tabs_under, handle_rename};
use crate::app::running::Launch;

/// Minimal in-memory `eframe::Storage`, so `restore_session`/
/// `persist_session` can be tested without a real `CreationContext`
/// (which needs a live windowing/render backend to construct).
#[derive(Default)]
struct FakeStorage(HashMap<String, String>);

impl eframe::Storage for FakeStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

#[test]
fn close_tabs_under_closes_every_tab_inside_a_deleted_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("pkg/sub")).unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "pkg/A.java");
    let b = test_support::placeholder_java_file(dir.path(), "pkg/sub/B.java");
    let root = test_support::placeholder_java_file(dir.path(), "Root.java");

    let mut state = test_support::editor_state();
    let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();
    for path in [&a, &b, &root] {
        state.open_tab(path.clone()).unwrap();
        parsers.push(None);
    }

    close_tabs_under(&mut state, &mut parsers, &dir.path().join("pkg"));

    let remaining: Vec<&Path> = state.open_tabs.iter().map(|doc| doc.path()).collect();
    assert_eq!(remaining, vec![root.as_path()]);
    assert_eq!(parsers.len(), 1);
}

#[test]
fn close_tabs_under_closes_a_single_file_by_exact_path() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "A.java");

    let mut state = test_support::editor_state();
    let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();
    state.open_tab(a.clone()).unwrap();
    parsers.push(None);

    close_tabs_under(&mut state, &mut parsers, &a);

    assert!(state.open_tabs.is_empty());
    assert!(parsers.is_empty());
}

#[test]
fn handle_rename_repoints_every_tab_inside_a_renamed_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("old_pkg/sub")).unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "old_pkg/A.java");
    let b = test_support::placeholder_java_file(dir.path(), "old_pkg/sub/B.java");

    let mut state = test_support::editor_state();
    let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();
    for path in [&a, &b] {
        let index = state.open_tab(path.clone()).unwrap();
        parsers.push(tabs::open_parser_for(&mut state.open_tabs[index]));
    }

    let old_pkg = dir.path().join("old_pkg");
    let new_pkg = dir.path().join("new_pkg");
    handle_rename(&mut state, &mut parsers, &old_pkg, &new_pkg);

    let repointed: Vec<PathBuf> = state.open_tabs.iter().map(|doc| doc.path().to_path_buf()).collect();
    assert_eq!(repointed, vec![new_pkg.join("A.java"), new_pkg.join("sub/B.java")]);
}

#[test]
fn renaming_the_open_file_itself_leaves_it_saveable() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "Old.java");

    let mut state = test_support::editor_state();
    let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();
    let index = state.open_tab(a.clone()).unwrap();
    parsers.push(tabs::open_parser_for(&mut state.open_tabs[index]));
    state.open_tabs[index].buffer.insert(0, "// edited\n");

    let new_path = dir.path().join("New.java");
    std::fs::rename(&a, &new_path).unwrap();
    handle_rename(&mut state, &mut parsers, &a, &new_path);

    let mut last_error = None;
    tabs::save_active_tab(&egui::Context::default(), &mut state, &mut parsers, &mut last_error, &fg_core::SaveOptions::default());

    assert_eq!(last_error, None, "save produced an error: {last_error:?}");
    assert_eq!(
        std::fs::read_to_string(&new_path).unwrap(),
        "// edited\nclass Old.java {}\n"
    );
}

#[test]
fn handle_rename_repoints_a_single_tab_by_exact_path() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_support::placeholder_java_file(dir.path(), "Old.java");

    let mut state = test_support::editor_state();
    let mut parsers: Vec<Option<IncrementalParser>> = Vec::new();
    state.open_tab(a.clone()).unwrap();
    parsers.push(tabs::open_parser_for(&mut state.open_tabs[0]));

    let new_path = dir.path().join("New.java");
    handle_rename(&mut state, &mut parsers, &a, &new_path);

    assert_eq!(state.open_tabs[0].path(), new_path.as_path());
    // `Path`'s `==` normalizes away a trailing separator, so it alone
    // wouldn't have caught `new.join("")` producing "New.java/" — the
    // OS-facing representation has to be checked too.
    assert_eq!(state.open_tabs[0].path().as_os_str(), new_path.as_os_str());
}

#[test]
fn resolve_pending_navigation_converts_byte_to_char_offset_and_clears_the_field() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Foo.java");
    // "café"'s `é` is 2 bytes, so `bar`'s byte offset and char offset
    // genuinely differ — a real test of the conversion, not a coincidence
    // that would also pass with no conversion happening at all.
    let source = "// café\nclass Foo { void bar() {} }\n";
    std::fs::write(&path, source).unwrap();

    let mut state = test_support::editor_state();
    state.open_tab(path.clone()).unwrap();

    let byte_offset = source.find("bar").unwrap();
    let expected_char_offset = source[..byte_offset].chars().count();
    assert_ne!(
        byte_offset, expected_char_offset,
        "sanity: café's multi-byte é must make these differ"
    );

    let mut pending = Some((path.clone(), byte_offset));
    let resolved = resolve_pending_navigation(&state, &mut pending);

    assert_eq!(resolved, Some((path, expected_char_offset)));
    assert!(pending.is_none(), "resolving clears the field");
}

#[test]
fn resolve_pending_navigation_is_none_with_nothing_pending() {
    let state = test_support::editor_state();
    let mut pending = None;
    assert_eq!(resolve_pending_navigation(&state, &mut pending), None);
}

#[test]
fn resolve_pending_navigation_leaves_the_field_pending_if_the_document_isnt_open() {
    let state = test_support::editor_state();
    let mut pending = Some((PathBuf::from("/not/open.java"), 5));
    assert_eq!(resolve_pending_navigation(&state, &mut pending), None);
    assert!(pending.is_some(), "left pending for a later frame to retry");
}

#[test]
fn resolve_pending_navigation_clamps_a_byte_offset_stale_past_the_buffers_current_length() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Foo.java");
    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let len_bytes = state.open_tabs[index].buffer.len_bytes();

    // Queued when the buffer was longer (or the navigation target was
    // computed against a different version of it) — now points well past
    // this buffer's own current end.
    let mut pending_navigation = Some((path.clone(), len_bytes + 1_000));

    let resolved = resolve_pending_navigation(&state, &mut pending_navigation);

    let (resolved_path, char_offset) = resolved.expect("the target document is open");
    assert_eq!(resolved_path, path);
    assert_eq!(char_offset, state.open_tabs[index].buffer.len_chars());
    assert!(pending_navigation.is_none(), "resolving clears the pending navigation");
}

#[test]
fn failed_tests_run_again_with_the_variables_of_the_run_they_failed_in() {
    let env = vec![("PROFILE".to_string(), "ci".to_string())];
    let vm_args = "-Xmx300m".to_string();
    let ran = fg_core::RunConfig { env: env.clone(), vm_args: vm_args.clone(), ..fg_core::RunConfig::of_tests("All tests", "") };
    let Launch::Config(again) = Launch::Config(ran).of_failed_tests("a.B#c".to_string()) else { panic!("a configuration") };
    assert_eq!(again, fg_core::RunConfig { env, vm_args, ..fg_core::RunConfig::of_tests("", "a.B#c") });
}
