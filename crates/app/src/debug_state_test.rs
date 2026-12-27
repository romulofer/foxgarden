#[path = "debug_state_test/attaching_test.rs"]
pub(crate) mod attaching_test;
#[path = "debug_state_test/breakpoints_test.rs"]
mod breakpoints_test;
#[path = "debug_state_test/evaluating_test.rs"]
mod evaluating_test;
#[path = "debug_state_test/exceptions_test.rs"]
mod exceptions_test;
#[path = "debug_state_test/programs_test.rs"]
mod programs_test;
#[path = "debug_state_test/replies_test.rs"]
mod replies_test;
#[path = "debug_state_test/variables_test.rs"]
mod variables_test;

use fg_core::Breakpoint;

use super::*;
use fg_extension::DebugVariableStep;
use std::path::Path;
use std::sync::mpsc::Receiver;

use fg_core::{Breakpoints, Language};
use fg_extension::DebugVariablePath;
use serde_json::Value;
use crate::debug_stand_ins::StandIns;
use crate::debug_state::paused_frame::VariableGroup;
use crate::debug_state::replies::parse_variables;
use crate::debug_state::variables::name_variables;

use attaching_test::awaiting_program;
pub(crate) use evaluating_test::overrun;

#[test]
fn debug_state_starts_idle_and_reports_attached_status_correctly() {
    let state = DebugState::default();
    assert_eq!(state.status(), DebugStatus::Idle);
    assert!(state.can_start());
}

#[test]
fn stop_from_idle_is_a_harmless_no_op() {
    let mut state = DebugState::default();
    state.stop();
    assert_eq!(state.status(), DebugStatus::Idle);
}

#[test]
fn step_and_continue_from_idle_are_harmless_no_ops() {
    let mut state = DebugState::default();
    state.continue_();
    state.step_over();
    state.step_into();
    state.step_out();
    assert_eq!(state.status(), DebugStatus::Idle);
    assert!(!state.is_paused());
    assert_eq!(state.paused_location(), None);
}

fn on_disk(path: &Path, line: usize) -> SourceLocation {
    SourceLocation { path: path.to_path_buf(), virtual_uri: None, line }
}

fn plain<const N: usize>(lines: [usize; N]) -> Breakpoints {
    lines.into_iter().map(|line| (line, Breakpoint::default())).collect()
}

/// Members after a dot, nothing in a string, else what a frame knows.
fn completions(text: &str) -> Value {
    let targets: &[[&str; 3]] = match text {
        text if text.contains('"') => &[],
        text if text.contains('.') => &[["trim() : String", "trim()", "2"], ["charAt(int index) : char", "charAt()", "2"], ["hash : int", "hash", "1"]],
        _ => &[["Items - com.example", "com.example.Items", "3"], ["items : List", "items", "1"], ["isOpen() : boolean", "isOpen()", "2"]],
    };
    targets.iter().map(|[label, text, sort]| json!({ "label": label, "text": text, "type": "field", "sortText": sort })).collect()
}

const ELEMENTS: u64 = 5;
const FIELDS: u64 = 6;
const SCOPES: u64 = 100;
/// Plus the scope's own reference: no two variables of a pause share one.
const LAZY: u64 = 1_000;

