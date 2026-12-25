use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::{BuildRow, BuildState, MAX_ROWS};

fn state(lines: impl IntoIterator<Item = String>) -> BuildState {
    let mut state = BuildState::default();
    lines.into_iter().for_each(|line| state.push_line(line));
    state
}

fn harness(state: BuildState) -> Harness<'static, BuildState> {
    let show = |ui: &mut egui::Ui, state: &mut BuildState| {
        super::super::show(ui, state, false);
    };
    Harness::builder().with_size(egui::vec2(400.0, 200.0)).build_ui_state(show, state)
}

/// The text of each row there is a widget for.
fn painted(harness: &Harness<'_, BuildState>) -> Vec<String> {
    harness.query_all_by_label_contains("row ").map(|node| node.accesskit_node().value().unwrap_or_default()).collect()
}

#[test]
fn only_the_rows_in_sight_are_drawn_and_the_last_ones_first() {
    let long = "and more ".repeat(40);
    let lines = (0..2_000).map(|n| if n % 3 == 0 { format!("row {n} {long}") } else { format!("row {n}") });
    let mut harness = harness(state(lines));
    harness.run();
    let rows = painted(&harness);
    assert!(rows.len() < 30, "{}", rows.len());
    assert_eq!(rows.last().unwrap(), "row 1999");
    // Each where it would be had all of them been laid out.
    let bottom = harness.get_by_label("row 1999").rect().bottom();
    assert!((180.0..=200.0).contains(&bottom), "{bottom}");

    harness.hover_at(egui::pos2(200.0, 100.0));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 100_000.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run_steps(60);
    let rows = painted(&harness);
    assert!(rows[0].starts_with("row 0 and") && rows.len() < 30, "{rows:?}");
}

#[test]
fn a_new_width_or_new_rows_are_measured() {
    let mut harness = harness(state((0..50).map(|n| format!("row {n} {}", "word ".repeat(30)))));
    let mut height = |width: f32| {
        harness.set_size(egui::vec2(width, 200.0));
        harness.run();
        harness.state().layout.height()
    };
    let wide = height(2_000.0);
    assert!(height(300.0) > wide * 2.0);
    assert_eq!(height(2_000.0), wide);
    harness.state_mut().push_line("row 50".to_string());
    harness.run();
    assert!(harness.state().layout.height() > wide);
}

#[test]
fn the_oldest_rows_go_where_there_are_too_many() {
    let mut state = state((0..MAX_ROWS).map(|n| format!("row {n}")));
    egui::__run_test_ui(|ui| state.layout.measure(ui, &state.rows));
    let whole = state.layout.height();
    state.push_line("the last".to_string());
    assert_eq!((state.dropped, state.rows.len()), (MAX_ROWS / 10, MAX_ROWS - MAX_ROWS / 10 + 1));
    assert_eq!(state.rows[0].text, format!("row {}", MAX_ROWS / 10));
    let left = state.layout.height();
    assert!((left - whole * 0.9).abs() < 1.0, "{left} of {whole}");
}

#[test]
fn an_address_opens_in_the_browser_and_the_text_around_it_does_nothing() {
    let mut harness = harness(state(["  Local:   http://localhost:5173/ (up)".to_string()]));
    harness.run();
    let row = harness.get_by_label_contains("Local").rect();
    let opened = |harness: &mut Harness<'_, BuildState>, characters: f32| {
        // The row is 38 characters wide.
        let at = egui::pos2(row.left() + row.width() * characters / 38.0, row.center().y);
        harness.hover_at(at);
        harness.drag_at(at);
        harness.step();
        // By itself, as a step draws a frame for each event and tells of the last.
        let released = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        };
        harness.event(released);
        harness.step();
        harness.output().platform_output.commands.iter().find_map(|command| match command {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        })
    };
    assert_eq!(opened(&mut harness, 4.0), None);
    harness.run_steps(40);
    assert_eq!(opened(&mut harness, 20.0).as_deref(), Some("http://localhost:5173/"));
    harness.run_steps(40);
    assert_eq!(opened(&mut harness, 35.5), None);
}

#[test]
fn a_row_knows_its_addresses_when_it_arrives() {
    let row = BuildRow::new("at http://a.test, http://b.test.".to_string(), None);
    assert_eq!(row.links, [3..16, 18..31]);
}

/// What a frame of a long log costs.
///
/// `cargo test --release -p foxgarden log_frame_cost -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn log_frame_cost() {
    for count in [1_000, 10_000, 50_000] {
        let mut harness = harness(state((0..count).map(|n| format!("row {n} 12:00:00 INFO some.package.Name : a line of a log"))));
        harness.run();
        let started = std::time::Instant::now();
        harness.run_steps(20);
        println!("{count} rows: {:?} a frame", started.elapsed() / 20);
    }
}
