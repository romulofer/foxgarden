//! The breakpoint gutter: adding and removing a breakpoint, and choosing what
//! it does through its right-click menu. No program is debugged here (that
//! needs a real language server); what the adapter is sent is covered by
//! `debug_state_test.rs` and `lsp_state_test/java_debug_test.rs`.

use super::common_test::E2e;
use fg_core::{Breakpoint, Breakpoints};
use fg_i18n::{msg, t};

const CODE: &str = "class A {\n    void f() {\n        one();\n    }\n}\n";

fn breakpoints(app: &E2e) -> Breakpoints {
    app.app().state.open_tabs[0].breakpoints.clone()
}

fn conditional(line: usize, condition: &str) -> Breakpoints {
    Breakpoints::from([(line, Breakpoint::When(condition.to_string()))])
}

#[test]
fn a_click_adds_a_breakpoint_and_another_removes_it() {
    let mut app = E2e::launch(&[("A.java", CODE)]);
    app.click_tree("A.java");

    app.click(&msg::breakpoint_on_line(3));
    assert_eq!(breakpoints(&app), Breakpoints::from([(2, Breakpoint::default())]));

    app.click(&msg::breakpoint_on_line(3));
    assert!(breakpoints(&app).is_empty());
}

#[test]
fn a_condition_is_typed_edited_and_cleared_from_the_right_click_menu() {
    let mut app = E2e::launch(&[("A.java", CODE)]);
    app.click_tree("A.java");

    app.click_secondary(&msg::breakpoint_on_line(3));
    app.click(t().debug.add_conditional_breakpoint);
    app.type_text("i == 3");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(breakpoints(&app), conditional(2, "i == 3"));
    assert_eq!(app.active_tab_text(), CODE, "nothing was typed into the file");

    app.click_secondary(&msg::breakpoint_on_line(3));
    app.click(t().debug.edit_breakpoint);
    app.replace_focused_text("i == 4");
    app.press(egui::Modifiers::NONE, egui::Key::Escape);
    assert_eq!(breakpoints(&app), conditional(2, "i == 3"), "Escape leaves it as it was");

    app.click_secondary(&msg::breakpoint_on_line(3));
    app.click(t().debug.edit_breakpoint);
    app.replace_focused_text(" ");
    app.click(t().common.ok);
    assert_eq!(breakpoints(&app), Breakpoints::from([(2, Breakpoint::default())]), "an empty one always pauses");
}

#[test]
fn a_breakpoint_becomes_a_log_point_and_then_a_counted_one() {
    let mut app = E2e::launch(&[("A.java", CODE)]);
    app.click_tree("A.java");

    app.click_secondary(&msg::breakpoint_on_line(3));
    app.click(t().debug.add_log_point);
    app.type_text("i is {i}");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(breakpoints(&app), Breakpoints::from([(2, Breakpoint::Log("i is {i}".to_string()))]));

    app.click_secondary(&msg::breakpoint_on_line(3));
    app.click(t().debug.edit_breakpoint);
    app.click(t().debug.hit_count);
    app.replace_focused_text("1x2");
    app.click(t().common.ok);
    assert_eq!(breakpoints(&app), Breakpoints::from([(2, Breakpoint::OnHit(12))]), "only digits are taken");
}

#[test]
fn a_breakpoint_in_kotlin_counts_hits_and_takes_no_expression() {
    let mut app = E2e::launch(&[("A.kt", "class A {\n    fun f() {\n        one()\n    }\n}\n")]);
    app.click_tree("A.kt");

    app.click_secondary(&msg::breakpoint_on_line(3));
    assert!(!app.shows(t().debug.add_log_point), "the debugger does not read Kotlin");
    app.click(t().debug.add_conditional_breakpoint);
    assert!(!app.shows(t().debug.condition) && !app.shows(t().debug.log_message));
    app.type_text("3");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(breakpoints(&app), Breakpoints::from([(2, Breakpoint::OnHit(3))]));

    app.click_secondary(&msg::breakpoint_on_line(3));
    app.click(t().debug.edit_breakpoint);
    app.replace_focused_text(" ");
    app.click(t().common.ok);
    assert_eq!(breakpoints(&app), Breakpoints::from([(2, Breakpoint::Always)]));
}

#[test]
fn a_breakpoint_is_still_there_when_its_file_is_opened_again() {
    let mut app = E2e::launch(&[("A.java", CODE)]);
    app.click_tree("A.java");
    app.click(&msg::breakpoint_on_line(3));

    app.close_tab(0);
    app.click_tree("A.java");

    assert_eq!(breakpoints(&app), Breakpoints::from([(2, Breakpoint::Always)]));
}

#[test]
fn cancelling_a_new_conditional_breakpoint_adds_none() {
    let mut app = E2e::launch(&[("A.java", CODE)]);
    app.click_tree("A.java");

    app.click_secondary(&msg::breakpoint_on_line(3));
    app.click(t().debug.add_conditional_breakpoint);
    app.type_text("true");
    app.click(t().common.cancel);

    assert!(breakpoints(&app).is_empty());
}

#[test]
fn a_breakpoint_follows_its_line_as_text_is_typed_above_it() {
    let mut app = E2e::launch(&[("A.java", CODE)]);
    app.click_tree("A.java");
    app.click(&msg::breakpoint_on_line(3));

    app.type_into_active_tab(0, "// ");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().starts_with("// \n"), "{:?}", app.active_tab_text());
    assert_eq!(breakpoints(&app), Breakpoints::from([(3, Breakpoint::default())]));
}
