//! Editing a file: the dirty asterisk, saving, and the "you have unsaved
//! changes" prompt every way it can be answered.

use super::common_test::{E2e, MAIN_JAVA};
use fg_i18n::{msg, t};

#[test]
fn typing_marks_the_tab_dirty_and_saving_clears_it() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");

    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// tail");

    assert!(
        app.shows(&E2e::dirty_row("Main.java")),
        "an edited tab must show the dirty asterisk"
    );
    assert_eq!(
        app.on_disk("Main.java"),
        MAIN_JAVA,
        "typing alone must not write to disk"
    );

    app.press(egui::Modifiers::COMMAND, egui::Key::S);

    assert!(
        !app.shows(&E2e::dirty_row("Main.java")),
        "saving must clear the dirty asterisk"
    );
    assert!(app.shows(&E2e::row("Main.java")));
    assert_eq!(app.on_disk("Main.java"), format!("{MAIN_JAVA}// tail\n"));
}

#[test]
fn closing_a_dirty_tab_asks_first_and_save_writes_the_file() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// edited");

    app.close_tab(0);

    assert!(
        app.shows(&msg::save_changes_before_closing("Main.java")),
        "closing a dirty tab must ask before dropping the edit"
    );
    assert_eq!(
        app.open_tab_names(),
        ["Main.java"],
        "the tab stays open until the prompt is answered"
    );

    app.click(t().common.save);

    assert!(
        app.open_tab_names().is_empty(),
        "answering Save must also close the tab"
    );
    assert_eq!(app.on_disk("Main.java"), format!("{MAIN_JAVA}// edited\n"));
}

/// A save that fails must not close the tab: the edits would otherwise
/// survive only in the capped closed-tab stack. The prompt stays up for the
/// same file, so Discard or Cancel is still the user's choice.
#[test]
fn a_failed_save_from_the_close_prompt_keeps_the_tab_and_its_edits() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// edited");
    app.close_tab(0);

    // Something the save cannot write over, swapped in while the prompt is
    // already up.
    std::fs::remove_file(app.path("Main.java")).unwrap();
    std::fs::create_dir(app.path("Main.java")).unwrap();
    app.click(t().common.save);

    assert_eq!(app.open_tab_names(), ["Main.java"], "the tab must survive a failed save");
    assert!(app.shows(&E2e::dirty_row("Main.java")), "and keep its edits");
    assert!(
        app.shows(&msg::save_changes_before_closing("Main.java")),
        "the question is still open"
    );
}

#[test]
fn discarding_a_dirty_tab_closes_it_and_leaves_the_file_alone() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// edited");

    app.close_tab(0);
    app.click(t().tabs.discard);

    assert!(app.open_tab_names().is_empty());
    assert_eq!(app.on_disk("Main.java"), MAIN_JAVA, "Discard must not write the edit");
}

#[test]
fn cancelling_the_close_prompt_keeps_the_dirty_tab_open() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// edited");

    app.close_tab(0);
    app.click(t().common.cancel);

    assert_eq!(app.open_tab_names(), ["Main.java"]);
    assert!(
        app.shows(&E2e::dirty_row("Main.java")),
        "the tab is still open and still dirty"
    );
    assert!(
        !app.shows(&msg::save_changes_before_closing("Main.java")),
        "the prompt must be gone"
    );
}

#[test]
fn saving_trims_trailing_whitespace() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");

    app.type_into_active_tab("class Main {".chars().count(), "   ");
    app.press(egui::Modifiers::COMMAND, egui::Key::S);

    assert_eq!(
        app.on_disk("Main.java"),
        MAIN_JAVA,
        "trailing spaces must not survive a save"
    );
}

#[test]
fn a_kotlin_file_edits_and_saves_the_same_way_a_java_one_does() {
    let mut app = E2e::launch(&[("Other.kt", "class Other\n")]);
    app.click_tree("Other.kt");

    app.type_into_active_tab("class Other\n".chars().count(), "// kotlin tail");
    assert!(app.shows(&E2e::dirty_row("Other.kt")));

    app.press(egui::Modifiers::COMMAND, egui::Key::S);

    assert_eq!(app.on_disk("Other.kt"), "class Other\n// kotlin tail\n");
    assert!(!app.shows(&E2e::dirty_row("Other.kt")));
}

#[test]
fn each_tab_keeps_its_own_dirty_state() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA), ("Other.kt", "class Other\n")]);
    app.click_tree("Main.java");
    app.click_tree("Other.kt");

    app.type_into_active_tab("class Other\n".chars().count(), "// edited");

    assert!(app.shows(&E2e::dirty_row("Other.kt")), "the edited tab is dirty");
    assert!(app.shows(&E2e::row("Main.java")), "and the untouched one is not");
    assert!(!app.shows(&E2e::dirty_row("Main.java")));
}

#[test]
fn saving_with_no_tab_open_does_nothing_and_reports_nothing() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);

    app.press(egui::Modifiers::COMMAND, egui::Key::S);

    assert!(app.shows(t().welcome.tagline), "still nothing open");
    assert_eq!(app.on_disk("Main.java"), MAIN_JAVA);
}

