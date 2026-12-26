//! Programs an adapter is attached to.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use serde_json::Value;

use super::{agreeable_adapter, plain};
use crate::dap_client::DapSession;
use crate::debug_relay::DebugRelay;
use crate::debug_stand_ins::StandIns;
use crate::debug_state::*;
use crate::lsp_state::LspState;

/// An adapter that listens on `port` and asks for no greeting.
pub(crate) fn at(port: u16) -> DebugAdapterAddress {
    DebugAdapterAddress { port, greeting: String::new() }
}

fn to_debug<'a>(tool: &'a BuildToolHandle, root: &'a Path) -> ToDebug<'a> {
    ToDebug { tool, root, files: Vec::new(), file: None, launcher: None, wake: std::sync::Arc::new(|| ()) }
}

/// A session waiting for its program, as it is once the language server gave
/// the adapter's port.
pub(super) fn awaiting_program(adapter_port: u16) -> DebugState {
    let adapter = test_support::languages().debug_adapter_of("maven").unwrap().clone();
    DebugState {
        phase: Phase::AwaitingProgram,
        run: Some(Run { relay: DebugRelay::listen().unwrap(), adapter, server: None, adapter_answered: true, adapter_waits_at: None, file: None, project: None, adapter_address: Some((at(adapter_port), Instant::now())), stand_ins: StandIns::default(), making_stand_ins: None, wake: std::sync::Arc::new(|| ()), root: test_support::absolute("/p").into() }),
        ..DebugState::default()
    }
}