/// An adapter that accepts every request, sending what it was asked, one
/// session after another. The program stops as soon as it is set up, in the
/// first of `frames`, and ends when continued; with none, it ends at once.
/// Frame `n` has two variables: `in_frame_n`, an array of 250 elements, and
/// `lazy`, whose value has to be asked for. An expression comes to itself and
/// the frame it was evaluated in, `bad` to an error, and after `endless()`
/// nothing is answered any more. `completions` may come next. A step over a
/// line ends 100 lines further up. It stops for an exception where the first of
/// `frames` is `thrown`. The program ends once it is continued, except where
/// that frame `runs_on`.
fn agreeable_adapter(frames: Value) -> (u16, Receiver<(String, Value)>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut writer = stream.try_clone().unwrap();
            let mut reader = std::io::BufReader::new(stream);
            let mut is_stuck = false;
            let mut frames = frames.clone();
            let mut send = |message: Value| crate::lsp_client::write_message(&mut writer, &message).is_ok();
            while let Ok(Some(request)) = crate::lsp_client::read_message(&mut reader) {
                let command = request["command"].as_str().unwrap().to_string();
                // Before the answer, after which a test may look at once.
                let _ = tx.send((command.clone(), request["arguments"].clone()));
                let number = |key: &str| request["arguments"][key].as_u64().unwrap_or(0);
                let variables: Vec<Value> = match number("variablesReference") {
                    0 => Vec::new(),
                    ELEMENTS => (number("start")..number("start") + number("count"))
                        .map(|i| json!({ "name": i.to_string(), "value": format!("element {i}"), "variablesReference": 0 }))
                        .collect(),
                    lazy if lazy >= LAZY => vec![json!({ "name": "", "value": "Foo@1 \"a foo\"", "variablesReference": FIELDS })],
                    FIELDS => vec![json!({ "name": "field", "value": "1", "variablesReference": 0 })],
                    scope => vec![
                        json!({ "name": format!("in_frame_{}", scope - SCOPES), "value": "int[250]", "type": "int[]", "variablesReference": ELEMENTS, "indexedVariables": 250 }),
                        json!({ "name": "lazy", "value": "Foo@1", "variablesReference": LAZY + scope, "presentationHint": { "lazy": true } }),
                    ],
                };
                let scope = json!({ "name": "Local", "variablesReference": SCOPES + number("frameId") });
                let expression = request["arguments"]["expression"].as_str().unwrap_or_default();
                is_stuck |= expression == "endless()";
                if is_stuck {
                    continue;
                }
                let body = json!({ "supportsCompletionsRequest": true, "supportsExceptionInfoRequest": true,
                    "exceptionId": "a.Lost", "description": "\"a.Lost: no order\"", "targets": completions(request["arguments"]["text"].as_str().unwrap_or_default()),
                    "stackFrames": frames, "scopes": [scope], "variables": variables,
                    "result": format!("{expression} in {}", number("frameId")), "type": "int[]", "variablesReference": ELEMENTS, "indexedVariables": 250 });
                send(json!({ "seq": 1, "type": "response", "request_seq": request["seq"], "success": expression != "bad",
                    "message": "no such variable", "command": command, "body": body }));
                match command.as_str() {
                    "attach" => send(json!({ "seq": 2, "type": "event", "event": "initialized" })),
                    "configurationDone" if frames != json!([]) => {
                        let reason = if frames[0]["thrown"] == true { "exception" } else { "breakpoint" };
                        send(json!({ "seq": 3, "type": "event", "event": "stopped", "body": { "threadId": 7, "reason": reason } }))
                    }
                    "next" => {
                        for frame in frames.as_array_mut().unwrap() {
                            frame["line"] = json!(frame["line"].as_u64().unwrap().saturating_sub(100));
                        }
                        send(json!({ "seq": 3, "type": "event", "event": "stopped", "body": { "threadId": 7, "reason": "step" } }))
                    }
                    "continue" if frames[0]["runs_on"] == true => true,
                    "configurationDone" | "continue" => send(json!({ "seq": 3, "type": "event", "event": "terminated" })),
                    _ => true,
                };
            }
        }
    });
    (port, rx)
}

