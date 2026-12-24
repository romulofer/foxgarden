//! Ctrl+Shift+F: find in files, in the bottom dock's Search tab. The search
//! runs on a thread, so results are waited for (`E2e::wait_for_containing`).

use super::common_test::E2e;
use fg_i18n::{msg, t};

/// `total` four times (once inside `subtotal`).
const CALC: &str = "let total = 1;\nlet subtotal = total + 2;\nreturn total;\n";

#[test]
fn the_selection_is_searched_across_the_project_and_a_result_opens_its_file_at_the_match() {
    let mut app = E2e::launch(&[("calc.txt", CALC), ("notes/other.txt", "see the total here\n")]);
    app.click_tree("calc.txt");
    app.select_in_active_tab(4, 5);

    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::F);

    assert!(
        app.wait_for_containing(&msg::search_summary(5, 2)),
        "every match of the selected word, in both files"
    );
    app.click_containing("see the total here");
    assert_eq!(app.active_tab_name().as_deref(), Some("other.txt"));
    assert_eq!(app.active_selection(), 8..13, "the match arrives selected");
}

#[test]
fn the_tools_menu_opens_the_search_field_with_the_keyboard() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.menu(t().menu.tools, t().menu.find_in_files);

    app.type_text("subtotal");
    assert!(app.wait_for_containing(t().dock.search_one_result), "typed into the focused field, then searched");
}

#[test]
fn the_command_palette_opens_the_search_too() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::P);
    app.type_text(t().menu.find_in_files);
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    app.type_text("subtotal");
    assert!(app.wait_for_containing(t().dock.search_one_result), "typed into the focused field, then searched");
}

/// Searches `total` with the replace row open and `sum` typed into it.
fn ready_to_replace(app: &mut E2e) {
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::F);
    app.type_text("total");
    assert!(app.wait_for_containing(&msg::search_summary(5, 2)));
    // Opening the replace row gives its field the keyboard.
    app.click(&crate::style::icons::CHEVRON_RIGHT.to_string());
    app.type_text("sum");
}

fn replace_all_button() -> String {
    format!("{} {}", crate::style::icons::REPLACE_ALL, t().editor.find_replace_all)
}

#[test]
fn replace_all_rewrites_an_open_tab_as_an_undo_step_and_a_closed_file_on_disk() {
    let mut app = E2e::launch(&[("calc.txt", "let total = 1;\nreturn subtotal + total;\n"), ("notes/other.txt", "a total, Total\n")]);
    app.click_tree("calc.txt");
    ready_to_replace(&mut app);

    app.click(&replace_all_button());
    assert!(app.shows(&msg::replace_in_files_confirm(&msg::search_summary(5, 2))));
    app.click(t().editor.find_replace_all);

    let notice = msg::replaced_in_files(&msg::search_summary(5, 2));
    assert!(app.wait_for_containing(&notice));
    // The search runs again; with nothing left the notice stands alone.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.shows_containing(t().dock.searching) && std::time::Instant::now() < deadline {
        app.wait_for_containing(&notice);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!app.shows_containing(t().dock.searching), "the search never finished");
    assert!(!app.shows_containing(t().dock.search_no_results));
    assert!(!app.shows_containing("a total"), "no row is left");
    assert_eq!(app.on_disk("notes/other.txt"), "a sum, sum\n", "case-insensitive, as searched");
    assert_eq!(app.active_tab_text(), "let sum = 1;\nreturn subsum + sum;\n");
    assert!(app.shows(&E2e::dirty_row("calc.txt")), "an open tab is left unsaved, like any edit");
    assert_eq!(app.on_disk("calc.txt"), "let total = 1;\nreturn subtotal + total;\n");

    app.click_tree("calc.txt");
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), "let total = 1;\nreturn subtotal + total;\n", "one Ctrl+Z undoes it");
}

#[test]
fn escape_on_the_confirmation_replaces_nothing() {
    let mut app = E2e::launch(&[("calc.txt", CALC), ("notes/other.txt", "see the total here\n")]);
    app.click_tree("calc.txt");
    ready_to_replace(&mut app);
    app.click(&replace_all_button());
    assert!(app.shows(&msg::replace_in_files_confirm(&msg::search_summary(5, 2))));

    app.press(egui::Modifiers::NONE, egui::Key::Escape);

    assert!(!app.shows(&msg::replace_in_files_confirm(&msg::search_summary(5, 2))));
    assert_eq!(app.on_disk("notes/other.txt"), "see the total here\n");
    assert_eq!(app.active_tab_text(), CALC);
}

#[test]
fn the_include_field_narrows_the_search_to_its_files() {
    let mut app = E2e::launch(&[("calc.txt", CALC), ("notes/other.txt", "see the total here\n")]);
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::F);
    app.type_text("total");
    assert!(app.wait_for_containing(&msg::search_summary(5, 2)));

    // Showing the fields gives the include field the keyboard.
    app.click("\u{2026}");
    app.type_text("notes");

    assert!(app.wait_for_containing(t().dock.search_one_result), "only notes/other.txt is searched");
}

#[test]
fn a_match_rows_button_replaces_that_match_alone_without_asking() {
    let mut app = E2e::launch(&[("calc.txt", CALC), ("notes/other.txt", "see the total here\n")]);
    ready_to_replace(&mut app);

    // `total` on line 2, column 16: the one after `subtotal`'s.
    app.click(&format!("{} 2:16", t().dock.search_replace_match));

    assert!(app.wait_for_containing(&msg::replaced_in_files(t().dock.search_one_result)));
    assert_eq!(app.on_disk("calc.txt"), "let total = 1;\nlet subtotal = sum + 2;\nreturn total;\n");
    assert_eq!(app.on_disk("notes/other.txt"), "see the total here\n");
    assert!(app.wait_for_containing(&msg::search_summary(4, 2)), "searched again");
}

#[test]
fn a_file_rows_button_replaces_in_that_file_alone() {
    let mut app = E2e::launch(&[("calc.txt", CALC), ("notes/other.txt", "see the total here\n")]);
    ready_to_replace(&mut app);

    app.click(&format!("{} notes/other.txt", t().dock.search_replace_file));

    assert!(app.wait_for_containing(&msg::replaced_in_files(t().dock.search_one_result)));
    assert_eq!(app.on_disk("notes/other.txt"), "see the sum here\n");
    assert_eq!(app.on_disk("calc.txt"), CALC);
    assert!(app.wait_for_containing(&msg::search_summary_one_file(4)), "searched again");
}

#[test]
fn result_rows_have_no_replace_button_while_the_replace_row_is_hidden() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::F);
    app.type_text("total");
    assert!(app.wait_for_containing(&msg::search_summary_one_file(4)));

    assert!(!app.shows_containing(t().dock.search_replace_file));
    assert!(!app.shows(&format!("{} 1:5", t().dock.search_replace_match)));
}
