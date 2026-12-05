//! Ctrl+F: the find bar over the open file.

use super::common_test::E2e;
use fg_i18n::msg;

/// `total` occurs at chars 4..9, 22..27 (inside `subtotal`), 30..35 and
/// 48..53.
const CALC: &str = "let total = 1;\nlet subtotal = total + 2;\nreturn total;\n";

#[test]
fn enter_and_shift_enter_step_through_the_matches_and_escape_hands_the_keyboard_back() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.click_tree("calc.txt");
    app.type_into_active_tab(0, "");

    app.press(egui::Modifiers::COMMAND, egui::Key::F);
    app.type_text("total");
    assert_eq!(
        app.active_selection(),
        4..9,
        "typing selects the first match after the caret"
    );
    assert!(app.shows(&msg::find_position(1, 4)));

    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(app.active_selection(), 22..27);
    assert!(app.shows(&msg::find_position(2, 4)));

    app.press(egui::Modifiers::SHIFT, egui::Key::Enter);
    app.press(egui::Modifiers::SHIFT, egui::Key::Enter);
    assert_eq!(app.active_selection(), 48..53, "Shift+Enter wraps past the first match");

    app.press(egui::Modifiers::NONE, egui::Key::Escape);
    assert!(!app.shows(&msg::find_position(4, 4)), "Escape closes the bar");
    app.type_text("sum");
    assert_eq!(
        app.active_tab_text(),
        "let total = 1;\nlet subtotal = total + 2;\nreturn sum;\n",
        "the editor has the keyboard back, with the last match selected"
    );
}

#[test]
fn whole_word_skips_a_match_inside_an_identifier_and_f3_steps_from_the_editor() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.click_tree("calc.txt");
    app.type_into_active_tab(0, "");

    app.press(egui::Modifiers::COMMAND, egui::Key::F);
    app.type_text("total");
    app.click(&crate::style::icons::WHOLE_WORD.to_string());
    assert!(app.shows(&msg::find_position(1, 3)), "`subtotal` no longer counts");

    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(app.active_selection(), 30..35);

    // Back in the editor, F3 keeps stepping while the bar stays open.
    app.type_into_active_tab(0, "");
    app.press(egui::Modifiers::NONE, egui::Key::F3);
    assert_eq!(app.active_selection(), 4..9);
    app.press(egui::Modifiers::SHIFT, egui::Key::F3);
    assert_eq!(app.active_selection(), 48..53);
}

#[test]
fn ctrl_f_over_a_selection_searches_for_it() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.click_tree("calc.txt");
    app.select_in_active_tab(19, 8);

    app.press(egui::Modifiers::COMMAND, egui::Key::F);
    assert!(
        app.shows(&msg::find_position(1, 1)),
        "the bar opens on `subtotal`, already selected"
    );

    // The query is selected, so typing replaces it.
    app.type_text("return");
    assert_eq!(app.active_selection(), 41..47);
}
