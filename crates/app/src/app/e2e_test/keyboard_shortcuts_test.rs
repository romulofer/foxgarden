//! Settings > Keyboard Shortcuts…: keys chosen there do what the commands do,
//! and nothing while they are being chosen.

use egui::{Key, Modifiers};
use fg_i18n::{msg, t};

use super::common_test::{E2e, MAIN_JAVA};
use crate::panels::command_palette::Command;

/// The dialog open with `command` as its only row.
fn choosing(app: &mut E2e, command: &str) {
    app.menu(t().menu.settings, t().menu.keyboard_shortcuts);
    app.type_text(command);
}

#[test]
fn a_key_chosen_for_a_command_takes_the_place_of_its_own() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    choosing(&mut app, "view.side_panel");

    app.click("Ctrl+B");
    assert!(app.shows(t().keyboard.press_keys));
    // Another command's until now: it must not do that one's work.
    app.press(Modifiers::COMMAND, Key::P);
    assert!(app.shows("Ctrl+P"));
    assert!(!app.shows(t().keyboard.press_keys));
    assert!(app.shows(&msg::shortcut_conflict("Ctrl+P", Command::GoToFile.label())));
    app.click("Ctrl+P");
    app.press(Modifiers::ALT, Key::AltLeft);
    assert!(app.shows(t().keyboard.press_keys), "a key only held is not chosen yet");
    app.press(Modifiers::ALT, Key::K);
    app.click(t().common.close);

    assert!(app.app().side_panel_visible);
    app.press(Modifiers::COMMAND, Key::B);
    assert!(app.app().side_panel_visible, "its key before does nothing now");
    app.press(Modifiers::ALT, Key::K);
    assert!(!app.app().side_panel_visible);
}

#[test]
fn a_command_without_keys_gets_some_and_loses_them_again() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    let dark = app.is_dark_mode();
    choosing(&mut app, "view.theme");
    app.click("+");
    app.press(Modifiers::NONE, Key::K);
    assert!(app.shows(t().keyboard.needs_ctrl_or_alt), "a letter alone is typed");
    app.press(Modifiers::NONE, Key::F6);
    app.click(t().common.close);

    app.press(Modifiers::NONE, Key::F6);
    assert_ne!(app.is_dark_mode(), dark);

    choosing(&mut app, "F6");
    app.click(t().keyboard.reset);
    app.click(t().common.close);
    app.press(Modifiers::NONE, Key::F6);
    assert_ne!(app.is_dark_mode(), dark, "it has no key any more");
}

#[test]
fn escape_ends_the_choice_and_then_closes_the_dialog() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    choosing(&mut app, "file.save_all");
    app.click("Ctrl+Shift+S");

    app.press(Modifiers::NONE, Key::Escape);
    assert!(!app.shows(t().keyboard.press_keys));
    assert!(app.shows(t().keyboard.heading), "the dialog is still there");

    app.press(Modifiers::NONE, Key::Escape);
    assert!(!app.shows(t().keyboard.heading));
}

#[test]
fn a_menu_shows_the_keys_that_were_chosen() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    choosing(&mut app, "file.new_project");
    app.click("+");
    app.press(Modifiers::COMMAND | Modifiers::ALT, Key::N);
    app.click(t().common.close);

    app.click(t().menu.file);

    assert!(app.shows_containing("Ctrl+Alt+N"));
}

#[test]
fn a_key_of_the_caret_given_to_a_command_no_longer_moves_it() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    choosing(&mut app, "file.save_all");
    app.click("+");
    app.press(Modifiers::COMMAND, Key::Backspace);
    app.click(t().common.close);
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// kept");

    app.press(Modifiers::COMMAND, Key::Backspace);

    assert_eq!(app.on_disk("Main.java"), format!("{MAIN_JAVA}// kept\n"));
}

/// The dialog is the system's, so its answer is given here.
#[test]
fn a_folder_picked_while_the_side_panel_is_hidden_is_opened() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    let other = test_support::tempdir();
    for (modifiers, key) in [(Modifiers::COMMAND, Key::B), (Modifiers::NONE, Key::F11)] {
        app.press(modifiers, key);
        let folder = other.path().join(key.name());
        std::fs::create_dir(&folder).expect("a folder to open");

        app.answer_folder_picker(&folder);

        let root = app.app().state.project.as_ref().map(|project| project.root.clone());
        assert_eq!(root, Some(folder), "{key:?}");
    }
}
