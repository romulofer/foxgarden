//! Format Document and Format on Save, by a stand-in for the project's own
//! Prettier: it doubles the indentation and puts a line in front.

use super::common_test::E2e;
use fg_i18n::t;

const SOURCE: &str = "function a() {\n  return 1;\n}\n";
const FORMATTED: &str = "// formatted\nfunction a() {\n    return 1;\n}\n";

fn project() -> E2e {
    project_of(SOURCE)
}

fn project_of(source: &str) -> E2e {
    use std::os::unix::fs::PermissionsExt;
    let script = "#!/bin/sh\n[ \"$1\" = --stdin-filepath ] || exit 1\nsed -e '1{/^\\/\\/ formatted/d}' -e 's/^  *return/    return/' | sed -e '1i // formatted'\n";
    let app = E2e::launch(&[("app.js", source), (".prettierrc", "{}"), ("node_modules/.bin/prettier", script)]);
    let program = app.path("node_modules/.bin/prettier");
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
    app
}

fn wait_for_text(app: &mut E2e, text: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.active_tab_text() != text {
        assert!(std::time::Instant::now() < deadline, "still {:?}", app.active_tab_text());
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.settle();
    }
}

#[test]
fn format_document_is_one_undo_step_and_keeps_the_caret_on_its_code() {
    let mut app = project();
    app.click_tree("app.js");
    let at = |text: &str| text.find("1;").unwrap();
    app.select_in_active_tab(at(SOURCE), 0);
    app.menu(t().menu.tools, t().menu.format_document);
    wait_for_text(&mut app, FORMATTED);
    assert_eq!(app.active_selection(), at(FORMATTED)..at(FORMATTED));
    assert_eq!(app.on_disk("app.js"), SOURCE, "left for the user to save");

    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), SOURCE);

    app.press_briefly(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::I);
    wait_for_text(&mut app, FORMATTED);
}

/// Two functions the stand-in would indent anew, and a line in front.
#[test]
fn format_selection_leaves_the_other_lines_alone() {
    let source = format!("{SOURCE}{SOURCE}");
    let mut app = project_of(&source);
    app.click_tree("app.js");
    let second = source.rfind("return").unwrap();
    let expected = format!("{SOURCE}{}", SOURCE.replace("  return", "    return"));

    app.select_in_active_tab(second, 6);
    app.press_briefly(egui::Modifiers::COMMAND | egui::Modifiers::ALT, egui::Key::I);
    wait_for_text(&mut app, &expected);
    assert_eq!(app.active_selection(), second + 2..second + 8, "what was selected still is");
    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), source, "one undo step");

    // The caret's line where nothing is selected.
    app.select_in_active_tab(second, 0);
    app.menu(t().menu.tools, t().menu.format_selection);
    wait_for_text(&mut app, &expected);
}

#[test]
fn format_on_save_formats_what_ctrl_s_saved() {
    let mut app = project();
    app.click_tree("app.js");
    app.press(egui::Modifiers::COMMAND, egui::Key::S);
    assert!(app.app().state.open_tabs[0].format_request.is_none(), "off until asked for");

    app.click(t().menu.settings);
    app.click_checkbox(t().menu.format_on_save);
    app.press(egui::Modifiers::COMMAND, egui::Key::S);
    wait_for_text(&mut app, FORMATTED);
    assert_eq!(app.on_disk("app.js"), FORMATTED);
    assert!(!app.app().state.open_tabs[0].is_dirty());
}

#[test]
fn a_file_nothing_formats_says_so() {
    let mut app = E2e::launch(&[("notes.txt", "a")]);
    app.click_tree("notes.txt");
    app.menu(t().menu.tools, t().menu.format_document);
    assert!(app.wait_for_containing(&fg_i18n::msg::no_formatter("notes.txt")));
}
