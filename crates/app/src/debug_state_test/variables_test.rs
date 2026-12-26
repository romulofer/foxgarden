//! Variables of a paused frame, and those found by a name.

use fg_extension::{DebugVariablePath, DebugVariableStart, DebugVariableStep};

use super::{look, paused_and_asked, paused_in, poll_until, settle, step};
use crate::debug_state::evaluation::names_in;
use crate::debug_state::*;

#[test]
fn another_frames_variables_are_shown_once_it_is_selected() {
    let (mut state, _program) = paused_in(json!([{ "id": 1, "name": "inner" }, { "id": 2, "name": "outer" }]));
    let shown = |state: &DebugState| state.variables().first().map(|group| group.variables[0].name.clone());
    poll_until(&mut state, "the top frame's variables", |state| shown(state).as_deref() == Some("in_frame_1"));

    state.select_frame(1);
    assert!(state.variables_loading() && state.variables().is_empty());
    poll_until(&mut state, "the other frame's variables", |state| shown(state).as_deref() == Some("in_frame_2"));
    assert_eq!(state.selected_frame(), 1);
    assert!(!state.variables_loading());

    state.select_frame(2);
    assert_eq!(state.selected_frame(), 1, "there is no third frame");
}

#[test]
fn a_long_arrays_elements_are_loaded_a_hundred_at_a_time() {
    let (mut state, _program) = paused_in(json!([{ "id": 1, "name": "main" }]));
    poll_until(&mut state, "the variables", |state| !state.variables().is_empty());
    let array = state.variables()[0].variables[0].clone();
    assert!(state.children(&array).is_none(), "nothing is asked for before it is expanded");
    let loaded = |state: &DebugState| {
        let children = state.children(&array).unwrap();
        (!children.is_loading()).then_some(children.entries.len())
    };
    for expected in [100, 200, 250] {
        state.load_children(array.clone());
        state.load_children(array.clone());
        poll_until(&mut state, "the elements", |state| loaded(state).is_some());
        assert_eq!(loaded(&state), Some(expected));
    }
    assert_eq!(state.children(&array).unwrap().entries[249].value, "element 249");
}

pub(super) fn found(name: &str, value: &str) -> Option<(String, String)> {
    Some((name.to_string(), value.to_string()))
}

#[test]
fn what_the_compiler_named_is_shown_by_the_name_in_the_source() {
    let (mut state, _program) = paused_in(json!([{ "id": 1, "name": "main" }]));
    settle(&mut state, &[]);
    let lazy = state.variables()[0].variables[1].clone();
    state.load_children(lazy);
    settle(&mut state, &[]);
    let path = |last: DebugVariableStep| DebugVariablePath { start: DebugVariableStart::Listed, steps: vec![step(&["lazy"], "Shop.this"), last] };
    look(&mut state, &path(step(&["field"], "size")));
    assert_eq!(look(&mut state, &path(step(&["other", "field"], "size"))).0, found("size", "1"), "either name will do");
    let hidden_by = |other: &str| path(DebugVariableStep { unless_beside: vec![other.to_string()], ..step(&["field"], "size") });
    assert_eq!(look(&mut state, &hidden_by("size")).0, found("size", "1"));
    assert_eq!(look(&mut state, &hidden_by("field")).0, None, "the object has one of that name itself");
}

#[test]
fn an_arrays_length_takes_no_look_at_its_elements() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "main" }]));
    settle(&mut state, &[]);
    asked.try_iter().for_each(drop);
    assert_eq!(look(&mut state, &DebugVariablePath::listed(["in_frame_1", "length"])), (found("length", "250"), 0));
    assert_eq!(asked.try_iter().count(), 0);
}

#[test]
fn what_no_scope_lists_is_evaluated_once_in_each_frame() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "inner" }, { "id": 2, "name": "outer" }]));
    settle(&mut state, &[]);
    let evaluated = || asked.try_iter().filter(|(command, _)| command == "evaluate").map(|(_, sent)| sent["context"].clone()).collect::<Vec<_>>();
    evaluated();
    let path = |expression: &str, last: Option<&str>| {
        let steps = std::iter::once(step(&[expression], "count")).chain(last.map(DebugVariableStep::named)).collect();
        DebugVariablePath { start: DebugVariableStart::Evaluated, steps }
    };
    let count = path("Shop.count", None);
    assert_eq!(look(&mut state, &count), (found("", "loading"), 1));
    assert_eq!(look(&mut state, &count), (found("count", "Shop.count in 1"), 0));
    assert_eq!(evaluated(), ["hover"]);
    // An element of what it gives.
    let element = path("Shop.count", Some("3"));
    assert_eq!(look(&mut state, &element), (found("count", "loading"), 1));
    assert_eq!(look(&mut state, &element), (found("3", "element 3"), 0));

    assert_eq!(look(&mut state, &path("bad", None)).1, 1);
    assert_eq!(look(&mut state, &path("bad", None)), (None, 0), "it is not asked again");
    assert_eq!(evaluated().len(), 1);

    // What the user evaluates may have changed it.
    state.evaluate("count = 2".to_string());
    settle(&mut state, &[]);
    assert_eq!(look(&mut state, &count).1, 1);
    state.select_frame(1);
    settle(&mut state, &[]);
    assert_eq!(look(&mut state, &count).1, 1);
    assert_eq!(look(&mut state, &count).0, found("count", "Shop.count in 2"));
}

/// A `toString()` runs the program's code: looking for a variable must not.
#[test]
fn a_variable_is_found_through_objects_but_not_past_one_that_needs_its_to_string() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "main" }]));
    settle(&mut state, &[]);
    asked.try_iter().for_each(drop);
    let look = |state: &mut DebugState, names: &[&str]| look(state, &DebugVariablePath::listed(names.iter().copied()));
    assert_eq!(look(&mut state, &["in_frame_1"]), (found("in_frame_1", "int[250]"), 0));
    assert_eq!(look(&mut state, &["missing"]), (None, 0));
    assert_eq!(look(&mut state, &["lazy", "field"]), (found("lazy", "Foo@1"), 0), "it takes a click");
    assert_eq!(asked.try_iter().count(), 0);

    let lazy = state.variables()[0].variables[1].clone();
    state.load_children(lazy);
    settle(&mut state, &[]);
    assert_eq!(look(&mut state, &["lazy", "field"]), (found("lazy", "loading"), 1), "its fields are asked for");
    assert_eq!(look(&mut state, &["lazy", "field"]), (found("field", "1"), 0));
    assert_eq!(look(&mut state, &["lazy", "missing"]), (None, 0));
    assert_eq!(look(&mut state, &["lazy", "field", "deeper"]), (None, 0), "a number has no fields");
}

#[test]
fn a_path_is_the_names_in_it_and_nothing_else_is_one() {
    let names = |expression: &str| names_in(expression).unwrap_or_default().join(" ");
    assert_eq!(names("order"), "order");
    assert_eq!(names(" order?.id "), "order id");
    assert_eq!(names("this@toDto.id"), "this@toDto id");
    for other in ["", "order.", "a + b", "order.id()", "1", "a..b", "\"a\"", "!a"] {
        assert_eq!(names(other), "", "{other}");
    }
}