#[test]
fn undoing_every_edit_before_closing_skips_the_prompt_entirely() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "X");
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);

    app.close_tab(0);

    assert!(app.open_tab_names().is_empty(), "a clean tab closes without asking");
    assert!(!app.shows(&msg::save_changes_before_closing("Main.java")));
}

/// Unsaved work used to exist only in memory: killing the app took it with
/// it, silently. It's now mirrored into `.foxgarden/drafts/` and offered
/// back on the next launch.
#[test]
fn unsaved_work_is_kept_on_disk_and_offered_back() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "// never saved");

    app.advance_time_past_the_draft_interval();

    let draft = app.path(".foxgarden/drafts/Main.java.draft");
    assert!(draft.is_file(), "an unsaved buffer must leave a draft behind");
    assert_eq!(
        std::fs::read_to_string(&draft).unwrap(),
        format!("{MAIN_JAVA}// never saved"),
        "the draft holds what was typed, not what is on disk"
    );
    assert_eq!(app.on_disk("Main.java"), MAIN_JAVA, "and the file itself is untouched");

    // Saving means there is nothing left to recover.
    app.press(egui::Modifiers::COMMAND, egui::Key::S);
    app.wait_for_drafts();
    assert!(!draft.exists(), "a saved file's draft is cleaned up at once: the editor may be closed next");
}

#[test]
fn what_was_typed_right_before_closing_is_kept_too() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(0, "/* a */");
    app.advance_time_past_the_draft_interval();
    app.type_text("/* b */");

    app.exit();

    let draft = std::fs::read_to_string(app.path(".foxgarden/drafts/Main.java.draft")).unwrap();
    assert_eq!(draft, format!("/* a *//* b */{MAIN_JAVA}"));
}

/// The crash-recovery case drafts exist for: on relaunch the restored
/// project is already first in the recent list and its tabs reopen clean.
/// The prompt must still appear, and the draft must survive the first draft
/// write until it is answered.
#[test]
fn drafts_are_offered_back_when_the_session_is_restored_after_a_crash() {
    let draft_text = format!("{MAIN_JAVA}// lost in a crash");
    let mut app = E2e::launch_restoring(&[("Main.java", MAIN_JAVA)], "Main.java", &[("Main.java", &draft_text)]);

    assert!(app.shows(&msg::unsaved_work_found(1)), "the restore prompt must appear");
    app.advance_time_past_the_draft_interval();
    assert!(
        app.path(".foxgarden/drafts/Main.java.draft").is_file(),
        "an unanswered draft must not be discarded"
    );

    app.click(t().common.restore);
    assert_eq!(app.active_tab_text(), draft_text);
}

/// Closing the question is no answer to it: what was not saved must not be lost.
#[test]
fn drafts_stay_when_the_question_about_them_is_closed() {
    let draft_text = format!("{MAIN_JAVA}// lost in a crash");
    let mut app = E2e::launch_restoring(&[("Main.java", MAIN_JAVA)], "Main.java", &[("Main.java", &draft_text)]);

    app.click(t().common.close_dialog);

    assert!(!app.shows(&msg::unsaved_work_found(1)));
    app.advance_time_past_the_draft_interval();
    assert_eq!(app.active_tab_text(), MAIN_JAVA);
    let draft = std::fs::read_to_string(app.path(".foxgarden/drafts/Main.java.draft")).unwrap();
    assert_eq!(draft, draft_text);
}

/// The TypeScript extension's save action (`ts.semicolons`), turned on from
/// Settings: saving writes the semicolons automatic insertion left out, the
/// caret ends up after the one added where it stood, and Ctrl+Z takes them
/// back out.
#[test]
fn the_semicolon_save_action_adds_them_on_save_once_enabled() {
    let label = "Adicionar Ponto e Vírgula Faltante ao Salvar (JavaScript/TypeScript)";
    let mut app = E2e::launch(&[("app.ts", "const a = 1\n")]);
    app.click_tree("app.ts");
    app.type_into_active_tab(12, "foo()");
    app.press(egui::Modifiers::COMMAND, egui::Key::S);
    assert_eq!(app.on_disk("app.ts"), "const a = 1\nfoo()\n", "the action is off by default");

    app.click(t().menu.settings);
    app.click_checkbox(label);
    app.type_into_active_tab(18, "bar()");
    app.press(egui::Modifiers::COMMAND, egui::Key::S);

    assert_eq!(app.on_disk("app.ts"), "const a = 1;\nfoo();\nbar();\n");
    assert_eq!(app.active_selection(), 26..26, "the caret follows its line's `;`");

    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), "const a = 1\nfoo()\nbar()");
}

#[test]
fn a_save_let_go_of_within_the_frame_is_still_a_save() {
    let mut app = E2e::launch(&[("Shop.java", "class Shop {}\n")]);
    app.click_tree("Shop.java");
    app.type_into_active_tab(0, "/**/");

    app.press_briefly(egui::Modifiers::COMMAND, egui::Key::S);

    assert_eq!(app.on_disk("Shop.java"), "/**/class Shop {}\n");
}
