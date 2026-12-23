use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::*;
use crate::debug_state::debug_state_test::{paused_in, poll_until};

struct Panel {
    state: DebugState,
    clicked: Option<SourceLocation>,
}

/// The panel of a program paused in `Inner.java`, called from `Outer.java`.
fn panel() -> (Harness<'static, Panel>, std::net::TcpStream) {
    let frame = |id: i64, name: &str| {
        let path = std::env::temp_dir().join(format!("{name}.java"));
        json!({ "id": id, "name": name, "line": 4, "source": { "name": format!("{name}.java"), "path": path } })
    };
    let (mut state, program) = paused_in(json!([frame(1, "Inner"), frame(2, "Outer")]));
    poll_until(&mut state, "the variables", |state| !state.variables().is_empty());
    let harness = Harness::builder().with_size([400.0, 4_000.0]).build_ui_state(
        |ui, panel: &mut Panel| {
            panel.state.poll(test_support::languages(), std::iter::empty());
            if let Some(location) = show(ui, &mut panel.state) {
                panel.clicked = Some(location);
            }
        },
        Panel { state, clicked: None },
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
fn the_side_panel_keeps_its_width_whatever_it_shows() {
    let (paused, _program) = paused_in(json!([{ "id": 1, "name": "main" }]));
    for state in [DebugState::default(), paused] {
        let mut harness = Harness::new_ui_state(
            |ui, (state, width): &mut (DebugState, f32)| {
                let panel = egui::Panel::right("debug").resizable(true).default_size(280.0);
                *width = panel.show(ui, |ui| show(ui, state)).response.rect.width();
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
