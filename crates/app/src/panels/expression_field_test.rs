use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::*;
use crate::debug_state::debug_state_test::{paused_in, poll_until};

fn target(label: &str, text: &str, sort_text: &str) -> CompletionTarget {
    CompletionTarget { label: label.to_string(), text: text.to_string(), kind: String::new(), sort_text: sort_text.to_string() }
}

fn labels(targets: &[CompletionTarget], typed: &str) -> Vec<String> {
    offered(targets.to_vec(), typed).into_iter().map(|target| target.label).collect()
}

#[test]
fn the_likeliest_come_first_the_name_already_typed_before_all() {
    let targets = [
        target("Name - javax.naming", "javax.naming.Name", "1"),
        target("notify() : void", "notify()", "2"),
        target("names : List<String>", "names", "1"),
        target("na : int", "na", "3"),
        target("name : String", "name", "1"),
        target("nothing", "", "1"),
    ];
    assert_eq!(labels(&targets, "n"), ["name : String", "names : List<String>", "notify() : void", "na : int", "Name - javax.naming"]);
    assert_eq!(labels(&targets, "1 + na"), ["na : int", "name : String", "names : List<String>", "Name - javax.naming"]);
    assert_eq!(labels(&targets, "N")[0], "Name - javax.naming");
    assert_eq!(labels(&targets, "x").len(), 0);
}

#[test]
fn what_is_there_of_a_qualified_name_does_not_go_in_again() {
    let list = target("List - java.util", "java.util.List", "1");
    for (typed, text) in [
        ("Li", "java.util.List"),
        ("java.util.Li", "java.util.List"),
        ("x = java.util.", "x = java.util.List"),
        // Another package's.
        ("my.java.util.Li", "my.java.util.java.util.List"),
    ] {
        assert_eq!(accepted(typed, "", &list), (text.to_string(), text.chars().count()), "{typed}");
    }
    let package = target("java.util", "java.util", "1");
    assert_eq!(accepted("java.ut", ".List", &package), ("java.util.List".to_string(), 9));
    assert_eq!(labels(std::slice::from_ref(&package), "java.ut"), ["java.util"]);
    assert_eq!(labels(&[package], "ja"), ["java.util"]);
}

#[test]
fn the_caret_goes_between_the_parentheses_of_a_method_that_takes_something() {
    let trim = target("trim() : String", "trim()", "1");
    let char_at = target("charAt(int index) : char", "charAt()", "1");
    assert_eq!(accepted("é.tr", "", &trim), ("é.trim()".to_string(), 8));
    assert_eq!(accepted("é.ch", " + 1", &char_at), ("é.charAt() + 1".to_string(), 9));
    assert_eq!(accepted("é.ch", "(1)", &char_at), ("é.charAt(1)".to_string(), 8), "it has them already");
}

fn id() -> egui::Id {
    egui::Id::new("debug_expression")
}

type Field = (DebugState, ExpressionField);

fn field() -> (Harness<'static, Field>, std::net::TcpStream) {
    let (mut state, program) = paused_in(json!([{ "id": 1, "name": "main" }]));
    poll_until(&mut state, "the variables", |state| !state.variables().is_empty());
    let mut harness = Harness::builder().with_size([600.0, 600.0]).build_ui_state(
        |ui, (state, field): &mut Field| {
            state.poll(test_support::languages(), std::iter::empty());
            // Something else that takes the focus, above what the popup covers.
            let _ = ui.button("elsewhere");
            if field.show(ui, id(), "hint", state) {
                state.evaluate(field.expression().to_string());
            }
        },
        (state, ExpressionField::default()),
    );
    harness.ctx.memory_mut(|memory| memory.request_focus(id()));
    harness.step();
    (harness, program)
}

fn type_text(harness: &mut Harness<'static, Field>, text: &str) {
    harness.event(egui::Event::Text(text.to_string()));
    harness.step();
}

fn press(harness: &mut Harness<'static, Field>, key: egui::Key) {
    harness.key_press(key);
    harness.step();
}

fn wait_until(harness: &mut Harness<'static, Field>, what: &str, done: impl Fn(&Harness<'static, Field>) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done(harness) {
        assert!(std::time::Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(std::time::Duration::from_millis(5));
        harness.step();
    }
}