pub(crate) fn poll_until(state: &mut DebugState, what: &str, done: impl Fn(&DebugState) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done(state) {
        state.poll(test_support::languages(), std::iter::empty());
        assert!(std::time::Instant::now() < deadline, "{what} never came: {:?}", state.status());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub(crate) fn paused_in(frames: Value) -> (DebugState, std::net::TcpStream) {
    let (state, program, _) = paused_and_asked(frames);
    (state, program)
}

/// `paused_in`, and what the adapter is asked.
fn paused_and_asked(frames: Value) -> (DebugState, std::net::TcpStream, Receiver<(String, Value)>) {
    let (port, asked) = agreeable_adapter(frames);
    let mut state = awaiting_program(port);
    let program = std::net::TcpStream::connect(("127.0.0.1", state.run.as_ref().unwrap().relay.port())).unwrap();
    poll_until(&mut state, "the pause", DebugState::is_paused);
    (state, program, asked)
}

/// The expressions evaluated since the last call, with the frame of each.
fn evaluated(asked: &Receiver<(String, Value)>) -> Vec<(String, i64)> {
    let evaluations = asked.try_iter().filter(|(command, _)| command == "evaluate");
    evaluations.map(|(_, args)| (args["expression"].as_str().unwrap().to_string(), args["frameId"].as_i64().unwrap())).collect()
}

/// Until the adapter has nothing left to answer.
fn settle(state: &mut DebugState, watches: &[String]) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        state.poll(test_support::languages(), std::iter::empty());
        state.sync_watches(watches);
        if let Phase::Attached { paused: Some(frame), var_fetch, .. } = &state.phase
            && !frame.is_asking(var_fetch)
        {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "the adapter never settled");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn value(evaluated: Option<&Evaluated>) -> Result<&str, &str> {
    let evaluated = evaluated.expect("it was evaluated").as_ref();
    evaluated.map(|variable| variable.value.as_str()).map_err(String::as_str)
}

#[test]
fn a_pause_is_handed_to_the_editor_once() {
    let file = std::env::temp_dir().join("Main.java");
    let (mut state, _program) =
        paused_in(json!([{ "id": 1, "name": "main", "line": 4, "source": { "path": file.display().to_string() } }]));

    assert_eq!(state.paused_location(), Some((file.as_path(), 3)));
    assert_eq!(state.take_new_pause(), Some(on_disk(&file, 3)));
    assert_eq!(state.take_new_pause(), None);
    assert_eq!(state.paused_location(), Some((file.as_path(), 3)), "still highlighted");
}

/// Dropping such a pause left the program stopped with every button disabled.
#[test]
fn a_pause_in_code_without_a_source_file_can_be_continued() {
    let (mut state, _program) = paused_in(json!([{ "id": 1, "name": "ArrayList.add(E)", "line": 10 }]));

    assert_eq!(state.paused_location(), None);
    assert_eq!(state.take_new_pause(), None);
    assert_eq!(state.call_stack()[0].name, "ArrayList.add(E)");
    state.continue_();
    poll_until(&mut state, "the program's end", |state| matches!(state.phase, Phase::AwaitingProgram));
}

/// The name and value of what `path` leads to in Java code, and how much had to
/// be asked for to go on; it is there afterwards.
fn look(state: &mut DebugState, path: &DebugVariablePath) -> (Option<(String, String)>, usize) {
    let mut wanted = Wanted::default();
    let found = match state.find_variable(path, Language::new("java"), &mut wanted) {
        Some(Found::Variable(variable)) => Some((variable.name, variable.value)),
        Some(Found::Loading(object)) => Some((object.map(|object| object.name).unwrap_or_default(), "loading".to_string())),
        None => None,
    };
    let loads = wanted.variables.len() + usize::from(wanted.expression.is_some());
    state.load(wanted);
    settle(state, &[]);
    (found, loads)
}

fn step(names: &[&str], written: &str) -> DebugVariableStep {
    DebugVariableStep { names: names.iter().map(|name| name.to_string()).collect(), written: written.to_string(), unless_beside: Vec::new() }
}

/// A session paused at `line` of a Kotlin file of 5 lines, known by the name of
/// its class.
fn paused_in_kotlin(line: usize) -> (tempfile::TempDir, DebugState, Receiver<(String, Value)>) {
    let (dir, doc) = test_support::temp_document("Shop.kt", "package shop\n\nclass Shop {\n    val a = 1\n}\n");
    let stand_ins = StandIns::of(vec![(doc.path.clone(), Language::new("kotlin"))]).unwrap();
    let path = stand_ins.roots()[0].join("shop/Shop");
    let (port, asked) = agreeable_adapter(json!([{ "id": 0, "name": "Shop.a()", "line": line, "source": { "name": "Shop.kt", "path": path } }]));
    let mut state = awaiting_program(port);
    state.run.as_mut().unwrap().stand_ins = stand_ins;
    let _program = std::net::TcpStream::connect(("127.0.0.1", state.run.as_ref().unwrap().relay.port())).unwrap();
    poll_until(&mut state, "the pause", |state| state.is_paused());
    (dir, state, asked)
}

#[test]
fn a_pause_in_a_file_the_adapter_does_not_read_is_shown_in_it() {
    let (dir, state, asked) = paused_in_kotlin(4);
    assert_eq!(state.paused_location(), Some((dir.path().join("Shop.kt").as_path(), 3)));
    assert_eq!(state.call_stack()[0].source_name, "Shop.kt");
    let (_, attach) = asked.try_iter().find(|(command, _)| command == "attach").unwrap();
    assert_eq!(attach["sourcePaths"].as_array().unwrap().len(), 1);
}

#[test]
fn a_step_goes_on_through_inlined_code_to_a_line_of_the_file() {
    let (dir, mut state, asked) = paused_in_kotlin(304);
    assert_eq!(state.paused_location(), None, "no line of the file");
    state.step_over();
    poll_until(&mut state, "the end of the step", DebugState::is_paused);
    assert_eq!(state.paused_location(), Some((dir.path().join("Shop.kt").as_path(), 3)));
    assert_eq!(asked.try_iter().filter(|(command, _)| command == "next").count(), 3);
}

#[test]
fn variables_in_such_a_file_have_the_names_of_its_language() {
    let group = |names: &[&str]| VariableGroup {
        name: "Local".to_string(),
        reference: 1,
        variables: parse_variables(&json!({ "variables": names.iter().map(|name| json!({ "name": name })).collect::<Vec<_>>() })),
    };
    let mut groups = vec![group(&["$i$f$map", "$this$toDto", "order"])];
    name_variables(&mut groups, Language::new("kotlin"));
    let names: Vec<&str> = groups[0].variables.iter().map(|variable| variable.name.as_str()).collect();
    assert_eq!(names, ["this@toDto", "order"]);
}

#[test]
fn where_the_adapter_does_not_read_the_language_a_variables_value_is_not_evaluated() {
    let (_dir, mut state, asked) = paused_in_kotlin(4);
    let mut value_of = |expression: &str| {
        state.evaluate(expression.to_string());
        poll_until(&mut state, "its value", |state| state.asked().is_some_and(|(_, value)| value.is_some()));
        state.asked().unwrap().1.unwrap().clone().map(|variable| (variable.name, variable.value))
    };
    let shown = |name: &str, value: &str| Ok((name.to_string(), value.to_string()));
    assert_eq!(value_of("in_frame_0"), shown("in_frame_0", "int[250]"));
    // By way of its value, which has to be asked for.
    assert_eq!(value_of("lazy"), shown("lazy", "Foo@1 \"a foo\""));
    assert_eq!(value_of("lazy?.field"), shown("lazy?.field", "1"));
    assert!(!asked.try_iter().any(|(command, _)| command == "evaluate"));
    assert_eq!(value_of("bad"), Err(fg_i18n::t().debug.only_variables.to_string()), "the adapter does not know either");

    state.sync_watches(&["lazy.field".to_string()]);
    assert_eq!(state.watched("lazy.field").unwrap().as_ref().unwrap().value, "1");
}
