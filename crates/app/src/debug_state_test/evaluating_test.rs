//! Watches and expressions of a paused frame.

use serde_json::Value;

use super::attaching_test::awaiting_program;
use super::{agreeable_adapter, evaluated, paused_and_asked, poll_until, settle, value};
use crate::debug_state::evaluation::WATCH_TIME_LIMIT;
use crate::debug_state::*;

#[test]
fn a_watch_is_evaluated_once_a_pause_and_again_in_another_frame() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "inner" }, { "id": 2, "name": "outer" }]));
    let mut watches = vec!["a".to_string(), "bad".to_string()];
    settle(&mut state, &watches);
    settle(&mut state, &watches);
    assert_eq!(evaluated(&asked), [("a".to_string(), 1), ("bad".to_string(), 1)]);
    assert_eq!(value(state.watched("a")), Ok("a in 1"));
    assert_eq!(value(state.watched("bad")), Err("no such variable"));

    watches.push("b".to_string());
    settle(&mut state, &watches);
    assert_eq!(evaluated(&asked), [("b".to_string(), 1)], "only the new one");

    state.select_frame(1);
    assert!(state.watched("a").is_none());
    settle(&mut state, &watches);
    assert_eq!(value(state.watched("a")), Ok("a in 2"));
}

/// It may have changed any of them, e.g. by an assignment.
#[test]
fn an_expression_asked_for_is_evaluated_once_and_refreshes_everything_else() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "main" }]));
    let watches = ["a".to_string()];
    settle(&mut state, &watches);
    asked.try_iter().for_each(drop);

    state.evaluate("x = 1".to_string());
    assert!(matches!(state.asked(), Some(("x = 1", None))));
    settle(&mut state, &watches);
    assert_eq!(value(state.asked().unwrap().1), Ok("x = 1 in 1"));
    let commands: Vec<String> = asked.try_iter().map(|(command, _)| command).collect();
    assert_eq!(commands, ["evaluate", "scopes", "variables", "evaluate"]);

    state.evaluate("bad".to_string());
    settle(&mut state, &watches);
    assert_eq!(value(state.asked().unwrap().1), Err("no such variable"));
    assert_eq!(evaluated(&asked), [("bad".to_string(), 1)], "it changed nothing");
}

/// A step would wait for all of them.
#[test]
fn nothing_else_is_asked_for_while_an_expression_runs_and_what_is_left_dropped_on_continue() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "main" }]));
    settle(&mut state, &[]);
    let lazy = state.variables()[0].variables[1].clone();
    asked.try_iter().for_each(drop);

    state.evaluate("slow()".to_string());
    state.load_children(lazy.clone());
    state.sync_watches(&["a".to_string()]);
    assert!(state.children(&lazy).is_some_and(|children| children.is_loading() && children.rx.is_none()));
    state.continue_();
    poll_until(&mut state, "the program's end", |state| matches!(state.phase, Phase::AwaitingProgram));
    let commands: Vec<String> = asked.try_iter().map(|(command, _)| command).collect();
    assert_eq!(commands, ["evaluate", "continue"]);
    poll_until(&mut state, "the value nobody waits for", |state| state.left_running.is_none());
    assert!(state.take_notices().is_empty());
}

/// Makes what is being evaluated look as if it took too long. Whether anything
/// is.
pub(crate) fn overrun(state: &mut DebugState) -> bool {
    let in_pause = match &mut state.phase {
        Phase::Attached { paused: Some(frame), .. } => frame.evaluating.as_mut(),
        _ => None,
    };
    let Some(evaluation) = in_pause.or(state.left_running.as_mut()) else { return false };
    evaluation.since -= WATCH_TIME_LIMIT;
    state.notice_slow_evaluation();
    true
}

#[test]
fn a_watch_that_takes_too_long_is_evaluated_again_only_when_asked_for() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "inner" }, { "id": 2, "name": "outer" }]));
    let watches = ["a".to_string(), "b".to_string()];
    settle(&mut state, &[]);
    state.sync_watches(&watches);
    assert_eq!(state.slow_watch("a"), None);
    assert!(overrun(&mut state));
    assert_eq!(state.slow_watch("a"), Some(SlowWatch::Running));

    settle(&mut state, &watches);
    assert_eq!(value(state.watched("a")), Ok("a in 1"), "late, but there");
    assert_eq!(value(state.watched("b")), Ok("b in 1"));
    assert_eq!(evaluated(&asked), [("a".to_string(), 1), ("b".to_string(), 1)]);

    // Its value may be another one now.
    state.evaluate("x = 1".to_string());
    settle(&mut state, &watches);
    assert!(state.watched("a").is_none() && state.slow_watch("a") == Some(SlowWatch::Skipped));
    assert_eq!(evaluated(&asked), [("x = 1".to_string(), 1), ("b".to_string(), 1)]);

    state.select_frame(1);
    settle(&mut state, &watches);
    assert!(state.watched("a").is_none() && state.slow_watch("a") == Some(SlowWatch::Skipped));
    assert_eq!(evaluated(&asked), [("b".to_string(), 2)]);

    state.evaluate_watch("a");
    settle(&mut state, &watches);
    assert_eq!(value(state.watched("a")), Ok("a in 2"));
    assert_eq!(state.slow_watch("a"), None, "it was quick this time");
}

