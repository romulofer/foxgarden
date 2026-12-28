//! The project tree's per-row context menu: rename, delete, copy/cut/paste,
//! New File in a specific directory, and the multi-select gestures those
//! operations respect.

use super::common_test::{E2e, MAIN_JAVA};
use fg_i18n::{msg, t};

#[test]
fn renaming_a_file_from_the_tree_renames_it_on_disk_and_repoints_its_tab() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");

    app.click_tree_secondary("Main.java");
    app.click(t().common.rename);
    app.replace_focused_text("Renamed.java");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.path("Renamed.java").exists(), "the file must be renamed on disk");
    assert!(!app.path("Main.java").exists());
    assert_eq!(
        app.open_tab_names(),
        ["Renamed.java"],
        "and the open tab must follow it"
    );
    assert!(app.shows(&E2e::row("Renamed.java")), "and so must the tree row");
}

#[test]
fn a_renamed_open_file_is_still_saveable_under_its_new_name() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");

    app.click_tree_secondary("Main.java");
    app.click(t().common.rename);
    app.replace_focused_text("Renamed.java");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// after rename");
    app.press(egui::Modifiers::COMMAND, egui::Key::S);

    assert_eq!(app.on_disk("Renamed.java"), format!("{MAIN_JAVA}// after rename\n"));
}

#[test]
fn deleting_a_file_asks_first_then_removes_it_and_closes_its_tab() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Main.java");

    app.click_tree_secondary("Main.java");
    app.click(t().common.delete);
    assert!(
        app.shows(&msg::confirm_delete_file("Main.java")),
        "a delete must be confirmed before it happens"
    );

    app.click(t().common.delete);

    assert!(!app.path("Main.java").exists(), "confirming deletes the file");
    assert!(
        app.open_tab_names().is_empty(),
        "and closes the tab that was showing it"
    );
    assert!(!app.shows(&E2e::row("Main.java")));
    assert!(app.shows(&E2e::row("Other.kt")), "its siblings stay put");
}

#[test]
fn cancelling_a_delete_leaves_the_file_alone() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);

    app.click_tree_secondary("Main.java");
    app.click(t().common.delete);
    app.click(t().common.cancel);

    assert!(app.path("Main.java").exists());
    assert!(app.shows(&E2e::row("Main.java")));
}

#[test]
fn copying_a_file_and_pasting_into_a_directory_duplicates_it() {
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("sub/Placeholder.java", "class Placeholder {}\n"),
    ]);

    app.click_tree_secondary("Main.java");
    app.click(t().common.copy);
    app.click_secondary_containing("sub");
    app.click(t().common.paste);

    assert!(
        app.path("Main.java").exists(),
        "a copy leaves the original where it was"
    );
    assert_eq!(
        std::fs::read_to_string(app.path("sub/Main.java")).expect("pasted copy"),
        MAIN_JAVA
    );
}

#[test]
fn cutting_a_file_and_pasting_into_a_directory_moves_it() {
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("sub/Placeholder.java", "class Placeholder {}\n"),
    ]);

    app.click_tree_secondary("Main.java");
    app.click(t().common.cut);
    app.click_secondary_containing("sub");
    app.click(t().common.paste);

    assert!(!app.path("Main.java").exists(), "a cut removes the original");
    assert_eq!(
        std::fs::read_to_string(app.path("sub/Main.java")).expect("moved file"),
        MAIN_JAVA
    );
}

#[test]
fn new_file_from_a_directory_row_creates_it_inside_that_directory() {
    // `Main.java` at the root keeps the root row from collapsing into a
    // single `root/sub` row (`collapse_chain`), so `sub` has a row of its
    // own to right-click.
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("sub/Placeholder.java", "class Placeholder {}\n"),
    ]);

    app.click_containing("sub");
    app.click_secondary_containing("sub");
    app.click(t().common.new_file);
    app.type_text("Inner.java");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(
        app.path("sub/Inner.java").exists(),
        "the new file lands in the clicked directory"
    );
    assert_eq!(app.open_tab_names(), ["Inner.java"]);
}

#[test]
fn a_created_java_file_starts_from_boilerplate() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);

    app.click(&crate::style::icons::NEW_FILE.to_string());
    app.type_text("Fresh.java");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(
        app.on_disk("Fresh.java").contains("class Fresh"),
        "a new Java file is generated with its class declaration: {}",
        app.on_disk("Fresh.java")
    );
}

#[test]
fn ctrl_n_opens_the_new_file_row() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);

    app.press(egui::Modifiers::COMMAND, egui::Key::N);
    app.type_text("Shortcut.java");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.path("Shortcut.java").exists());
}

#[test]
fn ctrl_clicking_two_rows_deletes_both_in_one_confirmation() {
    let mut app = E2e::launch(&[("A.java", "class A {}\n"), ("B.java", "class B {}\n")]);

    app.click_modifiers(&E2e::row("A.java"), egui::Modifiers::COMMAND);
    app.click_modifiers(&E2e::row("B.java"), egui::Modifiers::COMMAND);
    assert!(app.open_tab_names().is_empty(), "a Ctrl+click selects without opening");

    app.click_tree_secondary("B.java");
    app.click(t().common.delete);
    assert!(app.shows(&msg::confirm_delete_many(2)), "one prompt for the whole set");

    app.click(t().common.delete);

    assert!(!app.path("A.java").exists());
    assert!(!app.path("B.java").exists());
}

