use fg_extension::{MemberStep, MemberView, TypeMember};

use super::*;

struct Empty;

impl TypeLibrary for Empty {
    fn has_type(&self, _type_name: &str) -> bool {
        false
    }

    fn members(&self, _language_id: &str, _type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        None
    }

    fn member_type(&self, _language_id: &str, _type_name: &str, _step: &MemberStep) -> Option<(String, MemberView)> {
        None
    }
}

fn observing(root: &Path) -> TypeLibraryState {
    let mut state = TypeLibraryState { is_enabled: true, ..TypeLibraryState::default() };
    state.observe(test_support::languages(), Some(root));
    state
}

/// Waits for what was asked for, whatever this machine has.
fn finish(state: &mut TypeLibraryState) {
    while state.loading() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        state.poll();
    }
}

#[test]
fn a_library_is_opened_once_and_only_for_a_language_that_has_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = observing(dir.path());

    state.ensure_opened(Language::Yaml, true);
    assert!(!state.loading());
    state.ensure_opened(Language::Java, false);
    assert!(state.loading());
    finish(&mut state);
    state.ensure_opened(Language::Java, false);
    state.refresh(Language::Kotlin, false);
    assert!(!state.loading());

    // The dependencies are still to be asked for, once no server tells them.
    state.ensure_opened(Language::Java, true);
    assert!(state.loading());
    finish(&mut state);
    state.refresh(Language::Java, true);
    assert!(!state.loading());
}

#[test]
fn a_changed_build_file_opens_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = observing(dir.path());
    state.refresh(Language::Java, false);
    finish(&mut state);

    std::fs::write(dir.path().join("pom.xml"), "<project/>").unwrap();
    state.ensure_opened(Language::Java, false);
    assert!(!state.loading(), "an edit alone does not look");
    state.refresh(Language::Java, false);
    assert!(state.loading());
}

#[test]
fn another_project_has_a_library_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = observing(dir.path());
    state.set_library(Arc::new(Empty));
    state.observe(test_support::languages(), Some(dir.path()));
    assert!(state.library().is_some());

    state.observe(test_support::languages(), None);
    assert!(state.library().is_none());
    state.ensure_opened(Language::Java, true);
    assert!(!state.loading());
}

#[test]
fn the_build_tool_waits_for_the_project_to_be_trusted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("pom.xml"), "<project/>").unwrap();
    let mut state = observing(dir.path());
    assert!(!state.hold_back(true));
    state.refresh(Language::Java, true);
    finish(&mut state);
    assert!(state.own_types.is_some() && state.dependencies.is_none());
    assert!(state.hold_back(true), "it was wanted");
    assert!(!state.hold_back(false));
}

#[test]
fn why_the_libraries_are_missing_is_told_once() {
    let mut state = TypeLibraryState::default();
    state.set_loading().send(Opened::Problem("no such artifact".to_string())).unwrap();
    state.poll();
    assert_eq!(state.take_problem().as_deref(), Some("no such artifact"));
    assert_eq!(state.take_problem(), None);
}
