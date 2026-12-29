//! F2 on a class: what it changes is shown first, then all of the project's
//! files change, or none.

use egui::{Key, Modifiers};
use fg_i18n::{msg, t};

use super::common_test::E2e;

const CLASS: &str = "package a;\n\npublic class SomeClass {\n}\n";
const USE: &str = "package b;\n\nimport a.SomeClass;\n\nclass Use {\n    private SomeClass someClass;\n    public SomeClass someClasses;\n}\n";
const KOTLIN: &str = "package b\n\nimport a.SomeClass\n\nfun make(someClass: SomeClass) = someClass\n";

fn project() -> E2e {
    let mut app = E2e::launch(&[("SomeClass.java", CLASS), ("Use.java", USE), ("make.kt", KOTLIN)]);
    app.click_tree("SomeClass.java");
    app
}

/// Gives the class in the open file `new_name`, and waits for the answer.
fn ask_for(app: &mut E2e, new_name: &str, answer: &str) {
    app.type_into_active_tab(CLASS.find("SomeClass").unwrap() + 2, "");
    app.press(Modifiers::NONE, Key::F2);
    app.type_text(new_name);
    app.press(Modifiers::NONE, Key::Enter);
    assert!(app.wait_for_containing(answer), "{answer}");
}

#[test]
fn a_class_is_renamed_in_every_file_with_its_own() {
    let mut app = project();
    app.click_tree("Use.java");
    app.click_tree("SomeClass.java");
    ask_for(&mut app, "Other", &msg::rename_type_to("SomeClass", "Other"));
    assert!(app.shows_containing(&msg::old_to_new("SomeClass.java", "Other.java")));
    assert!(app.shows_containing(&format!("{} (2)", msg::old_to_new("someClass", "other"))));
    assert!(app.shows_containing("someClasses · Use.java"), "a public field is told to stay");
    assert_eq!(app.on_disk("Use.java"), USE, "nothing changes before the user agreed");

    app.click(t().common.rename);
    assert_eq!(app.on_disk("Other.java"), CLASS.replace("SomeClass", "Other"));
    assert!(!app.path("SomeClass.java").exists());
    let used = USE.replace("SomeClass", "Other").replace("someClass;", "other;");
    assert_eq!(app.on_disk("Use.java"), used, "its tab had no edits, so it is saved");
    assert_eq!(app.on_disk("make.kt"), KOTLIN.replace("SomeClass", "Other").replace("someClass", "other"));
    assert_eq!(app.active_tab_name().as_deref(), Some("Other.java"));
    assert!(app.shows_containing(&msg::type_renamed("SomeClass", "Other", 3)));

    // The keyboard is the file's again, with the caret in the name and the text
    // before the rename one step back.
    app.type_text("My");
    assert!(app.active_tab_text().contains("class MyOther {"), "{}", app.active_tab_text());
    app.press(Modifiers::COMMAND, Key::Z);
    app.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(app.active_tab_text(), CLASS);
}

#[test]
fn variables_the_user_leaves_out_keep_their_name() {
    let mut app = project();
    ask_for(&mut app, "Other", &msg::rename_type_to("SomeClass", "Other"));
    app.click_containing(&format!("{} (2)", msg::old_to_new("someClass", "other")));
    app.press(Modifiers::NONE, Key::Escape);
    assert_eq!(app.on_disk("Use.java"), USE, "Escape changes nothing");

    ask_for(&mut app, "Other", &msg::rename_type_to("SomeClass", "Other"));
    app.click_containing(&format!("{} (2)", msg::old_to_new("someClass", "other")));
    app.click(t().common.rename);
    assert_eq!(app.on_disk("make.kt"), KOTLIN.replace("SomeClass", "Other"));
}

#[test]
fn a_file_in_the_way_leaves_everything_as_it_was() {
    let mut app = E2e::launch(&[("SomeClass.java", CLASS), ("Use.java", USE), ("Other.java", "package a;\nclass Unlike { }\n")]);
    app.click_tree("SomeClass.java");
    ask_for(&mut app, "Other", &msg::rename_type_to("SomeClass", "Other"));
    app.click(t().common.rename);
    assert!(app.shows_containing(&msg::file_already_exists(&app.path("Other.java").display().to_string())));
    assert_eq!(app.on_disk("SomeClass.java"), CLASS);
    assert_eq!(app.on_disk("Use.java"), USE);
}

#[test]
fn a_name_that_is_taken_is_refused() {
    let mut app = E2e::launch(&[("SomeClass.java", CLASS), ("Taken.java", "package a;\nclass Taken { }\n")]);
    app.click_tree("SomeClass.java");
    ask_for(&mut app, "Taken", &msg::type_exists("Taken"));
    assert_eq!(app.on_disk("SomeClass.java"), CLASS);
}

/// The edits of a tab count, and stay the user's to save.
#[test]
fn a_tab_with_edits_is_renamed_and_left_unsaved() {
    let mut app = project();
    app.click_tree("Use.java");
    app.type_into_active_tab(0, "/* SomeClass */");
    app.click_tree("SomeClass.java");
    ask_for(&mut app, "Other", &msg::rename_type_to("SomeClass", "Other"));
    app.click(t().common.rename);
    assert_eq!(app.on_disk("Use.java"), USE);
    app.click_tree("Use.java");
    assert!(app.active_tab_text().starts_with("/* Other */package b;"), "{}", app.active_tab_text());
}

#[test]
fn the_menu_asks_for_the_name_too() {
    let mut app = project();
    app.type_into_active_tab(CLASS.find("SomeClass").unwrap() + 2, "");
    app.menu(t().menu.edit, t().keyboard.rename_symbol);
    app.type_text("Other");
    app.press(Modifiers::NONE, Key::Enter);
    assert!(app.wait_for_containing(&msg::rename_type_to("SomeClass", "Other")));
}

#[test]
fn escape_leaves_the_name_box_for_the_text() {
    let mut app = project();
    app.type_into_active_tab(0, "");
    app.press(Modifiers::NONE, Key::F2);
    app.type_text("Other");
    app.press(Modifiers::NONE, Key::Escape);
    assert_eq!(app.active_tab_text(), CLASS);
    app.type_text("x");
    assert!(app.active_tab_text().starts_with("xpackage"));
}
