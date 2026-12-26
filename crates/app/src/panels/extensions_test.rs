use std::collections::HashMap;

use egui_kittest::kittest::Queryable;

use super::*;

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

const INI_MANIFEST: &str = r#"
id = "ini-lang"
name = "INI files"
version = "0.2.0"
schema_version = 1

[[languages]]
id = "ini"
display_name = "INI"
file_extensions = ["ini"]
"#;

fn state(disabled: &[&str]) -> ExtensionsState {
    ExtensionsState::new(
        fg_languages::shipped_extensions(),
        Vec::new(),
        &[],
        disabled.iter().map(|id| (*id).to_string()).collect(),
        None,
    )
}

/// A folder holding an extension, ready to be installed from.
fn extension_source(manifest: &str) -> tempfile::TempDir {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join(fg_languages::MANIFEST_FILE), manifest).unwrap();
    source
}

/// The state the editor builds at startup over the installed-extensions
/// folder `root`.
fn state_over(root: &Path) -> ExtensionsState {
    let mut registry = fg_languages::builtin_registry();
    let problems = fg_languages::register_installed(&mut registry, root, &[]);
    ExtensionsState::new(
        fg_languages::shipped_extensions(),
        fg_languages::installed_extensions(root),
        &problems,
        Vec::new(),
        Some(root.to_path_buf()),
    )
}

fn entry<'a>(state: &'a ExtensionsState, id: &str) -> &'a ExtensionEntry {
    state.entries.iter().find(|entry| entry.id() == id).unwrap_or_else(|| panic!("no entry {id}"))
}

#[test]
fn everything_is_enabled_without_stored_settings() {
    assert!(stored_disabled(None).is_empty());
    assert!(stored_disabled(Some(&FakeStorage::default())).is_empty());
    assert!(state(&[]).is_enabled("spring"));
}

#[test]
fn the_disabled_list_survives_a_save_and_restore() {
    let mut storage = FakeStorage::default();
    persist_disabled(&mut storage, &["spring".to_string(), "file-types".to_string()]);
    assert_eq!(stored_disabled(Some(&storage)), vec!["spring", "file-types"]);

    persist_disabled(&mut storage, &[]);
    assert!(stored_disabled(Some(&storage)).is_empty());
}

#[test]
fn the_address_of_the_index_survives_a_save_and_restore() {
    let mut storage = FakeStorage::default();
    storage.0.insert("extension_index".to_string(), "https://example.org/index.json".to_string());
    let mut restored = state(&[]);
    restored.restore_index_address(Some(&storage));

    let mut saved = FakeStorage::default();
    restored.persist_index_address(&mut saved);
    assert_eq!(saved.0, storage.0);
    // There is none to begin with.
    let mut saved = FakeStorage::default();
    state(&[]).persist_index_address(&mut saved);
    assert_eq!(saved.0["extension_index"], "");
}

#[test]
fn toggling_flips_one_extension_and_never_duplicates_it() {
    let mut state = state(&[]);
    state.set_enabled("spring", false);
    state.set_enabled("spring", false);
    assert_eq!(state.disabled(), ["spring"]);
    assert!(!state.is_enabled("spring"));
    assert!(state.is_enabled("file-types"));

    state.set_enabled("spring", true);
    assert!(state.disabled().is_empty());
}

#[test]
fn a_restart_is_needed_only_while_the_choice_differs_from_the_running_registry() {
    let mut state = state(&["spring"]);
    assert!(!state.restart_required());

    state.set_enabled("spring", true);
    assert!(state.restart_required());

    state.set_enabled("spring", false);
    assert!(!state.restart_required(), "switching back needs no restart");
}

#[test]
fn restart_check_ignores_order() {
    let mut state = state(&["spring", "file-types"]);
    state.set_enabled("spring", true);
    state.set_enabled("spring", false);
    assert_eq!(state.disabled(), ["file-types", "spring"]);
    assert!(!state.restart_required());
}

#[test]
fn installed_extensions_follow_the_built_in_ones_and_a_broken_one_carries_its_reason() {
    let root = tempfile::tempdir().unwrap();
    fg_languages::install_from(extension_source(INI_MANIFEST).path(), root.path()).unwrap();
    let broken = root.path().join("broken");
    std::fs::create_dir(&broken).unwrap();
    std::fs::write(broken.join(fg_languages::MANIFEST_FILE), "id = ").unwrap();

    let state = state_over(root.path());

    let built_in = fg_languages::shipped_extensions().len();
    assert!(state.entries[..built_in].iter().all(|entry| entry.origin == Origin::BuiltIn));
    let ini = entry(&state, "ini-lang");
    assert_eq!(ini.origin, Origin::Installed(root.path().join("ini-lang")));
    assert_eq!(ini.problem, None);
    let broken_entry = entry(&state, "broken");
    assert!(broken_entry.info.is_none());
    assert_eq!(broken_entry.name(), "broken", "a manifest that did not load is named by its folder");
    assert!(broken_entry.problem.as_deref().is_some_and(|problem| problem.contains(fg_languages::MANIFEST_FILE)));
}

#[test]
fn an_extension_the_registry_refused_is_marked_with_the_refusal() {
    let root = tempfile::tempdir().unwrap();
    // `yaml` is a language the built-in file types already declare.
    let clashing = INI_MANIFEST.replace("id = \"ini\"", "id = \"yaml\"");
    fg_languages::install_from(extension_source(&clashing).path(), root.path()).unwrap();

    let state = state_over(root.path());

    let ini = entry(&state, "ini-lang");
    assert!(ini.info.is_some(), "its manifest loaded");
    assert!(ini.problem.is_some(), "but it is not running");
}