#[test]
fn each_program_that_arrives_is_attached_to_with_the_breakpoints_of_that_moment() {
    let (port, asked) = agreeable_adapter(json!([]));
    let mut state = awaiting_program(port);
    let (_dir, mut doc) = test_support::temp_document("A.java", "class A {\n}\n");
    let relay_port = state.run.as_ref().unwrap().relay.port();

    state.poll(test_support::languages(), [(doc.path.as_path(), &doc.breakpoints)].into_iter());
    assert!(matches!(state.status(), DebugStatus::Starting(_)), "nothing to attach to yet");

    for line in [0, 1] {
        doc.breakpoints = plain([line]);
        let _program = std::net::TcpStream::connect(("127.0.0.1", relay_port)).unwrap();
        let mut commands = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while commands.last().is_none_or(|(command, _)| command != "configurationDone") {
            state.poll(test_support::languages(), [(doc.path.as_path(), &doc.breakpoints)].into_iter());
            assert!(state.is_running(), "{:?}", state.status());
            commands.extend(asked.try_iter());
            assert!(std::time::Instant::now() < deadline, "stuck after {commands:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let names: Vec<&str> = commands.iter().map(|(command, _)| command.as_str()).collect();
        assert_eq!(names, ["initialize", "attach", "setBreakpoints", "configurationDone"]);
        assert_eq!(commands[2].1["breakpoints"], json!([{ "line": line + 1 }]));
        // For the next one: an address is good for one program.
        let run = state.run.as_mut().unwrap();
        assert!(run.adapter_address.replace((at(port), Instant::now())).is_none());
        while !matches!(state.phase, Phase::AwaitingProgram) {
            state.poll(test_support::languages(), [(doc.path.as_path(), &doc.breakpoints)].into_iter());
            assert!(std::time::Instant::now() < deadline, "the program's end was missed");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    state.finish();
    assert_eq!(state.status(), DebugStatus::Idle);
    assert!(state.run.is_none(), "nothing listens for a program once the run is over");
}

/// The address holds a secret, sent before anything else on each connection.
#[test]
fn an_adapter_is_greeted_before_the_first_message() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = DebugAdapterAddress { port: listener.local_addr().unwrap().port(), greeting: "Auth: x\r\n\r\n".to_string() };
    let mut session = DapSession::connect(&address, std::sync::Arc::new(|| ())).unwrap();
    session.send_request("initialize", json!({})).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    let mut greeting = [0; 11];
    std::io::Read::read_exact(&mut stream, &mut greeting).unwrap();
    assert_eq!(&greeting, b"Auth: x\r\n\r\n");
    let message = crate::lsp_client::read_message(&mut std::io::BufReader::new(stream)).unwrap().unwrap();
    assert_eq!(message["command"], "initialize");
}

/// The answer to an adapter's start command leads to the next step, or to an
/// error that does not repeat it.
#[test]
fn the_answer_of_the_language_server_says_where_the_adapter_listens() {
    let answered = |answer: Value| {
        let mut state = awaiting_program(1);
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok(answer)).unwrap();
        state.phase = Phase::RequestingPort { rx, command: "start".to_string(), program: None };
        state.run.as_mut().unwrap().adapter_address = None;
        state.poll(test_support::languages(), std::iter::empty());
        (state.run.take().and_then(|run| run.adapter_address).map(|(address, _)| address), state)
    };
    let (address, _state) = answered(json!({ "host": "127.0.0.1", "port": 5, "authToken": "t" }));
    assert_eq!(address, Some(DebugAdapterAddress { port: 5, greeting: "JavaDebug-Auth: t\r\n\r\n".to_string() }));
    assert_eq!(answered(json!(5)).0, Some(at(5)));
    let (address, state) = answered(json!({ "authToken": "secret" }));
    assert_eq!(address, None);
    assert!(matches!(&state.phase, Phase::Failed(error) if !error.contains("secret")));
}

/// A build that takes longer than java-debug listens for: the program is not
/// attached to where nobody may listen any more, but at an address of its own.
#[test]
fn a_program_that_comes_late_is_given_an_address_of_its_own() {
    let mut state = awaiting_program(1);
    let run = state.run.as_mut().unwrap();
    run.adapter_address = Some((at(1), Instant::now() - ADDRESS_LIFETIME));
    let _program = std::net::TcpStream::connect(("127.0.0.1", run.relay.port())).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while matches!(state.phase, Phase::AwaitingProgram) {
        state.poll(test_support::languages(), std::iter::empty());
        assert!(Instant::now() < deadline);
    }
    let Phase::ProgramArrived { port: program } = state.phase else { panic!("{:?}", state.status()) };

    let (port, asked) = agreeable_adapter(json!([]));
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok(json!(port))).unwrap();
    state.phase = Phase::RequestingPort { rx, command: "start".to_string(), program: Some(program) };
    let mut commands = Vec::new();
    while commands.last().is_none_or(|command| command != "attach") {
        state.poll(test_support::languages(), std::iter::empty());
        commands.extend(asked.try_iter().map(|(command, _)| command));
        assert!(state.is_running() && Instant::now() < deadline, "{:?}", state.status());
    }
}

/// An adapter as debugpy's is: it says where it waits for the program, and
/// answers `attach` only once told that all is set up. Gives the state of a
/// session with it, and what it is asked.
fn attached_to_a_waiting_adapter() -> (DebugState, Receiver<(String, Value)>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let programs = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = std::io::BufReader::new(stream);
        let mut send = |message: Value| crate::lsp_client::write_message(&mut writer, &message).unwrap();
        let mut program = None;
        let mut attach = Value::Null;
        while let Ok(Some(request)) = crate::lsp_client::read_message(&mut reader) {
            let command = request["command"].as_str().unwrap().to_string();
            let _ = tx.send((command.clone(), request["arguments"].clone()));
            let answer = |request: &Value| json!({ "type": "response", "request_seq": request["seq"], "success": true, "body": {} });
            if command == "attach" {
                attach = request;
                let port = programs.local_addr().unwrap().port();
                send(json!({ "type": "event", "event": "debugpyWaitingForServer", "body": { "host": "127.0.0.1", "port": port } }));
                program = Some(programs.accept().unwrap());
                send(json!({ "type": "event", "event": "initialized" }));
                continue;
            }
            send(answer(&request));
            if command == "configurationDone" {
                send(answer(&attach));
                program = None;
                send(json!({ "type": "event", "event": "terminated" }));
            }
        }
        drop(program);
    });
    let mut state = awaiting_program(0);
    let run = state.run.as_mut().unwrap();
    run.adapter = test_support::languages().debug_adapter_of("python").unwrap().clone();
    run.adapter_address = None;
    let session = DapSession::connect(&at(port), std::sync::Arc::new(|| ())).unwrap();
    state.phase = initialize(session, &run.adapter, json!({})).unwrap();
    (state, rx)
}

