//! Exceptions a program pauses on.

use std::path::Path;
use std::sync::mpsc::Receiver;

use fg_extension::ExceptionChoice;
use serde_json::Value;
use test_support::absolute;

use super::attaching_test::awaiting_program;
use super::{agreeable_adapter, paused_and_asked, paused_in, poll_until, settle};
use crate::debug_state::evaluation::last_line;
use crate::debug_state::*;
use crate::lsp_state::LspState;

#[test]
fn an_exceptions_traceback_is_cut_to_what_it_says() {
    let traceback = "Traceback (most recent call last):\n  File \"<string>\", line 1\nNameError: name 'nope' is not defined\n";
    assert_eq!(last_line(traceback.to_string()), "NameError: name 'nope' is not defined");
    assert_eq!(last_line("cannot find symbol".to_string()), "cannot find symbol");
    assert_eq!(last_line(String::new()), "");
}

fn names_of(asked: &Receiver<(String, Value)>) -> Vec<String> {
    asked.try_iter().map(|(command, _)| command).collect()
}

#[test]
fn a_thrown_exception_is_told_and_shown_where_the_projects_code_met_it() {
    let frame = |id: i64, path: &str| json!({ "id": id, "name": "f", "line": 4, "thrown": true, "source": { "path": absolute(path) } });
    let frames = json!([frame(1, "/usr/lib/a.py"), frame(2, "/p/.venv/lib/b.py"), frame(3, "/p/src/c.py"), frame(4, "/p/d.py")]);
    let (mut state, _program, asked) = paused_and_asked(frames);
    assert_eq!(state.exception(), Some(""), "not known yet");
    settle(&mut state, &[]);

    assert_eq!(state.exception(), Some("a.Lost: no order"));
    assert_eq!(state.paused_location(), Some((Path::new(&absolute("/p/src/c.py")), 3)));
    assert_eq!(state.selected_frame(), 2);
    assert_eq!(state.variables()[0].variables[0].name, "in_frame_3");
    // java-debug runs the exception's `toString()`, after which it has to look
    // at the frames anew.
    let names = names_of(&asked);
    let at = |name: &str| names.iter().position(|command| command == name).unwrap();
    assert!(at("exceptionInfo") < at("scopes"), "{names:?}");

    state.select_frame(0);
    assert_eq!(state.paused_location(), Some((Path::new(&absolute("/p/src/c.py")), 3)), "it is still paused there");
}

#[test]
fn an_exception_outside_of_the_project_is_shown_where_it_was_thrown_and_a_breakpoint_tells_of_none() {
    let thrown = json!([{ "id": 1, "name": "f", "line": 4, "thrown": true, "source": { "path": absolute("/usr/lib/a.py") } }]);
    let (state, _program) = paused_in(thrown);
    assert_eq!(state.paused_location(), Some((Path::new(&absolute("/usr/lib/a.py")), 3)));

    let (state, _program) = paused_in(json!([{ "id": 1, "name": "f", "line": 4, "source": { "path": absolute("/usr/lib/a.py") } }]));
    assert_eq!(state.exception(), None);
}

fn pausing_on(filters: &[&str]) -> ExceptionChoice {
    ExceptionChoice { filters: filters.iter().map(|filter| filter.to_string()).collect(), classes: Vec::new() }
}

#[test]
fn the_exceptions_to_pause_on_are_sent_before_the_program_goes_on_and_when_they_change() {
    let (port, asked) = agreeable_adapter(json!([{ "id": 1, "name": "f", "line": 4 }]));
    let mut state = awaiting_program(port);
    let mut lsp = LspState::default();
    let mut pause_on = |state: &mut DebugState, filters: &[&str]| {
        state.pause_on(&mut lsp, test_support::languages(), pausing_on(filters));
    };
    pause_on(&mut state, &["uncaught"]);
    let _program = std::net::TcpStream::connect(("127.0.0.1", state.run.as_ref().unwrap().relay.port())).unwrap();
    poll_until(&mut state, "the pause", DebugState::is_paused);
    settle(&mut state, &[]);
    let names = names_of(&asked);
    assert_eq!(names[..4], ["initialize", "attach", "setExceptionBreakpoints", "configurationDone"]);

    pause_on(&mut state, &["uncaught"]);
    pause_on(&mut state, &[]);
    pause_on(&mut state, &[]);
    // Answered after everything sent before it.
    state.evaluate("x".to_string());
    settle(&mut state, &[]);
    let sent: Vec<Value> = asked.try_iter().filter(|(command, _)| command == "setExceptionBreakpoints").map(|(_, args)| args).collect();
    assert_eq!(sent, [json!({ "filters": [] })]);
}

#[test]
fn a_program_waits_until_the_server_knows_whose_exceptions_to_pass_over() {
    let (port, _asked) = agreeable_adapter(json!([]));
    let mut state = awaiting_program(port);
    let (tx, rx) = std::sync::mpsc::channel();
    state.server_told = Some(ServerTold { exceptions: pausing_on(&["caught"]), rx: Some(rx) });
    let _program = std::net::TcpStream::connect(("127.0.0.1", state.run.as_ref().unwrap().relay.port())).unwrap();
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        state.pause_on(&mut LspState::default(), test_support::languages(), pausing_on(&["caught"]));
        state.poll(test_support::languages(), std::iter::empty());
        assert!(matches!(state.phase, Phase::AwaitingProgram));
    }

    tx.send(Ok(Value::Null)).unwrap();
    state.pause_on(&mut LspState::default(), test_support::languages(), pausing_on(&["caught"]));
    poll_until(&mut state, "the program", |state| !matches!(state.phase, Phase::AwaitingProgram));
}

#[test]
fn an_exception_is_told_by_its_class_and_message_each_once() {
    let told = |id: &str, description: &str| parse_exception(&json!({ "exceptionId": id, "description": description }));
    assert_eq!(told("a.Lost", "\"a.Lost: no \"b\"\"").as_deref(), Some("a.Lost: no \"b\""));
    assert_eq!(told("ValueError", "bad").as_deref(), Some("ValueError: bad"));
    assert_eq!(told("ValueError", "").as_deref(), Some("ValueError"));
    assert_eq!(told("ValueError      (note: x)", "bad").as_deref(), Some("ValueError (note: x): bad"));
    assert_eq!(parse_exception(&json!({})), None);
}