#[test]
fn the_search_finds_an_extension_by_name_id_or_what_it_brings() {
    let state = state(&[]);
    let file_types = entry(&state, "file-types");
    for query in ["common", "file-types", "yaml", ""] {
        assert!(file_types.matches(query), "{query:?}");
    }
    assert!(!file_types.matches("no such thing"));
}

#[test]
fn installing_adds_the_extension_selected_and_asks_for_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let mut state = state_over(root.path());
    state.query = "something else".to_string();

    state.install(extension_source(INI_MANIFEST).path());

    let index = state.entries.len() - 1;
    assert_eq!(state.selected, Some(index));
    assert_eq!(state.entries[index].id(), "ini-lang");
    assert!(state.entries[index].pending_install);
    assert!(state.query.is_empty(), "the search is cleared so the new extension is in view");
    assert!(state.restart_required());
    assert!(root.path().join("ini-lang").join(fg_languages::MANIFEST_FILE).is_file());
}

#[test]
fn a_failed_install_is_reported_and_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let mut state = state_over(root.path());
    let before = state.entries.len();

    state.install(extension_source("id = ").path());

    assert_eq!(state.entries.len(), before);
    assert!(state.notice.is_some());
    assert!(!state.restart_required());
}

#[test]
fn uninstalling_removes_the_folder_the_entry_and_its_switched_off_mark() {
    let root = tempfile::tempdir().unwrap();
    fg_languages::install_from(extension_source(INI_MANIFEST).path(), root.path()).unwrap();
    let mut state = state_over(root.path());
    state.set_enabled("ini-lang", false);
    let index = state.entries.iter().position(|entry| entry.id() == "ini-lang").unwrap();

    state.uninstall(index);

    assert!(!root.path().join("ini-lang").exists());
    assert!(state.entries.iter().all(|entry| entry.id() != "ini-lang"));
    assert!(state.disabled().is_empty());
    assert!(state.restart_required());
}

#[test]
fn a_built_in_extension_cannot_be_uninstalled() {
    let root = tempfile::tempdir().unwrap();
    let mut state = state_over(root.path());
    let before = state.entries.len();
    state.uninstall(0);
    assert_eq!(state.entries.len(), before);
    assert!(!state.restart_required());
}

fn dialog(state: ExtensionsState) -> egui_kittest::Harness<'static, ExtensionsState> {
    let mut state = state;
    state.open();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .build_ui_state(|ui, state: &mut ExtensionsState| show(ui, state), state);
    harness.run();
    harness
}

#[test]
fn selecting_an_extension_shows_its_details_and_switches_it_off() {
    let mut harness = dialog(state(&[]));
    let file_types = fg_languages::shipped_extensions().into_iter().find(|e| e.manifest.id == "file-types").unwrap();
    let details = format!("{} · {}", file_types.manifest.id, file_types.manifest.version);
    assert!(harness.query_by_label(&details).is_none(), "the first extension is selected, not this one");

    harness.get_by_label(&file_types.manifest.name).click();
    harness.run();
    assert!(harness.query_by_label(&details).is_some());
    assert!(harness.query_by_label(t().extensions.restart_now).is_none());

    harness.get_by_label(t().extensions.enabled).click();
    harness.run();
    assert_eq!(harness.state().disabled(), ["file-types"]);
    assert!(harness.query_by_label(t().extensions.off).is_some(), "the list marks it off");
    assert!(harness.query_by_label(t().extensions.restart_now).is_some());
}

#[test]
fn a_search_with_no_match_says_so() {
    let mut harness = dialog(state(&[]));
    harness.state_mut().query = "no such extension".to_string();
    harness.run();
    assert!(harness.query_by_label(t().extensions.no_matches).is_some());
}

#[test]
fn a_broken_installed_extension_is_listed_as_failed_with_its_reason() {
    let root = tempfile::tempdir().unwrap();
    let broken = root.path().join("broken");
    std::fs::create_dir(&broken).unwrap();
    std::fs::write(broken.join(fg_languages::MANIFEST_FILE), "id = ").unwrap();
    let mut harness = dialog(state_over(root.path()));

    assert!(harness.query_by_label(t().extensions.failed).is_some());
    harness.get_by_label("broken").click();
    harness.run();
    let reason = harness.state().entries.last().unwrap().problem.clone().unwrap();
    assert!(harness.query_by_label(&reason).is_some(), "the details pane shows why");
    assert!(harness.query_by_label(t().extensions.enabled).is_none(), "nothing to switch on or off");
}

#[test]
fn uninstall_asks_first_and_cancel_keeps_the_extension() {
    let root = tempfile::tempdir().unwrap();
    fg_languages::install_from(extension_source(INI_MANIFEST).path(), root.path()).unwrap();
    let mut harness = dialog(state_over(root.path()));
    harness.get_by_label("INI files").click();
    harness.run();

    harness.get_by_label(t().extensions.uninstall).click();
    harness.run();
    assert!(harness.query_by_label(&msg::uninstall_extension("INI files")).is_some());
    harness.get_by_label(t().common.cancel).click();
    harness.run();
    assert!(root.path().join("ini-lang").exists());
    assert!(harness.query_by_label(&msg::uninstall_extension("INI files")).is_none());

    harness.get_by_label(t().extensions.uninstall).click();
    harness.run();
    harness.get_by_label(t().extensions.uninstall.trim_end_matches('…')).click();
    harness.run();
    assert!(!root.path().join("ini-lang").exists());
    assert!(harness.query_by_label("INI files").is_none());
    assert!(harness.query_by_label(t().extensions.restart_now).is_some());
}

