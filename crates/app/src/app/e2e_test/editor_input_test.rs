//! Keyboard editing inside the editor pane: the shortcuts `Help > About`
//! advertises, plus the edits that happen on their own (auto-close, auto-
//! indent) as a character is typed.

use super::common_test::{E2e, MAIN_JAVA};
use fg_i18n::t;

/// A two-statement method body, for the line-level operations (comment,
/// join, move, duplicate) that need more than one line to be interesting.
const BODY_JAVA: &str = "class Body {\n    int a = 1;\n    int b = 2;\n}\n";

/// Char offset of the `int a = 1;` line's first character.
fn line_two_start() -> usize {
    "class Body {\n".chars().count()
}

#[test]
fn ctrl_z_undoes_the_last_edit_and_makes_the_tab_clean_again() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "X");
    assert!(app.shows(&E2e::dirty_row("Main.java")));

    app.press(egui::Modifiers::COMMAND, egui::Key::Z);

    assert_eq!(app.active_tab_text(), MAIN_JAVA, "undo must restore the original text");
    assert!(
        !app.shows(&E2e::dirty_row("Main.java")),
        "a document back at its saved contents is clean again"
    );
}

#[test]
fn ctrl_slash_comments_the_current_line_and_uncomments_it_again() {
    let mut app = E2e::launch(&[("Body.java", BODY_JAVA)]);
    app.click_tree("Body.java");
    app.type_into_active_tab(line_two_start(), "");

    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    assert_eq!(
        app.active_tab_text(),
        "class Body {\n//     int a = 1;\n    int b = 2;\n}\n"
    );

    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    assert_eq!(app.active_tab_text(), BODY_JAVA, "the same shortcut toggles back");
}

/// The editor's own line edits are undo steps like typing: Ctrl+Z after a
/// comment toggle, a join or a line move puts the text back, and Ctrl+Z
/// again reaches whatever was typed before it.
#[test]
fn ctrl_z_undoes_the_editors_own_line_edits_one_at_a_time() {
    let mut app = E2e::launch(&[("Body.java", BODY_JAVA)]);
    app.click_tree("Body.java");
    app.type_into_active_tab(line_two_start(), "X");
    let typed = "class Body {\nX    int a = 1;\n    int b = 2;\n}\n";
    assert_eq!(app.active_tab_text(), typed);

    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    app.press(egui::Modifiers::ALT, egui::Key::ArrowDown);
    app.press(egui::Modifiers::COMMAND, egui::Key::J);
    let edited = app.active_tab_text();
    assert_ne!(edited, typed);

    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), typed, "one Ctrl+Z per line edit");

    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), BODY_JAVA, "then the typing under them");

    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    assert_eq!(app.active_tab_text(), edited, "and redo walks forward again");
}

/// Each file is indented the way it is written: Tab inserts two spaces in a
/// two-space YAML file and four in a four-space Java file, whatever the
/// global setting, and the status bar says which applies.
#[test]
fn tab_indents_each_file_the_way_it_is_already_written() {
    let yaml = "server:\n  port: 8080\n";
    let mut app = E2e::launch(&[("application.yml", yaml), ("Body.java", BODY_JAVA)]);

    app.click_tree("application.yml");
    app.type_into_active_tab("server:\n".chars().count(), "");
    app.press(egui::Modifiers::NONE, egui::Key::Tab);
    assert_eq!(app.active_tab_text(), "server:\n    port: 8080\n");
    assert!(app.shows(&fg_i18n::msg::status_indent_spaces(2)));

    app.click_tree("Body.java");
    app.type_into_active_tab(line_two_start(), "");
    app.press(egui::Modifiers::NONE, egui::Key::Tab);
    assert_eq!(app.active_tab_text(), "class Body {\n        int a = 1;\n    int b = 2;\n}\n");
    assert!(app.shows(&fg_i18n::msg::status_indent_spaces(4)));
}

/// Settings > Indentation > Detect From File off: every file takes the
/// global setting again.
#[test]
fn with_detection_off_a_two_space_file_takes_the_global_width() {
    let yaml = "server:\n  port: 8080\n";
    let mut app = E2e::launch(&[("application.yml", yaml)]);
    app.click_tree("application.yml");

    app.menu(t().menu.settings, t().menu.indentation);
    app.click(t().menu.indent_detect);

    app.type_into_active_tab("server:\n".chars().count(), "");
    app.press(egui::Modifiers::NONE, egui::Key::Tab);
    assert_eq!(app.active_tab_text(), "server:\n      port: 8080\n");
}

