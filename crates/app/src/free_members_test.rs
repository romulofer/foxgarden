use super::*;

fn project(dir: &Path) -> Project {
    Project::open(dir.to_path_buf()).unwrap()
}

fn names(state: &FreeMembersState) -> Vec<String> {
    let found = state.found();
    let mut names: Vec<String> = found.of(Language::Kotlin).map(|(_, free)| free.member.name.clone()).collect();
    names.sort_unstable();
    names
}

fn state_of(dir: &Path) -> FreeMembersState {
    test_support::install_grammars();
    let mut state = FreeMembersState::default();
    state.observe(Some(dir));
    state
}

#[test]
fn the_files_are_read_once_and_again_when_one_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (mappers, others) = (dir.path().join("Mappers.kt"), dir.path().join("Others.kt"));
    std::fs::write(&mappers, "fun Order.toDto() = 1\n").unwrap();
    std::fs::write(&others, "fun other() = 1\n").unwrap();
    std::fs::write(dir.path().join("Order.kt"), "class Order {\n    fun member() = 1\n}\n").unwrap();
    let mut state = state_of(dir.path());
    state.read_now(Language::Kotlin, &project(dir.path()));
    assert_eq!(names(&state), ["other", "toDto"]);

    std::fs::write(&mappers, "fun Order.toOther() = 1\n").unwrap();
    state.refresh(Language::Kotlin, &project(dir.path()), false);
    assert!(state.reading.is_none(), "nothing told of the change");
    state.files_changed([dir.path().join("notes.txt")].iter());
    state.refresh(Language::Kotlin, &project(dir.path()), false);
    assert!(state.reading.is_none(), "no file of the language");
    state.files_changed([mappers.clone()].iter());
    state.read_now(Language::Kotlin, &project(dir.path()));
    assert_eq!(names(&state), ["other", "toOther"]);

    std::fs::remove_file(&others).unwrap();
    state.tree_changed();
    state.read_now(Language::Kotlin, &project(dir.path()));
    assert_eq!(names(&state), ["toOther"]);
}

#[test]
fn a_language_without_any_and_another_project_leave_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Mappers.kt"), "fun Order.toDto() = 1\n").unwrap();
    let mut state = state_of(dir.path());
    state.refresh(Language::Java, &project(dir.path()), false);
    assert!(state.reading.is_none());
    state.read_now(Language::Kotlin, &project(dir.path()));
    assert_eq!(names(&state), ["toDto"]);

    let other = tempfile::tempdir().unwrap();
    state.observe(Some(other.path()));
    assert_eq!(names(&state), Vec::<String>::new());
}

#[test]
fn a_tab_with_edits_counts_as_it_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let (mappers, shop) = (dir.path().join("Mappers.kt"), dir.path().join("Shop.kt"));
    std::fs::write(&mappers, "fun Order.toDto() = 1\n").unwrap();
    std::fs::write(&shop, "fun shop() = 1\n").unwrap();
    let mut state = state_of(dir.path());
    let open = |path: &Path| Document::open(path.to_path_buf(), test_support::languages()).unwrap();
    let mut tabs = [open(&mappers), open(&shop)];
    state.observe_tabs(&tabs, Some(0));
    state.read_now(Language::Kotlin, &project(dir.path()));

    tabs[0].buffer.replace("fun Order.toOther() = 1\n".into());
    state.observe_tabs(&tabs, Some(0));
    state.refresh(Language::Kotlin, &project(dir.path()), false);
    assert!(state.reading.is_none(), "the edited file is told by its own text");
    state.observe_tabs(&tabs, Some(1));
    state.read_now(Language::Kotlin, &project(dir.path()));
    assert_eq!(names(&state), ["shop", "toOther"]);
    assert_eq!(state.found().text_of(&mappers).unwrap(), "fun Order.toOther() = 1\n");

    // Closed without being saved.
    state.observe_tabs(&tabs[1..], Some(0));
    state.read_now(Language::Kotlin, &project(dir.path()));
    assert_eq!(names(&state), ["shop", "toDto"]);
    assert_eq!(state.found().text_of(&mappers).unwrap(), "fun Order.toDto() = 1\n");
}
