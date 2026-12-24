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