/// Ctrl+/ writes the file's own comment: `#` in YAML, a wrapped line in XML,
/// and nothing at all in plain JSON, which has no comments.
#[test]
fn ctrl_slash_uses_each_languages_comment_marker() {
    let yaml = "server:\n  port: 8080\n";
    let xml = "<project>\n  <name>x</name>\n</project>\n";
    let json = "{\n  \"a\": 1\n}\n";
    let mut app = E2e::launch(&[("application.yml", yaml), ("pom.xml", xml), ("package.json", json)]);

    app.click_tree("application.yml");
    app.type_into_active_tab("server:\n".chars().count(), "");
    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    assert_eq!(app.active_tab_text(), "server:\n#   port: 8080\n");

    app.click_tree("pom.xml");
    app.type_into_active_tab("<project>\n".chars().count(), "");
    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    assert_eq!(app.active_tab_text(), "<project>\n<!--   <name>x</name> -->\n</project>\n");
    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    assert_eq!(app.active_tab_text(), xml, "the same shortcut unwraps the line");

    app.click_tree("package.json");
    app.type_into_active_tab("{\n".chars().count(), "");
    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    assert_eq!(app.active_tab_text(), json, "JSON has no comment to write");
}

#[test]
fn ctrl_j_joins_the_current_line_with_the_next() {
    let mut app = E2e::launch(&[("Body.java", BODY_JAVA)]);
    app.click_tree("Body.java");
    app.type_into_active_tab(line_two_start(), "");

    app.press(egui::Modifiers::COMMAND, egui::Key::J);

    assert_eq!(app.active_tab_text(), "class Body {\n    int a = 1; int b = 2;\n}\n");
}

#[test]
fn alt_down_moves_the_current_line_past_the_next_one() {
    let mut app = E2e::launch(&[("Body.java", BODY_JAVA)]);
    app.click_tree("Body.java");
    app.type_into_active_tab(line_two_start(), "");

    app.press(egui::Modifiers::ALT, egui::Key::ArrowDown);

    assert_eq!(
        app.active_tab_text(),
        "class Body {\n    int b = 2;\n    int a = 1;\n}\n"
    );
}

#[test]
fn alt_shift_down_duplicates_the_current_line() {
    let mut app = E2e::launch(&[("Body.java", BODY_JAVA)]);
    app.click_tree("Body.java");
    app.type_into_active_tab(line_two_start(), "");

    app.press(egui::Modifiers::ALT | egui::Modifiers::SHIFT, egui::Key::ArrowDown);

    assert_eq!(
        app.active_tab_text(),
        "class Body {\n    int a = 1;\n    int a = 1;\n    int b = 2;\n}\n"
    );
}

#[test]
fn ctrl_shift_u_uppercases_the_selection_without_the_menu() {
    let mut app = E2e::launch(&[("Main.java", "class Main {\n  int value;\n}\n")]);
    app.click_tree("Main.java");

    let offset = "class Main {\n  int ".chars().count();
    app.select_in_active_tab(offset, "value".chars().count());
    app.press(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::U);

    assert_eq!(app.active_tab_text(), "class Main {\n  int VALUE;\n}\n");
}

#[test]
fn typing_an_opening_bracket_closes_it_automatically() {
    let mut app = E2e::launch(&[("Main.java", "class Main {\n}\n")]);
    app.click_tree("Main.java");

    app.type_into_active_tab("class Main {\n".chars().count(), "    foo(");

    assert_eq!(
        app.active_tab_text(),
        "class Main {\n    foo()}\n",
        "the closing bracket must be inserted for free"
    );
}

#[test]
fn a_live_template_expands_on_tab() {
    let mut app = E2e::launch(&[("Main.java", "class Main {\n}\n")]);
    app.click_tree("Main.java");

    app.type_into_active_tab("class Main {\n".chars().count(), "sout");
    app.press(egui::Modifiers::NONE, egui::Key::Tab);

    assert!(
        app.active_tab_text().contains("System.out.println("),
        "`sout` + Tab must expand: {}",
        app.active_tab_text()
    );
}

#[test]
fn a_read_only_tab_ignores_the_line_operations_too() {
    let mut app = E2e::launch(&[("Body.java", BODY_JAVA)]);
    app.click_tree("Body.java");
    app.menu(t().menu.tools, t().menu.read_only);

    app.type_into_active_tab(line_two_start(), "");
    app.press(egui::Modifiers::COMMAND, egui::Key::Slash);
    app.press(egui::Modifiers::ALT, egui::Key::ArrowDown);

    assert_eq!(
        app.active_tab_text(),
        BODY_JAVA,
        "read-only blocks keyboard edits, not just typing"
    );
}

#[test]
fn ctrl_d_adds_a_cursor_at_the_next_occurrence_and_types_into_both() {
    let mut app = E2e::launch(&[("Dup.java", "class Dup {\n    int x;\n    int x;\n}\n")]);
    app.click_tree("Dup.java");

    // Select the first `x`, then Ctrl+D to add the second one.
    let first_x = "class Dup {\n    int ".chars().count();
    app.select_in_active_tab(first_x, 1);
    app.press(egui::Modifiers::COMMAND, egui::Key::D);
    app.type_text("y");

    assert_eq!(
        app.active_tab_text(),
        "class Dup {\n    int y;\n    int y;\n}\n",
        "both cursors must take the edit"
    );
}

