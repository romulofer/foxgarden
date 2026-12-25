use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::*;
use crate::debug_state::debug_state_test::{overrun, paused_in, poll_until};

struct Panel {
    state: DebugState,
    inputs: ExpressionInputs,
    clicked: Option<SourceLocation>,
    watches: Vec<String>,
}

/// The panel of a program paused in `Inner.java`, called from `Outer.java`.
fn panel() -> (Harness<'static, Panel>, std::net::TcpStream) {
    panel_of_one_stopped(false)
}

/// `panel`, for an exception if one was `thrown`.
fn panel_of_one_stopped(thrown: bool) -> (Harness<'static, Panel>, std::net::TcpStream) {
    let frame = |id: i64, name: &str| {
        let path = std::env::temp_dir().join(format!("{name}.java"));
        json!({ "thrown": thrown, "id": id, "name": name, "line": 4, "source": { "name": format!("{name}.java"), "path": path } })
    };
    let (mut state, program) = paused_in(json!([frame(1, "Inner"), frame(2, "Outer")]));
    poll_until(&mut state, "the variables", |state| !state.variables().is_empty());
    let harness = Harness::builder().with_size([400.0, 4_000.0]).build_ui_state(
        |ui, panel: &mut Panel| {
            panel.state.poll(test_support::languages(), std::iter::empty());
            panel.state.sync_watches(&panel.watches);
            if let Some(location) = show(ui, &mut panel.state, &mut panel.inputs, &mut panel.watches) {
                panel.clicked = Some(location);
            }
        },
        Panel { state, inputs: ExpressionInputs::default(), clicked: None, watches: Vec::new() },
    );
    (harness, program)
}

/// Runs frames until `label` shows: what the adapter is asked for takes some.
fn wait_for(harness: &mut Harness<'static, Panel>, label: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while harness.query_by_label(label).is_none() {
        assert!(std::time::Instant::now() < deadline, "{label} never showed");
        std::thread::sleep(std::time::Duration::from_millis(5));
        harness.step();
    }
}

#[test]
fn a_click_on_a_frame_goes_to_it_and_shows_its_variables() {
    let (mut harness, _program) = panel();
    wait_for(&mut harness, "in_frame_1: int[250] (int[])");

    harness.get_by_label("Outer  (Outer.java:4)").click();
    wait_for(&mut harness, "in_frame_2: int[250] (int[])");
    assert!(harness.query_by_label("in_frame_1: int[250] (int[])").is_none());
    let clicked = harness.state().clicked.clone().unwrap();
    assert_eq!((clicked.path, clicked.line), (std::env::temp_dir().join("Outer.java"), 3));
}

#[test]
fn a_click_on_an_array_shows_its_elements_and_then_more_of_them() {
    let (mut harness, _program) = panel();
    wait_for(&mut harness, "in_frame_1: int[250] (int[])");
    assert!(harness.query_by_label("0: element 0").is_none());

    harness.get_by_label("in_frame_1: int[250] (int[])").click();
    wait_for(&mut harness, "99: element 99");
    assert!(harness.query_by_label("100: element 100").is_none());

    harness.get_by_label(t().debug.show_more).click();
    wait_for(&mut harness, "199: element 199");
}

/// Its `toString()` runs only on a click, also after a pause at which it was
/// open.
#[test]
fn a_click_on_an_object_asks_for_its_value_and_shows_its_fields() {
    let (mut harness, _program) = panel();
    for frame in ["Inner  (Inner.java:4)", "Outer  (Outer.java:4)"] {
        harness.get_by_label(frame).click();
        wait_for(&mut harness, "lazy: Foo@1");
        harness.run_steps(5);
        assert!(harness.query_by_label("lazy: Foo@1 \"a foo\"").is_none());
        assert!(harness.query_by_label("field: 1").is_none());
        if frame.starts_with("Inner") {
            harness.get_by_label("lazy: Foo@1").click();
            wait_for(&mut harness, "lazy: Foo@1 \"a foo\"");
            wait_for(&mut harness, "field: 1");
        }
    }
}

