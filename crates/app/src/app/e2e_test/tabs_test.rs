//! The tab bar: opening files into tabs, switching between them, closing
//! them, and getting a closed one back.

use super::common_test::{E2e, MAIN_JAVA};
use fg_i18n::{msg, t};

#[test]
fn clicking_a_file_in_the_tree_opens_it_in_a_tab() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    assert!(
        app.shows(t().welcome.tagline),
        "the welcome screen stands in for an empty editor"
    );

    app.click_tree("Main.java");

    assert_eq!(app.open_tab_names(), ["Main.java"]);
    assert!(app.shows(&E2e::row("Main.java")), "the opened file must get a tab");
    assert!(!app.shows(t().welcome.tagline));
}

#[test]
fn opening_a_second_file_adds_a_tab_and_clicking_a_tab_switches_back() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);

    app.click_tree("Main.java");
    app.click_tree("Other.kt");

    assert_eq!(app.open_tab_names(), ["Main.java", "Other.kt"]);
    assert_eq!(app.active_tab_name().as_deref(), Some("Other.kt"));

    app.click_tree("Main.java");

    assert_eq!(app.active_tab_name().as_deref(), Some("Main.java"));
    assert_eq!(
        app.open_tab_names(),
        ["Main.java", "Other.kt"],
        "switching must not close anything"
    );
}

#[test]
fn closing_a_clean_tab_with_the_x_button_removes_it() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Main.java");
    app.click_tree("Other.kt");

    app.close_tab(0);

    assert_eq!(app.open_tab_names(), ["Other.kt"]);
    // One remaining widget with that label: the project tree row. A second
    // would mean the tab is still there.
    assert_eq!(
        app.label_count("Main.java"),
        1,
        "the closed tab must be gone from the tab bar"
    );
}

#[test]
fn a_closed_tab_comes_back_with_ctrl_shift_t() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.close_tab(0);
    assert!(app.open_tab_names().is_empty());

    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::T);

    assert_eq!(app.open_tab_names(), ["Main.java"]);
    assert_eq!(app.active_tab_name().as_deref(), Some("Main.java"));
}

#[test]
fn opening_the_same_file_twice_focuses_the_tab_it_already_has() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);

    app.click_tree("Main.java");
    app.click_tree("Other.kt");
    app.click_tree("Main.java");

    assert_eq!(app.open_tab_names(), ["Main.java", "Other.kt"], "no duplicate tab");
    assert_eq!(
        app.active_tab_name().as_deref(),
        Some("Main.java"),
        "the existing tab is focused"
    );
}

#[test]
fn middle_clicking_a_tab_closes_it() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Main.java");
    app.click_tree("Other.kt");

    app.click_tab_middle("Main.java");

    assert_eq!(app.open_tab_names(), ["Other.kt"]);
}

#[test]
fn a_tabs_context_menu_toggles_read_only() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");

    app.click_tab_secondary("Main.java");
    app.click(t().menu.read_only);
    assert!(app.shows(&E2e::read_only_row("Main.java")));

    app.click_secondary(&E2e::read_only_row("Main.java"));
    app.click(t().tabs.allow_editing);
    assert!(app.shows(&E2e::row("Main.java")), "and back again");
    assert!(!app.shows(&E2e::read_only_row("Main.java")));
}

#[test]
fn opening_a_binary_file_reports_an_error_instead_of_a_tab() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    // Invalid UTF-8, which is exactly what `Document::open` refuses.
    app.write_bytes_and_rescan("blob.bin", &[0x00, 0xff, 0xfe, 0x00]);

    app.click_tree("blob.bin");

    // The whole message, not a fragment of it: the path it names is
    // knowable here, and asserting on the fragment alone would keep
    // passing if the refusal ever started naming the wrong file.
    let refusal = msg::couldnt_open_not_text(&app.path("blob.bin").display().to_string());
    assert!(app.shows(&refusal), "a binary file must report why it won't open");
    assert!(app.open_tab_names().is_empty(), "and open no tab");
    // A toast, not a modal: it can be dismissed, but nothing had to be
    // answered before the editor was usable again.
    app.dismiss_toasts();
    assert!(!app.shows(&refusal));
}

#[test]
fn the_tab_context_menu_closes_the_other_tabs() {
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("Other.kt", "class Other\n"),
        ("Third.java", MAIN_JAVA),
    ]);
    app.click_tree("Main.java");
    app.click_tree("Other.kt");
    app.click_tree("Third.java");

    app.click_tab_secondary("Other.kt");
    app.click(t().tabs.close_others);

    assert_eq!(app.open_tab_names(), ["Other.kt"]);
}

#[test]
fn the_tab_context_menu_closes_everything_to_the_right() {
    let mut app = E2e::launch(&[
        ("Main.java", MAIN_JAVA),
        ("Other.kt", "class Other\n"),
        ("Third.java", MAIN_JAVA),
    ]);
    app.click_tree("Main.java");
    app.click_tree("Other.kt");
    app.click_tree("Third.java");

    app.click_tab_secondary("Other.kt");
    app.click(t().tabs.close_to_the_right);

    assert_eq!(app.open_tab_names(), ["Main.java", "Other.kt"]);
}