#[test]
fn each_alt_click_adds_a_cursor_and_a_plain_click_outside_the_editor_drops_them() {
    let mut app = E2e::launch(&[("Notes.java", "a\nb\nc\n"), ("Other.java", "")]);
    app.click_tree("Notes.java");

    app.type_into_active_tab(0, "");
    let first_line = app.caret_rect();
    for line in [1.0, 2.0] {
        app.click_at(first_line.center() + egui::vec2(0.0, line * first_line.height()), egui::Modifiers::ALT);
    }
    app.type_text("x");
    assert_eq!(app.active_tab_text(), "xa\nxb\nxc\n");

    app.click_tree("Other.java");
    app.click_tree("Notes.java");
    app.type_into_active_tab(0, "y");
    assert_eq!(app.active_tab_text(), "yxa\nxb\nxc\n", "only the one cursor is left");
}

#[test]
fn tab_at_the_start_of_a_line_indents_by_the_configured_width() {
    let mut app = E2e::launch(&[("Body.java", "class Body {\nint a = 1;\n}\n")]);
    app.click_tree("Body.java");

    app.type_into_active_tab("class Body {\n".chars().count(), "");
    app.press(egui::Modifiers::NONE, egui::Key::Tab);

    assert_eq!(
        app.active_tab_text(),
        "class Body {\n    int a = 1;\n}\n",
        "the default indent is four spaces, not a tab character"
    );
}

#[test]
fn shift_tab_dedents_the_line_again() {
    // A four-space file, so one level is four spaces whether it is read
    // from the file or from the default setting.
    let mut app = E2e::launch(&[("Body.java", "class Body {\n    {\n        int a = 1;\n    }\n}\n")]);
    app.click_tree("Body.java");

    app.type_into_active_tab("class Body {\n    {\n".chars().count(), "");
    app.press(egui::Modifiers::SHIFT, egui::Key::Tab);

    assert_eq!(app.active_tab_text(), "class Body {\n    {\n    int a = 1;\n    }\n}\n");
}

#[test]
fn enter_inside_a_block_keeps_the_current_indentation() {
    let mut app = E2e::launch(&[("Body.java", "class Body {\n    int a = 1;\n}\n")]);
    app.click_tree("Body.java");

    let end_of_statement = "class Body {\n    int a = 1;".chars().count();
    app.type_into_active_tab(end_of_statement, "");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    app.type_text("int b = 2;");

    assert_eq!(
        app.active_tab_text(),
        "class Body {\n    int a = 1;\n    int b = 2;\n}\n",
        "the new line must start at the previous line's indentation"
    );
}

/// A Backspace with nothing before the caret deletes nothing; it must not
/// leave an undo step behind, or the next Ctrl+Z looks like it did nothing.
#[test]
fn a_backspace_that_deletes_nothing_adds_no_undo_step() {
    let mut app = E2e::launch(&[("Main.java", MAIN_JAVA)]);
    app.click_tree("Main.java");
    app.type_into_active_tab(MAIN_JAVA.chars().count(), "X");

    app.press(egui::Modifiers::COMMAND, egui::Key::Home);
    app.press(egui::Modifiers::NONE, egui::Key::Backspace);
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);

    assert_eq!(app.active_tab_text(), MAIN_JAVA, "one Ctrl+Z undoes the typing");
}

/// Undo restores exactly what was there. Undoing a deleted newline used to
/// be taken for a typed Enter and re-indented on top of the restored text.
#[test]
fn undoing_a_deleted_newline_restores_the_text_exactly() {
    let mut app = E2e::launch(&[("Body.java", BODY_JAVA)]);
    app.click_tree("Body.java");
    let line_three_start = "class Body {\n    int a = 1;\n".chars().count();
    app.type_into_active_tab(line_three_start, "");

    app.press(egui::Modifiers::NONE, egui::Key::Backspace);
    assert_ne!(app.active_tab_text(), BODY_JAVA, "the backspace joined the lines");
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);

    assert_eq!(app.active_tab_text(), BODY_JAVA);
}

/// The empty space under a file shorter than the editor belongs to it: a click
/// there focuses the editor and puts the caret at the end of the text.
#[test]
fn a_click_below_the_last_line_puts_the_caret_at_the_end_of_the_text() {
    let mut app = E2e::launch(&[("notes.txt", "first line\nlast")]);
    app.click_tree("notes.txt");
    app.type_into_active_tab(0, "");
    let first_line = app.caret_rect();
    app.press(egui::Modifiers::NONE, egui::Key::Escape);

    app.click_at(first_line.left_top() + egui::vec2(2.0, 200.0), egui::Modifiers::NONE);
    app.type_text("!");

    assert_eq!(app.active_tab_text(), "first line\nlast!");
}

/// A selection dragged up from the empty space starts at the end of the text.
#[test]
fn a_drag_from_below_the_last_line_selects_from_the_end_of_the_text() {
    let mut app = E2e::launch(&[("notes.txt", "first line\nlast")]);
    app.click_tree("notes.txt");
    app.type_into_active_tab(0, "");
    let first_line = app.caret_rect();

    app.drag(first_line.left_top() + egui::vec2(2.0, 200.0), first_line.center());

    assert_eq!(app.active_selection(), 0.."first line\nlast".len());
}