#[test]
fn a_typed_expression_shows_its_value_and_can_be_watched_and_not_any_more() {
    let (mut harness, _program) = panel();
    wait_for(&mut harness, "in_frame_1: int[250] (int[])");
    let id = egui::Id::new("debug_expression");
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    harness.step();
    harness.event(egui::Event::Text("size()".to_string()));
    harness.step();
    assert!(harness.query_by_label("size(): size() in 1 (int[])").is_none(), "not before Enter");
    harness.key_press(egui::Key::Enter);
    wait_for(&mut harness, "size(): size() in 1 (int[])");
    assert!(harness.ctx.memory(|memory| memory.has_focus(id)), "for the next one");

    // What it holds shows like any variable's.
    harness.get_by_label("size(): size() in 1 (int[])").click();
    wait_for(&mut harness, "99: element 99");
    harness.get_by_label("size(): size() in 1 (int[])").click();
    harness.run_steps(20);

    harness.get_by_label("+").click();
    harness.step();
    assert_eq!(harness.state().watches, ["size()"]);
    // Gone from another frame, where only the watch is evaluated again.
    harness.get_by_label("Outer  (Outer.java:4)").click();
    wait_for(&mut harness, "size(): size() in 2 (int[])");
    assert!(harness.query_by_label("+").is_none());

    harness.get_by_label("×").click();
    harness.run_steps(2);
    assert!(harness.state().watches.is_empty());
    assert!(harness.query_by_label("size(): size() in 2 (int[])").is_none());
}

/// Runs frames until something is being evaluated, then has it take too long.
fn overrun_next(harness: &mut Harness<'static, Panel>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !overrun(&mut harness.state_mut().state) {
        assert!(std::time::Instant::now() < deadline, "nothing was evaluated");
        harness.step();
    }
}

#[test]
fn a_watch_that_takes_too_long_says_so_and_has_a_button_that_evaluates_it() {
    let (mut harness, _program) = panel();
    harness.state_mut().watches = vec!["a()".to_string()];
    overrun_next(&mut harness);
    wait_for(&mut harness, "a(): a() in 1 (int[])");
    assert!(harness.query_by_label("▶").is_none());

    harness.get_by_label("Outer  (Outer.java:4)").click();
    wait_for(&mut harness, t().debug.slow_watch_skipped);
    harness.run_steps(5);
    assert!(harness.query_by_label("a(): a() in 2 (int[])").is_none());
    harness.get_by_label("▶").click();
    wait_for(&mut harness, "a(): a() in 2 (int[])");
    assert!(harness.query_by_label("▶").is_none());

    harness.state_mut().watches.push("endless()".to_string());
    overrun_next(&mut harness);
    wait_for(&mut harness, t().debug.slow_watch_running);
    assert!(harness.query_by_label("▶").is_none(), "it is being evaluated");
}

/// The panel with these watches, their values there.
fn watching(watches: &[&str]) -> (Harness<'static, Panel>, std::net::TcpStream) {
    let (mut harness, program) = panel();
    harness.state_mut().watches = watches.iter().map(|watch| watch.to_string()).collect();
    for watch in watches {
        wait_for(&mut harness, &format!("{watch}: {watch} in 1 (int[])"));
    }
    (harness, program)
}

/// Starts editing the watch at `index` among those not being edited.
fn edit(harness: &mut Harness<'static, Panel>, index: usize) {
    harness.get_all_by_label("✏").nth(index).unwrap().click();
    harness.run_steps(3);
    assert!(is_editing(harness));
}

fn is_editing(harness: &Harness<'static, Panel>) -> bool {
    let focused = harness.ctx.memory(|memory| memory.has_focus(watch_field_id()));
    assert_eq!(harness.state().inputs.edit.is_some(), focused);
    focused
}

fn type_text(harness: &mut Harness<'static, Panel>, text: &str) {
    harness.event(egui::Event::Text(text.to_string()));
    harness.step();
}

fn press(harness: &mut Harness<'static, Panel>, key: egui::Key) {
    harness.key_press(key);
    harness.run_steps(2);
}

#[test]
fn a_watch_is_edited_in_its_place_and_enter_keeps_it() {
    let (mut harness, _program) = watching(&["a()", "b()", "c()"]);
    edit(&mut harness, 1);
    assert!(harness.query_by_label("b(): b() in 1 (int[])").is_none());
    type_text(&mut harness, " + 1");
    assert_eq!(harness.state().watches, ["a()", "b()", "c()"], "not before Enter");
    press(&mut harness, egui::Key::Enter);
    assert!(!is_editing(&harness));
    assert_eq!(harness.state().watches, ["a()", "b() + 1", "c()"]);
    wait_for(&mut harness, "b() + 1: b() + 1 in 1 (int[])");
}