/// A batch close over several unsaved files must ask about each one rather
/// than discarding the rest — and "cancel" must abandon the whole batch,
/// not just the file being asked about.
#[test]
fn cancelling_a_batch_close_keeps_every_dirty_tab() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// a");
    app.click_tree("Other.kt");
    app.type_into_active_tab("class Other\n".chars().count(), "// b");

    app.click_tab_secondary("Other.kt");
    app.click(t().tabs.close_others);
    assert!(
        app.shows(&msg::save_changes_before_closing("Main.java")),
        "an unsaved file caught by a batch close is still asked about"
    );

    app.click(t().common.cancel);

    assert_eq!(app.open_tab_names(), ["Main.java", "Other.kt"]);
}

#[test]
fn save_all_writes_every_dirty_tab() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// a");
    app.click_tree("Other.kt");
    app.type_into_active_tab("class Other\n".chars().count(), "// b");

    app.menu(t().menu.file, t().tabs.save_all);

    assert_eq!(app.on_disk("Main.java"), format!("{MAIN_JAVA}// a\n"));
    assert_eq!(app.on_disk("Other.kt"), "class Other\n// b\n");
    assert!(!app.shows(&E2e::dirty_row("Main.java")));
    assert!(!app.shows(&E2e::dirty_row("Other.kt")));
}

/// With more tabs than fit, the bar's horizontal scroll bar used to float
/// over the tabs and cover their lower part. It now has a row of its own
/// below them, taken only while the tabs overflow: the editor sits lower
/// by the scroll bar's height then, and nowhere else.
#[test]
fn an_overflowing_tab_bar_gives_its_scroll_bar_its_own_row() {
    let names: Vec<String> = (0..12).map(|i| format!("AQuiteLongControllerName{i:02}.java")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "class A {}\n")).collect();
    let mut app = E2e::launch(&files);

    app.click_tree(&names[0]);
    let editor_top_with_one_tab = app.caret_rect().top();
    app.click_tree(&names[1]);
    assert_eq!(
        app.caret_rect().top(),
        editor_top_with_one_tab,
        "tabs that fit take no room for a scroll bar"
    );

    for name in &names[2..] {
        app.click_tree(name);
    }
    assert!(app.shows_containing(t().tabs.more_tabs), "the tabs must overflow for this test");
    let bar = crate::panels::tabs::tab_bar_scroll_style().allocated_width();
    assert!(bar > 0.0);
    assert_eq!(
        app.caret_rect().top(),
        editor_top_with_one_tab + bar,
        "the scroll bar takes its own row instead of covering the tabs"
    );
}

#[test]
fn opening_another_project_closes_the_tabs_of_the_one_before() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Main.java");
    app.click_tree("Other.kt");
    let other = test_support::tempdir();
    test_support::write_file(other.path(), "Second.java", "class Second {\n}\n");

    app.switch_project(other.path());

    assert!(app.open_tab_names().is_empty());
    assert!(app.app().parsers.is_empty(), "a closed tab takes its parser with it");
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::T);
    assert!(app.open_tab_names().is_empty(), "nor do they come back with Ctrl+Shift+T");

    app.click_tree("Second.java");
    assert_eq!(app.open_tab_names(), ["Second.java"]);
}

#[test]
fn opening_the_same_project_again_keeps_its_tabs() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");

    let root = app.path("");
    app.switch_project(&root);

    assert_eq!(app.open_tab_names(), ["Main.java"]);
}

/// Only the clean tabs go by themselves. The unsaved one is asked about, and
/// Save writes it into the project it came from.
#[test]
fn opening_another_project_asks_about_an_unsaved_tab_first() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Other.kt");
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// edited");
    let other = test_support::tempdir();

    app.switch_project(other.path());

    assert_eq!(app.open_tab_names(), ["Main.java"]);
    assert!(app.shows(&msg::save_changes_before_closing("Main.java")));

    app.click(t().common.save);
    assert!(app.open_tab_names().is_empty());
    assert_eq!(app.on_disk("Main.java"), format!("{MAIN_JAVA}// edited\n"));
}

#[test]
fn cancelling_keeps_the_unsaved_tab_without_asking_again() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// edited");
    let other = test_support::tempdir();
    app.switch_project(other.path());

    app.click(t().common.cancel);

    assert_eq!(app.open_tab_names(), ["Main.java"]);
    assert!(!app.shows(&msg::save_changes_before_closing("Main.java")));
}

/// Edits discarded on the way out are not offered back as unsaved work when
/// their project is opened again.
#[test]
fn discarded_edits_are_not_offered_back_on_return() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// edited");
    app.advance_time_past_the_draft_interval();
    assert!(app.path(".foxgarden/drafts/Main.java.draft").is_file());
    let first = app.path("");
    let other = test_support::tempdir();
    app.switch_project(other.path());

    app.click(t().tabs.discard);
    app.switch_project(&first);

    assert!(!app.shows(&msg::unsaved_work_found(1)));
    assert!(app.open_tab_names().is_empty());
}