#[test]
fn a_watch_that_never_ends_is_told_of_once_and_left_out_of_the_next_session() {
    let frames = json!([{ "id": 1, "name": "main" }]);
    let (mut state, _program, _asked) = paused_and_asked(frames.clone());
    let watches = ["endless()".to_string(), "a".to_string()];
    settle(&mut state, &[]);
    state.sync_watches(&watches);
    state.step_over();
    state.poll(test_support::languages(), std::iter::empty());
    assert!(state.take_notices().is_empty(), "it may still end");
    assert!(overrun(&mut state));
    assert_eq!(state.take_notices(), [fg_i18n::msg::debug_still_evaluating("endless()")]);
    state.poll(test_support::languages(), std::iter::empty());
    assert!(state.take_notices().is_empty());
    state.stop();

    let (port, asked) = agreeable_adapter(frames);
    let next = awaiting_program(port);
    (state.phase, state.run) = (next.phase, next.run);
    let _program = std::net::TcpStream::connect(("127.0.0.1", state.run.as_ref().unwrap().relay.port())).unwrap();
    poll_until(&mut state, "the pause", DebugState::is_paused);
    settle(&mut state, &watches);
    assert_eq!(value(state.watched("a")), Ok("a in 1"));
    assert_eq!(state.slow_watch("endless()"), Some(SlowWatch::Skipped));
    assert_eq!(evaluated(&asked), [("a".to_string(), 1)]);
}

/// The user asked for it, and may ask again.
#[test]
fn an_expression_that_never_ends_is_told_of_but_can_still_be_watched() {
    let (mut state, _program, _asked) = paused_and_asked(json!([{ "id": 1, "name": "main" }]));
    settle(&mut state, &[]);
    state.evaluate("endless()".to_string());
    assert!(overrun(&mut state));
    assert!(state.take_notices().is_empty(), "nothing waits for it yet");
    state.continue_();
    state.poll(test_support::languages(), std::iter::empty());
    assert_eq!(state.take_notices(), [fg_i18n::msg::debug_still_evaluating("endless()")]);
    assert!(state.slow_watches.is_empty());
}

#[test]
fn a_frame_selected_while_an_expression_runs_does_not_get_its_value() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "inner" }, { "id": 2, "name": "outer" }]));
    settle(&mut state, &[]);
    state.sync_watches(&["a".to_string()]);
    state.select_frame(1);
    settle(&mut state, &["a".to_string()]);
    assert_eq!(value(state.watched("a")), Ok("a in 2"));
    assert_eq!(evaluated(&asked), [("a".to_string(), 1), ("a".to_string(), 2)]);
}

#[test]
fn completions_are_asked_for_with_the_carets_place_and_dropped_in_another_frame() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "inner" }, { "id": 2, "name": "outer" }]));
    settle(&mut state, &[]);
    asked.try_iter().for_each(drop);

    // While the first is on its way only the last call counts. `é` is one
    // UTF-16 unit, `𝄞` two.
    for typed in ["i", "it", "é𝄞.i"] {
        state.complete(typed, " + 1");
    }
    settle(&mut state, &[]);
    let requests: Vec<(String, Value)> = asked.try_iter().collect();
    let sent = |text: &str, column: u32| ("completions".to_string(), json!({ "text": text, "line": 1, "column": column, "frameId": 1 }));
    assert_eq!(requests, [sent("i + 1", 2), sent("é𝄞.i + 1", 6)]);
    let answer = state.completions().unwrap();
    assert_eq!(answer.typed, "é𝄞.i");
    assert_eq!(
        answer.targets[2],
        CompletionTarget { label: "hash : int".to_string(), text: "hash".to_string(), kind: "field".to_string(), sort_text: "1".to_string() }
    );

    state.complete("i", "");
    state.select_frame(1);
    settle(&mut state, &[]);
    assert!(state.completions().is_none(), "those were the other frame's");
}

#[test]
fn an_adapter_that_offers_no_completions_is_not_asked_for_any() {
    let (mut state, _program, asked) = paused_and_asked(json!([{ "id": 1, "name": "main" }]));
    settle(&mut state, &[]);
    asked.try_iter().for_each(drop);
    state.capabilities.completions = false;
    state.complete("i", "");
    settle(&mut state, &[]);
    assert_eq!(asked.try_iter().count(), 0);
}