#[test]
fn escape_cancels_a_rename_without_touching_the_file() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);

    app.click_tree_secondary("Main.java");
    app.click(t().common.rename);
    app.replace_focused_text("Nope.java");
    app.press(egui::Modifiers::NONE, egui::Key::Escape);

    assert!(app.path("Main.java").exists());
    assert!(!app.path("Nope.java").exists());
    assert!(app.shows(&E2e::row("Main.java")));
}

#[test]
fn a_folder_chosen_as_the_language_server_root_is_saved_marked_and_resettable() {
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("sub/Placeholder.java", "class Placeholder {}\n"),
    ]);

    app.click_secondary_containing("sub");
    app.click(t().side_panel.use_as_server_root);

    let saved = fg_core::load_project_config(&app.path(""));
    assert_eq!(saved.language_server_root.as_deref(), Some("sub"));
    assert!(app.shows_containing("sub \u{2022}"), "the chosen folder's row is marked");

    app.click_secondary_containing("sub");
    app.click(t().side_panel.reset_server_root);

    assert_eq!(fg_core::load_project_config(&app.path("")).language_server_root, None);
    assert!(!app.shows_containing("\u{2022}"), "no row is marked once reset");
}

#[test]
fn a_folder_chosen_as_one_language_servers_root_is_saved_for_that_server_alone() {
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("web/Placeholder.java", "class Placeholder {}\n"),
    ]);
    let server = app.app().state.languages.language_servers()[0].clone();

    app.click_secondary_containing("web");
    app.click_containing(t().side_panel.use_as_root_of_one);
    app.click(&server.display_name);

    let saved = fg_core::load_project_config(&app.path(""));
    assert_eq!(saved.language_server_roots.get(&server.id), Some(&vec!["web".to_string()]));
    assert_eq!(saved.language_server_root, None, "the other servers keep the project root");
    assert!(app.shows_containing("web \u{2022}"), "the chosen folder's row is marked");

    app.click_secondary_containing("web");
    app.click(t().side_panel.reset_server_root);

    assert!(fg_core::load_project_config(&app.path("")).language_server_roots.is_empty());
    assert!(!app.shows_containing("\u{2022}"), "no row is marked once reset");
}

#[test]
fn a_second_folder_is_added_to_the_roots_of_one_language_server() {
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("api/Placeholder.java", "class Placeholder {}\n"),
        ("web/Placeholder.java", "class Placeholder {}\n"),
    ]);
    let server = app.app().state.languages.language_servers()[0].clone();

    app.click_secondary_containing("web");
    assert!(!app.shows_containing(t().side_panel.add_as_root_of_one), "it has none to add one to");
    app.click_containing(t().side_panel.use_as_root_of_one);
    app.click(&server.display_name);
    app.click_secondary_containing("api");
    app.click_containing(t().side_panel.add_as_root_of_one);
    app.click(&server.display_name);

    let saved = fg_core::load_project_config(&app.path(""));
    assert_eq!(saved.language_server_roots.get(&server.id), Some(&vec!["web".to_string(), "api".to_string()]));
    assert!(app.shows_containing("web \u{2022}") && app.shows_containing("api \u{2022}"));

    app.click_secondary_containing("web");
    app.click(t().side_panel.reset_server_root);
    let saved = fg_core::load_project_config(&app.path(""));
    assert_eq!(saved.language_server_roots.get(&server.id), Some(&vec!["api".to_string()]));
}

/// `TECHNICAL_DEBT.md` #33: the New File row (and the inline rename field)
/// was wider than a default-width panel, so the panel grew to fit it and
/// kept the grown width (it is persisted every frame). Both now fit the
/// panel instead.
#[test]
fn new_file_and_rename_rows_keep_the_tree_panel_width() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    let width = app.app().side_panel_width;

    app.press(egui::Modifiers::COMMAND, egui::Key::N);
    app.type_text("AVeryLongFileNameThatWouldNotFitInTheDefaultPanel.java");
    assert_eq!(app.app().side_panel_width, width, "the open New File row fits the panel");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.path("AVeryLongFileNameThatWouldNotFitInTheDefaultPanel.java").exists());
    assert_eq!(app.app().side_panel_width, width, "and creating the file leaves it as it was");

    app.click_tree_secondary("Main.java");
    app.click(t().common.rename);
    assert_eq!(app.app().side_panel_width, width, "so does the rename field");
}

#[test]
fn what_the_trash_does_not_take_is_deleted_only_after_another_question() {
    let mut app = E2e::launch(&[("untrashable.txt", "text")]);
    let ask = |app: &mut E2e| {
        app.click_tree_secondary("untrashable.txt");
        app.click(t().common.delete);
        app.click(t().common.delete);
        assert!(app.shows_containing("no trash"), "it says why");
        assert!(app.path("untrashable.txt").exists());
    };

    ask(&mut app);
    app.click(t().common.cancel);
    assert!(app.path("untrashable.txt").exists());

    ask(&mut app);
    app.click(t().common.delete);
    assert!(!app.path("untrashable.txt").exists());
    assert!(!app.shows(&E2e::row("untrashable.txt")));
}

#[test]
fn a_new_folder_is_made_beside_a_file() {
    let mut app = E2e::launch(&[("src/Main.java", MAIN_JAVA)]);
    app.click_tree_secondary("Main.java");
    app.click(t().side_panel.new_folder);
    assert!(app.shows(&msg::new_folder_in("src")));

    app.type_text("model/dto");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.path("src/model/dto").is_dir());
    assert!(app.shows_containing("model"));
    assert!(app.open_tab_names().is_empty(), "a folder is not opened");
}