fn wait_for(harness: &mut Harness<'static, Field>, label: &str) {
    wait_until(harness, label, |harness| harness.query_by_label(label).is_some());
}

fn shown(harness: &Harness<'static, Field>) -> Vec<String> {
    harness.state().1.offered.iter().map(|target| target.label.clone()).collect()
}

fn has_focus(harness: &Harness<'static, Field>) -> bool {
    harness.ctx.memory(|memory| memory.has_focus(id()))
}

#[test]
fn what_may_come_next_shows_while_typing_and_enter_takes_it_before_it_evaluates() {
    let (mut harness, _program) = field();
    type_text(&mut harness, "i");
    wait_for(&mut harness, "items : List");
    // The frame's own variable was not among the adapter's.
    assert_eq!(shown(&harness), ["in_frame_1 : int[]", "items : List", "isOpen() : boolean", "Items - com.example"]);
    type_text(&mut harness, "t");
    assert_eq!(shown(&harness), ["items : List", "Items - com.example"]);

    press(&mut harness, egui::Key::Enter);
    assert_eq!(harness.state().1.text, "items");
    assert!(shown(&harness).is_empty() && harness.state().0.asked().is_none());

    type_text(&mut harness, ".");
    wait_for(&mut harness, "charAt(int index) : char");
    assert_eq!(shown(&harness), ["hash : int", "trim() : String", "charAt(int index) : char"], "no variables after a dot");
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::Tab);
    assert_eq!(harness.state().1.text, "items.charAt()");
    assert!(has_focus(&harness));
    type_text(&mut harness, "0");
    assert_eq!(harness.state().1.text, "items.charAt(0)");
    assert!(shown(&harness).is_empty());

    press(&mut harness, egui::Key::Enter);
    assert_eq!(harness.state().0.asked().unwrap().0, "items.charAt(0)");
}

#[test]
fn enter_evaluates_a_name_typed_to_its_end() {
    let (mut harness, _program) = field();
    type_text(&mut harness, "items");
    wait_for(&mut harness, "items : List");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(harness.state().0.asked().unwrap().0, "items");
    harness.run_steps(5);
    assert!(shown(&harness).is_empty());
}

#[test]
fn escape_closes_only_the_popup_and_ctrl_space_opens_it() {
    let (mut harness, _program) = field();
    type_text(&mut harness, "i");
    wait_for(&mut harness, "items : List");
    press(&mut harness, egui::Key::Escape);
    harness.run_steps(5);
    assert!(shown(&harness).is_empty() && has_focus(&harness));

    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Space);
    wait_for(&mut harness, "items : List");
    assert_eq!(harness.state().1.text, "i");
    // Another word is not what was asked about.
    press(&mut harness, egui::Key::Backspace);
    assert!(shown(&harness).is_empty());
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Space);
    wait_for(&mut harness, "items : List");

    harness.get_by_label("elsewhere").click();
    harness.run_steps(3);
    assert!(shown(&harness).is_empty() && !has_focus(&harness));
}

#[test]
fn a_click_takes_a_completion_and_leaves_the_caret_in_the_field() {
    let (mut harness, _program) = field();
    type_text(&mut harness, "i");
    wait_for(&mut harness, "isOpen() : boolean");
    harness.run_steps(2);
    harness.get_by_label("isOpen() : boolean").click();
    harness.run_steps(3);
    assert_eq!(harness.state().1.text, "isOpen()");
    assert!(has_focus(&harness) && shown(&harness).is_empty());
    type_text(&mut harness, "!");
    assert_eq!(harness.state().1.text, "isOpen()!");
}

/// In a string nothing fits, the frame's variables no more than the rest.
#[test]
fn nothing_shows_in_a_string_nor_for_a_number() {
    let (mut harness, _program) = field();
    type_text(&mut harness, "\"i");
    wait_until(&mut harness, "the answer", |harness| harness.state().1.answered);
    assert!(shown(&harness).is_empty());

    let (mut harness, _program) = field();
    type_text(&mut harness, "1");
    assert!(harness.state().1.asked.is_none());
}
