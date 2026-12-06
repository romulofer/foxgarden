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

#[test]
fn ctrl_h_replaces_the_selected_match_and_moves_on_to_the_next() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.click_tree("calc.txt");
    app.select_in_active_tab(4, 5);

    // With `total` selected, Ctrl+H searches for it and hands the keyboard
    // to the replacement field.
    app.press(egui::Modifiers::COMMAND, egui::Key::H);
    app.type_text("sum");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(
        app.active_tab_text(),
        "let sum = 1;\nlet subtotal = total + 2;\nreturn total;\n"
    );
    assert_eq!(app.active_selection(), 20..25, "the next match, inside `subtotal`");

    // The selection is now a match, so Enter replaces that one too.
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(
        app.active_tab_text(),
        "let sum = 1;\nlet subsum = total + 2;\nreturn total;\n"
    );
    assert_eq!(app.active_selection(), 26..31);
}

#[test]
fn replace_all_replaces_every_match_and_undoes_in_one_step() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.click_tree("calc.txt");
    app.select_in_active_tab(4, 5);
    app.menu(fg_i18n::t().menu.tools, fg_i18n::t().menu.replace);
    app.type_text("sum");
    app.click(&crate::style::icons::REPLACE_ALL.to_string());
    assert_eq!(
        app.active_tab_text(),
        "let sum = 1;\nlet subsum = sum + 2;\nreturn sum;\n"
    );
    assert!(app.shows(fg_i18n::t().editor.find_no_results));

    app.type_into_active_tab(0, "");
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), CALC, "one Ctrl+Z undoes the whole replace-all");
}

#[test]
fn a_regex_replacement_rewrites_each_match_from_its_groups() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.click_tree("calc.txt");
    app.type_into_active_tab(0, "");

    app.press(egui::Modifiers::COMMAND, egui::Key::H);
    app.click(&crate::style::icons::REGEX.to_string());
    app.type_text(r"let (\w+) = ");
    assert!(app.shows(&msg::find_position(1, 2)), "typing selects the first match");
    // Ctrl+H again, from the query field, moves on to the replacement.
    app.press(egui::Modifiers::COMMAND, egui::Key::H);
    app.type_text("const $1 = ");
    app.click(&crate::style::icons::REPLACE_ALL.to_string());
    assert_eq!(
        app.active_tab_text(),
        "const total = 1;\nconst subtotal = total + 2;\nreturn total;\n"
    );
}

#[test]
fn an_invalid_regex_says_so_instead_of_finding_nothing() {
    let mut app = E2e::launch(&[("calc.txt", CALC)]);
    app.click_tree("calc.txt");
    app.type_into_active_tab(0, "");

    app.press(egui::Modifiers::COMMAND, egui::Key::F);
    app.click(&crate::style::icons::REGEX.to_string());
    app.type_text("(total");
    assert!(app.shows(fg_i18n::t().editor.find_invalid_regex));
    app.type_text(")");
    assert!(app.shows(&msg::find_position(1, 4)));
}