#[test]
fn escape_or_nothing_typed_leaves_a_watch_as_it_was() {
    let (mut harness, _program) = watching(&["a()"]);
    edit(&mut harness, 0);
    type_text(&mut harness, " + 1");
    press(&mut harness, egui::Key::Escape);
    assert!(!is_editing(&harness));
    assert_eq!(harness.state().watches, ["a()"]);

    // What was typed the last time is not there again.
    edit(&mut harness, 0);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run_steps(2);
    assert_eq!(harness.state().inputs.edit.as_ref().unwrap().field.expression(), "a()");
    for _ in 0..3 {
        press(&mut harness, egui::Key::Backspace);
    }
    press(&mut harness, egui::Key::Enter);
    assert!(!is_editing(&harness));
    assert_eq!(harness.state().watches, ["a()"]);
}

/// The other one above as well as below, so drawn before or after it.
#[test]
fn a_click_on_another_watch_keeps_what_was_typed_and_edits_that_one() {
    let (mut harness, _program) = watching(&["a()", "b()"]);
    edit(&mut harness, 1);
    type_text(&mut harness, " + 1");
    edit(&mut harness, 0);
    assert_eq!(harness.state().watches, ["a()", "b() + 1"]);
    type_text(&mut harness, " + 2");
    edit(&mut harness, 0);
    assert_eq!(harness.state().watches, ["a() + 2", "b() + 1"]);
    assert_eq!(harness.state().inputs.edit.as_ref().unwrap().watch, "b() + 1");
}

/// As a step does, with the caret still in the field.
#[test]
fn a_program_that_goes_on_keeps_what_was_typed() {
    let (mut harness, _program) = watching(&["a()"]);
    edit(&mut harness, 0);
    type_text(&mut harness, " + 1");
    let paused = std::mem::take(&mut harness.state_mut().state);
    harness.run_steps(3);
    harness.state_mut().state = paused;
    harness.run_steps(2);
    assert!(!is_editing(&harness));
    assert_eq!(harness.state().watches, ["a() + 1"]);
}

#[test]
fn a_watch_edited_into_another_becomes_that_one() {
    let (mut harness, _program) = watching(&["a()", "a() + 1"]);
    edit(&mut harness, 0);
    type_text(&mut harness, " + 1");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(harness.state().watches, ["a() + 1"]);
}

/// Escape and Enter are the popup's first, as in the field above.
#[test]
fn a_watch_is_completed_while_it_is_edited() {
    let (mut harness, _program) = watching(&["a()"]);
    edit(&mut harness, 0);
    type_text(&mut harness, " + ");
    type_text(&mut harness, "i");
    wait_for(&mut harness, "items : List");
    press(&mut harness, egui::Key::Escape);
    assert!(is_editing(&harness) && harness.query_by_label("items : List").is_none());

    type_text(&mut harness, "t");
    wait_for(&mut harness, "items : List");
    harness.get_by_label("items : List").click();
    harness.run_steps(3);
    assert!(is_editing(&harness));
    press(&mut harness, egui::Key::Enter);
    assert_eq!(harness.state().watches, ["a() + items"]);
}

#[test]
fn the_side_panel_keeps_its_width_whatever_it_shows() {
    let (paused, _program) = paused_in(json!([{ "id": 1, "name": "main" }]));
    for state in [DebugState::default(), paused] {
        let mut harness = Harness::new_ui_state(
            |ui, (state, width): &mut (DebugState, f32)| {
                let panel = egui::Panel::right("debug").resizable(true).default_size(280.0);
                *width = panel.show(ui, |ui| show(ui, state, &mut ExpressionInputs::default(), &mut Vec::new())).response.rect.width();
            },
            (state, 0.0),
        );
        harness.run_steps(5);
        assert!(harness.state().1 >= 280.0, "{}", harness.state().1);
    }
}

#[test]
fn a_long_value_is_cut_between_characters() {
    assert_eq!(cut("ação", 3), "açã…");
    assert_eq!(cut("ação", 4), "ação");
}

#[test]
fn the_exception_a_program_is_paused_at_is_told() {
    let (mut harness, _program) = panel_of_one_stopped(true);
    wait_for(&mut harness, "a.Lost: no order");
    harness.get_by_label(t().debug.exception);

    let (harness, _program) = panel();
    assert!(harness.query_by_label(t().debug.exception).is_none());
}