#[test]
fn an_adapter_that_waits_for_the_program_is_told_the_breakpoints_of_its_language_once_that_is_there() {
    let (mut state, asked) = attached_to_a_waiting_adapter();
    let relay_port = state.run.as_ref().unwrap().relay.port();
    let breakpoints = [(PathBuf::from("/p/A.java"), plain([1])), (PathBuf::from("/p/app.py"), plain([2])), (PathBuf::from("/p/b.py"), plain([]))];
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let poll_until = |state: &mut DebugState, done: &dyn Fn(&DebugState) -> bool| {
        while !done(state) {
            state.poll(test_support::languages(), breakpoints.iter().map(|(path, lines)| (path.as_path(), lines)));
            assert!(state.is_running() && std::time::Instant::now() < deadline, "{:?}", state.status());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    poll_until(&mut state, &|state| state.run.as_ref().is_some_and(|run| run.adapter_waits_at.is_some()));
    assert!(!asked.try_iter().any(|(command, _)| command == "setBreakpoints"), "the program is not there yet");

    let mut program = std::net::TcpStream::connect(("127.0.0.1", relay_port)).unwrap();
    poll_until(&mut state, &|state| matches!(state.phase, Phase::AwaitingProgram));
    let told: Vec<(String, Value)> = asked.try_iter().collect();
    assert_eq!(told.iter().map(|(command, _)| command.as_str()).collect::<Vec<_>>(), ["setBreakpoints", "configurationDone"]);
    assert_eq!(told[0].1["source"]["path"], "/p/app.py");
    // Joined to the adapter, which let go of it.
    assert_eq!(std::io::Read::read(&mut program, &mut [0]).unwrap(), 0);

    state.poll(test_support::languages(), std::iter::empty());
    assert!(state.is_running(), "until the run is over");
    state.finish();
    assert_eq!(state.status(), DebugStatus::Idle);
}

#[cfg(unix)]
#[test]
fn an_adapter_whose_process_ends_at_once_is_said_to_be_missing_even_when_the_run_ends_first() {
    let mut state = awaiting_program(0);
    let run = state.run.as_mut().unwrap();
    run.adapter = test_support::languages().debug_adapter_of("python").unwrap().clone();
    let mut command = std::process::Command::new("sh");
    command.args(["-c", "echo 'No module named debugpy' >&2; exit 1"]);
    let session = DapSession::spawn(command, std::sync::Arc::new(|| ())).unwrap();
    state.phase = initialize(session, &run.adapter, json!({})).unwrap();
    state.finish();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.is_running() {
        state.poll(test_support::languages(), std::iter::empty());
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let message = state.take_failure().unwrap();
    assert_eq!(message, fg_i18n::msg::debug_adapter_not_started("pip install debugpy", "No module named debugpy"));
}

#[test]
fn a_tool_whose_extension_has_no_debugger_starts_no_session() {
    let dir = test_support::tempdir();
    let mut state = DebugState::default();
    let lua = test_support::languages().build_tool("lua").unwrap();
    let started = state.start(&mut LspState::default(), test_support::languages(), to_debug(&lua, dir.path()));
    assert_eq!(started, Err("Lua cannot debug this".to_string()));
    assert!(state.can_start());
}

#[test]
fn an_adapter_that_cannot_be_reached_fails_the_session_once() {
    // Nobody can listen on port 0; one just given back could be another test's
    // by now.
    let mut state = awaiting_program(0);
    let _program = std::net::TcpStream::connect(("127.0.0.1", state.run.as_ref().unwrap().relay.port())).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.is_running() {
        state.poll(test_support::languages(), std::iter::empty());
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    assert!(state.take_failure().is_some_and(|message| message.contains("failed to connect")));
    assert_eq!(state.take_failure(), None);
    assert!(state.can_start());
}

#[test]
fn a_session_without_its_language_server_is_not_started_and_says_what_is_missing() {
    let dir = test_support::tempdir();
    let mut state = DebugState::default();
    let maven = test_support::languages().build_tool("maven").unwrap();
    let started = state.start(&mut LspState::default(), test_support::languages(), to_debug(&maven, dir.path()));
    assert_eq!(started, Err(fg_i18n::t().debug.needs_server.to_string()));
    assert!(state.can_start());
}
