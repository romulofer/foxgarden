//! When auto-save saves, and what.

use crate::app::*;
use crate::auto_save::{AutoSaveMode, AutoSaveSettings, AutoSaveState};

/// The Track 6 Phase 1 checkpoint test: a fake egui clock/focus signal
/// (mirroring `FoxGardenApp::ui`'s own `ui.input(|i| (i.time, i.focused,
/// ...))` read) driving `AutoSaveState::tick`, wired to the same
/// `tabs::save_all_dirty_tabs` the app calls when it fires — proves the
/// full path (not just `auto_save`'s own isolated trigger-logic unit
/// tests) actually writes a dirty tab to disk at the right moment and
/// leaves a clean one untouched.
#[test]
fn auto_save_focus_loss_trigger_saves_only_the_dirty_tab() {
    let dir = tempfile::tempdir().unwrap();
    let dirty_path = test_support::placeholder_java_file(dir.path(), "Dirty.java");
    let clean_path = test_support::placeholder_java_file(dir.path(), "Clean.java");

    let mut state = test_support::editor_state();
    let dirty_index = state.open_tab(dirty_path.clone()).unwrap();
    let clean_index = state.open_tab(clean_path.clone()).unwrap();
    let mut parsers = vec![
        tabs::open_parser_for(&mut state.open_tabs[dirty_index]),
        tabs::open_parser_for(&mut state.open_tabs[clean_index]),
    ];
    state.open_tabs[dirty_index].buffer.insert(0, "// unsaved edit\n");
    assert!(state.open_tabs[dirty_index].is_dirty());
    assert!(!state.open_tabs[clean_index].is_dirty());

    let settings = AutoSaveSettings {
        enabled: true,
        mode: AutoSaveMode::OnFocusLoss,
        idle_seconds: 30,
    };
    let mut auto_save_state = AutoSaveState::default();
    let mut last_error = None;

    // Frame 1: app is focused — no trigger, nothing saved yet.
    assert!(!auto_save_state.tick(settings, true, 0.0));
    assert!(state.open_tabs[dirty_index].is_dirty(), "no trigger yet: still dirty");

    // Frame 2: focus is lost — the edge fires, and the dirty tab (only) saves.
    assert!(auto_save_state.tick(settings, false, 1.0));
    tabs::save_all_dirty_tabs(&egui::Context::default(), &mut state, &mut parsers, &mut last_error, &HashSet::new(), &fg_core::SaveOptions::default());

    assert_eq!(last_error, None, "auto-save produced an error: {last_error:?}");
    assert!(
        !state.open_tabs[dirty_index].is_dirty(),
        "focus loss must save the dirty tab"
    );
    assert_eq!(
        std::fs::read_to_string(&dirty_path).unwrap(),
        "// unsaved edit\nclass Dirty.java {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(&clean_path).unwrap(),
        "class Clean.java {}",
        "the already-clean tab must not be rewritten"
    );
}

#[test]
fn auto_save_idle_trigger_fires_only_after_the_threshold_with_no_activity() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_support::placeholder_java_file(dir.path(), "Idle.java");

    let mut state = test_support::editor_state();
    let index = state.open_tab(path.clone()).unwrap();
    let mut parsers = vec![tabs::open_parser_for(&mut state.open_tabs[index])];
    state.open_tabs[index].buffer.insert(0, "// idle edit\n");

    let settings = AutoSaveSettings {
        enabled: true,
        mode: AutoSaveMode::AfterIdle,
        idle_seconds: 10,
    };
    let mut auto_save_state = AutoSaveState::default();
    auto_save_state.record_activity(0.0);
    let mut last_error = None;

    assert!(
        !auto_save_state.tick(settings, true, 5.0),
        "only 5s idle: no trigger yet"
    );
    assert!(state.open_tabs[index].is_dirty());

    assert!(
        auto_save_state.tick(settings, true, 10.0),
        "10s idle: threshold reached"
    );
    tabs::save_all_dirty_tabs(&egui::Context::default(), &mut state, &mut parsers, &mut last_error, &HashSet::new(), &fg_core::SaveOptions::default());

    assert_eq!(last_error, None, "auto-save produced an error: {last_error:?}");
    assert!(!state.open_tabs[index].is_dirty());
}

/// Track 6 Phase 2's own checkpoint: a tab currently showing the "changed
/// on disk" conflict banner must not be silently overwritten by an
/// auto-save trigger — `external_conflicts` is exactly what
/// `show_external_change_banner` reads to decide whether that banner is
/// showing (see `process_file_events_flags_a_conflict_for_a_dirty_tab`
/// above for how a real conflict populates it).
#[test]
fn auto_save_skips_a_tab_showing_the_external_conflict_banner() {
    let dir = tempfile::tempdir().unwrap();
    let conflicted_path = test_support::placeholder_java_file(dir.path(), "Conflicted.java");
    let plain_path = test_support::placeholder_java_file(dir.path(), "Plain.java");

    let mut state = test_support::editor_state();
    let conflicted_index = state.open_tab(conflicted_path.clone()).unwrap();
    let plain_index = state.open_tab(plain_path.clone()).unwrap();
    let mut parsers = vec![
        tabs::open_parser_for(&mut state.open_tabs[conflicted_index]),
        tabs::open_parser_for(&mut state.open_tabs[plain_index]),
    ];
    state.open_tabs[conflicted_index].buffer.insert(0, "// my local edit\n");
    state.open_tabs[plain_index].buffer.insert(0, "// unconflicted edit\n");
    let conflicted_buffer_before = state.open_tabs[conflicted_index].buffer.to_string();

    let mut external_conflicts = HashSet::new();
    external_conflicts.insert(conflicted_path.clone());
    let mut last_error = None;

    tabs::save_all_dirty_tabs(&egui::Context::default(), &mut state, &mut parsers, &mut last_error, &external_conflicts, &fg_core::SaveOptions::default());

    assert_eq!(last_error, None, "auto-save produced an error: {last_error:?}");
    assert!(
        state.open_tabs[conflicted_index].is_dirty(),
        "a conflicted tab must not be auto-saved out from under its banner"
    );
    assert_eq!(
        state.open_tabs[conflicted_index].buffer.to_string(),
        conflicted_buffer_before
    );
    assert!(
        !state.open_tabs[plain_index].is_dirty(),
        "an unconflicted dirty tab still saves normally"
    );
}
