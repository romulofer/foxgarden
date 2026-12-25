//! The project's linter, by a stand-in for its ESLint: each `var` is a problem,
//! mended by `let`.

use super::common_test::E2e;
use fg_i18n::{msg, t};

const SOURCE: &str = "var a = 1;\nvar b = 2;\n";

const SCRIPT: &str = r#"#!/bin/sh
[ "$1 $2 $3 $4" = "--format json --stdin --stdin-filename" ] || exit 2
awk 'BEGIN { printf "[{\"messages\":["; at = 0 }
/^var/ { printf "%s{\"ruleId\":\"no-var\",\"severity\":2,\"message\":\"Unexpected var.\",\"line\":%d,\"column\":1,\"endLine\":%d,\"endColumn\":4,\"fix\":{\"range\":[%d,%d],\"text\":\"let\"}}", comma, NR, NR, at, at + 3; comma = "," }
{ at += length($0) + 1 }
END { print "]}]" }'
exit 1
"#;

fn project() -> E2e {
    use std::os::unix::fs::PermissionsExt;
    let app = E2e::launch(&[("app.js", SOURCE), ("eslint.config.js", ""), ("node_modules/.bin/eslint", SCRIPT)]);
    std::fs::set_permissions(app.path("node_modules/.bin/eslint"), std::fs::Permissions::from_mode(0o755)).unwrap();
    app
}

fn marks(app: &E2e) -> usize {
    app.app().state.open_tabs[0].analyzer_diagnostics.values().map(Vec::len).sum()
}

fn wait_for_marks(app: &mut E2e, count: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while marks(app) != count {
        assert!(std::time::Instant::now() < deadline, "still {} marks", marks(app));
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.settle();
    }
}

fn turn_on(app: &mut E2e) {
    app.click(t().menu.settings);
    app.click_checkbox(t().menu.show_linter_problems);
}

#[test]
fn alt_enter_mends_what_the_linter_found() {
    let mut app = project();
    app.click_tree("app.js");
    assert!(!app.app().state.open_tabs[0].is_linted, "off until asked for");
    turn_on(&mut app);
    wait_for_marks(&mut app, 2);

    app.select_in_active_tab(0, 0);
    app.press(egui::Modifiers::ALT, egui::Key::Enter);
    assert!(app.shows_containing(&msg::fix_lint_problem("no-var")));
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(app.active_tab_text(), "let a = 1;\nvar b = 2;\n");
    assert_eq!(app.on_disk("app.js"), SOURCE, "left for the user to save");
    wait_for_marks(&mut app, 1);

    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(app.active_tab_text(), SOURCE);
}

#[test]
fn everything_is_mended_at_once_and_a_save_checks_the_file_again() {
    let mut app = project();
    app.click_tree("app.js");
    turn_on(&mut app);
    wait_for_marks(&mut app, 2);
    app.select_in_active_tab(0, 0);
    app.press(egui::Modifiers::ALT, egui::Key::Enter);
    app.press(egui::Modifiers::NONE, egui::Key::ArrowDown);
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(app.active_tab_text(), SOURCE.replace("var", "let"));
    wait_for_marks(&mut app, 0);

    app.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(marks(&app), 0, "not until it is saved");
    app.press(egui::Modifiers::COMMAND, egui::Key::S);
    wait_for_marks(&mut app, 2);
}
