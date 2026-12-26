use fg_core::EditorState;

use super::*;

/// The map of a project of `files`, read to the end.
fn opened(files: &[(&str, &str)], change: impl FnOnce(&mut EditorState)) -> (tempfile::TempDir, ComponentMapState) {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in files {
        test_support::write_file(dir.path(), name, source);
    }
    let mut state = test_support::editor_state();
    state.open_project(dir.path().to_path_buf()).unwrap();
    change(&mut state);
    let mut map = ComponentMapState::default();
    map.open(&egui::Context::default(), &state);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while map.scanning.is_some() && std::time::Instant::now() < end {
        map.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    (dir, map)
}

const STORE: &str = "package a;\n@Repository public class Store {}\n";
const SERVICE: &str = "package a;\n@Service class Orders { Orders(Store store) {} }\n";

#[test]
fn the_components_of_all_files_are_put_together() {
    let (_dir, map) = opened(&[("Store.java", STORE), ("Orders.java", SERVICE)], |_| {});

    let names: Vec<&str> = map.listed().iter().map(|index| map.map.components[*index].1.name.as_str()).collect();
    assert_eq!(names, ["orders", "store"]);
    let orders = map.listed()[0];
    assert_eq!(map.map.given[orders], [vec![map.listed()[1]]]);
    assert!(!map.heading.is_empty());
}

#[test]
fn what_is_not_saved_counts_and_the_file_in_use_is_picked_first() {
    let (_dir, map) = opened(&[("Store.java", STORE), ("Orders.java", SERVICE)], |state| {
        let path = state.project.as_ref().unwrap().root.join("Store.java");
        let tab = state.open_tab(path).unwrap();
        state.open_tabs[tab].buffer.replace(ropey::Rope::from_str(&STORE.replace("@Repository", "@Repository(\"disk\")")));
    });

    let picked = map.shown.as_ref().map(Neighborhood::center).unwrap();
    assert_eq!(map.map.components[picked].1.name, "disk");
}

#[test]
fn a_filter_finds_by_name_type_and_kind() {
    let (_dir, mut map) = opened(&[("Store.java", STORE), ("Orders.java", SERVICE)], |_| {});
    map.filter = "@repos".to_string();

    assert_eq!(map.listed().len(), 1);
    map.filter = "nothing like it".to_string();
    assert!(map.listed().is_empty());
}
