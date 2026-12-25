
use fg_core::Breakpoint;

use super::*;
use fg_extension::DebugVariableStep;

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

#[test]
fn parse_stopped_thread_id_reads_a_real_stopped_event_body() {
    let body = serde_json::json!({ "reason": "breakpoint", "threadId": 7, "allThreadsStopped": true });
    assert_eq!(parse_stopped_thread_id(&body), Some(7));
}

#[test]
fn parse_stopped_thread_id_is_none_without_one() {
    assert_eq!(
        parse_stopped_thread_id(&serde_json::json!({ "reason": "breakpoint" })),
        None
    );
}

fn on_disk(path: &Path, line: usize) -> SourceLocation {
    SourceLocation { path: path.to_path_buf(), virtual_uri: None, line }
}

#[test]
fn parse_call_stack_keeps_every_frame_including_ones_without_a_file() {
    let body = serde_json::json!({
        "stackFrames": [
            { "id": 1, "name": "main", "line": 12, "column": 1, "source": { "name": "Main.java", "path": "/projects/demo-app/src/main/java/com/example/Main.java" } },
            { "id": 2, "name": "decompiled", "line": 3, "column": 1, "source": { "name": "Foo.class", "sourceReference": 42 } },
            { "id": 3, "name": "<module>", "line": 1, "column": 1, "source": { "path": "/projects/app.py", "sourceReference": 0 } },
        ],
    });
    let stack = parse_call_stack(&body, test_support::languages());
    assert_eq!(stack.len(), 3);
    assert_eq!(stack[2].source_name, "app.py", "as its file is, where the adapter does not say");
    assert_eq!(stack[0].id, 1);
    assert_eq!(stack[0].name, "main");
    assert_eq!(stack[0].source_name, "Main.java");
    assert_eq!(stack[0].location, Some(on_disk(Path::new("/projects/demo-app/src/main/java/com/example/Main.java"), 11)));
    assert_eq!(stack[1].id, 2);
    assert_eq!(stack[1].location, None);
}

#[test]
fn parse_call_stack_is_empty_for_no_frames() {
    assert!(parse_call_stack(&serde_json::json!({ "stackFrames": [] }), test_support::languages()).is_empty());
}

#[test]
fn parse_scopes_drops_expensive_and_empty_scopes() {
    let body = serde_json::json!({
        "scopes": [
            { "name": "Locals", "variablesReference": 100, "expensive": false },
            { "name": "Arguments", "variablesReference": 101, "expensive": false },
            { "name": "Static", "variablesReference": 102, "expensive": true },
            { "name": "Empty", "variablesReference": 0, "expensive": false },
        ],
    });
    assert_eq!(
        parse_scopes(&body),
        vec![("Locals".to_string(), 100), ("Arguments".to_string(), 101)]
    );
}

#[test]
fn parse_variables_reads_name_value_and_type() {
    let body = serde_json::json!({
        "variables": [
            { "name": "count", "value": "3", "type": "int", "variablesReference": 0 },
            { "name": "self", "value": "Foo@1 (id=2)", "type": "Foo", "variablesReference": 5 },
        ],
    });
    let variables = parse_variables(&body);
    assert_eq!(variables.len(), 2);
    assert_eq!(variables[0].name, "count");
    assert_eq!(variables[0].value, "3");
    assert_eq!(variables[0].kind, "int");
    assert_eq!(variables[1].name, "self");
    assert_eq!(variables[1].value, "Foo@1 (id=2)");
    assert_eq!((variables[0].reference, variables[1].reference), (0, 5));
}

#[test]
fn a_library_frame_is_where_its_fetched_source_is_saved_and_a_native_one_nowhere() {
    let uri = "jdt://contents/java.base/java.util/ArrayList.class?=x";
    let body = serde_json::json!({
        "stackFrames": [
            { "id": 1, "name": "ArrayList.add(E)", "line": 10, "source": { "name": "ArrayList.java", "path": uri } },
            { "id": 2, "name": "Object.wait0(long)", "line": -1, "presentationHint": "subtle" },
            { "id": 3, "name": "Other.f()", "line": 2, "source": { "name": "Other", "path": "unknown://contents/Other" } },
        ],
    });
    let stack = parse_call_stack(&body, test_support::languages());
    let library = stack[0].location.as_ref().unwrap();
    assert_eq!((library.virtual_uri.as_deref(), library.line), (Some(uri), 9));
    assert_eq!(library.path, crate::goto_definition::virtual_cache_path(uri, "java").unwrap());
    assert!(stack[1..].iter().all(|frame| frame.location.is_none()));
    assert_eq!(stack.len(), 3);
}

fn plain<const N: usize>(lines: [usize; N]) -> Breakpoints {
    lines.into_iter().map(|line| (line, Breakpoint::default())).collect()
}

fn conditional(line: usize, condition: &str) -> Breakpoints {
    Breakpoints::from([(line, Breakpoint::When(condition.to_string()))])
}

#[test]
fn each_kind_of_breakpoint_is_told_to_the_adapter_and_changing_one_sends_the_file_again() {
    let mut breakpoints = conditional(4, "i == 3");
    breakpoints.extend(plain([2]));
    breakpoints.insert(5, Breakpoint::OnHit(3));
    breakpoints.insert(6, Breakpoint::Log("i is {i}".to_string()));
    assert_eq!(
        set_breakpoints_args(Path::new("/a/Main.java"), &breakpoints, &|message| format!("<{message}>")),
        json!({ "source": { "path": "/a/Main.java" }, "breakpoints": [
            { "line": 3 },
            { "line": 5, "condition": "i == 3" },
            { "line": 6, "hitCondition": "3" },
            { "line": 7, "logMessage": "<i is {i}>" },
        ] })
    );

    let last_sent = HashMap::from([(PathBuf::from("/a/Main.java"), conditional(4, "i == 3"))]);
    let resent = |now: Breakpoints| breakpoints_to_resend(&last_sent, [(Path::new("/a/Main.java"), &now)].into_iter()).len();
    assert_eq!(resent(conditional(4, "i == 3")), 0);
    assert_eq!(resent(conditional(4, "i == 4")), 1);
    assert_eq!(resent(plain([4])), 1);
}

#[test]
fn a_breakpoint_with_another_hit_count_is_taken_away_before_it_is_sent_again() {
    let counted = |line, count| Breakpoints::from([(line, Breakpoint::OnHit(count))]);
    let with_plain = |mut breakpoints: Breakpoints| {
        breakpoints.extend(plain([9]));
        breakpoints
    };
    let sent = with_plain(counted(4, 2));
    assert_eq!(without_recounted(&sent, &with_plain(counted(4, 3))), Some(plain([9])));
    assert_eq!(without_recounted(&sent, &plain([4, 9])), Some(plain([9])));
    assert_eq!(without_recounted(&plain([4]), &counted(4, 3)), Some(plain([])));
    // Another line, or a change of anything else, needs nothing of the sort.
    assert_eq!(without_recounted(&sent, &with_plain(counted(5, 2))), None);
    assert_eq!(without_recounted(&plain([4]), &conditional(4, "true")), None);
}

#[test]
fn breakpoints_to_resend_includes_a_file_with_a_new_or_changed_set() {
    let mut last_sent = HashMap::new();
    last_sent.insert(PathBuf::from("/a/Main.java"), plain([3]));
    let unchanged = plain([3]);
    let changed = plain([5, 6]);
    let brand_new = plain([1]);
    let current = vec![
        (Path::new("/a/Main.java"), &unchanged),
        (Path::new("/a/Other.java"), &changed),
        (Path::new("/a/New.java"), &brand_new),
    ];
    let mut to_send = breakpoints_to_resend(&last_sent, current.into_iter());
    to_send.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        to_send,
        vec![
            (PathBuf::from("/a/New.java"), plain([1])),
            (PathBuf::from("/a/Other.java"), plain([5, 6])),
        ]
    );
}

#[test]
fn breakpoints_to_resend_excludes_a_file_that_never_had_breakpoints_and_still_doesnt() {
    let last_sent = HashMap::new();
    let empty = Breakpoints::new();
    let current = vec![(Path::new("/a/Untouched.java"), &empty)];
    assert!(breakpoints_to_resend(&last_sent, current.into_iter()).is_empty());
}

#[test]
fn breakpoints_to_resend_includes_a_file_whose_breakpoints_were_all_cleared() {
    let mut last_sent = HashMap::new();
    last_sent.insert(PathBuf::from("/a/Main.java"), plain([3]));
    let empty = Breakpoints::new();
    let current = vec![(Path::new("/a/Main.java"), &empty)];
    assert_eq!(
        breakpoints_to_resend(&last_sent, current.into_iter()),
        vec![(PathBuf::from("/a/Main.java"), Breakpoints::new())]
    );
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
/// `frames` is `thrown`.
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
                    "configurationDone" | "continue" => send(json!({ "seq": 3, "type": "event", "event": "terminated" })),
                    _ => true,
                };
            }
        }
    });
    (port, rx)
}

/// A session waiting for its program, as it is once the language server gave
/// the adapter's port.
fn awaiting_program(adapter_port: u16) -> DebugState {
    let adapter = test_support::languages().debug_adapter_of("maven").unwrap().clone();
    DebugState {
        phase: Phase::AwaitingProgram,
        run: Some(Run { relay: DebugRelay::listen().unwrap(), adapter, adapter_port: Some(adapter_port), stand_ins: StandIns::default(), making_stand_ins: None, wake: std::sync::Arc::new(|| ()), root: PathBuf::from("/p") }),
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
    run.adapter_port = None;
    let session = DapSession::connect(port, std::sync::Arc::new(|| ())).unwrap();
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
    poll_until(&mut state, &|state| matches!(&state.phase, Phase::Attaching(attaching) if attaching.program_expected_at.is_some()));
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
    let started = state.start(&mut LspState::default(), test_support::languages(), &lua, dir.path(), Vec::new(), std::sync::Arc::new(|| ()));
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

fn found(name: &str, value: &str) -> Option<(String, String)> {
    Some((name.to_string(), value.to_string()))
}

fn step(names: &[&str], written: &str) -> DebugVariableStep {
    DebugVariableStep { names: names.iter().map(|name| name.to_string()).collect(), written: written.to_string(), unless_beside: None }
}

#[test]
fn what_the_compiler_named_is_shown_by_the_name_in_the_source() {
    let (mut state, _program) = paused_in(json!([{ "id": 1, "name": "main" }]));
    settle(&mut state, &[]);
    let lazy = state.variables()[0].variables[1].clone();
    state.load_children(lazy);
    settle(&mut state, &[]);
    let path = |last: DebugVariableStep| DebugVariablePath { is_evaluated: false, steps: vec![step(&["lazy"], "Shop.this"), last] };
    look(&mut state, &path(step(&["field"], "size")));
    assert_eq!(look(&mut state, &path(step(&["other", "field"], "size"))).0, found("size", "1"), "either name will do");
    let hidden_by = |other: &str| path(DebugVariableStep { unless_beside: Some(other.to_string()), ..step(&["field"], "size") });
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
        DebugVariablePath { is_evaluated: true, steps }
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
        variables: parse_variables(&json!({ "variables": names.iter().map(|name| json!({ "name": name })).collect::<Vec<_>>() })),
    };
    let mut groups = vec![group(&["$i$f$map", "$this$toDto", "order"])];
    name_variables(&mut groups, Language::new("kotlin"));
    let names: Vec<&str> = groups[0].variables.iter().map(|variable| variable.name.as_str()).collect();
    assert_eq!(names, ["this@toDto", "order"]);
}

#[test]
fn a_session_without_its_language_server_is_not_started_and_says_what_is_missing() {
    let dir = test_support::tempdir();
    let mut state = DebugState::default();
    let maven = test_support::languages().build_tool("maven").unwrap();
    let started = state.start(&mut LspState::default(), test_support::languages(), &maven, dir.path(), Vec::new(), std::sync::Arc::new(|| ()));
    assert_eq!(started, Err(fg_i18n::t().debug.needs_server.to_string()));
    assert!(state.can_start());
}

#[test]
fn an_exceptions_traceback_is_cut_to_what_it_says() {
    let traceback = "Traceback (most recent call last):\n  File \"<string>\", line 1\nNameError: name 'nope' is not defined\n";
    assert_eq!(last_line(traceback.to_string()), "NameError: name 'nope' is not defined");
    assert_eq!(last_line("cannot find symbol".to_string()), "cannot find symbol");
    assert_eq!(last_line(String::new()), "");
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

fn names_of(asked: &Receiver<(String, Value)>) -> Vec<String> {
    asked.try_iter().map(|(command, _)| command).collect()
}

#[test]
fn a_thrown_exception_is_told_and_shown_where_the_projects_code_met_it() {
    let frame = |id: i64, path: &str| json!({ "id": id, "name": "f", "line": 4, "thrown": true, "source": { "path": path } });
    let frames = json!([frame(1, "/usr/lib/a.py"), frame(2, "/p/.venv/lib/b.py"), frame(3, "/p/src/c.py"), frame(4, "/p/d.py")]);
    let (mut state, _program, asked) = paused_and_asked(frames);
    assert_eq!(state.exception(), Some(""), "not known yet");
    settle(&mut state, &[]);

    assert_eq!(state.exception(), Some("a.Lost: no order"));
    assert_eq!(state.paused_location(), Some((Path::new("/p/src/c.py"), 3)));
    assert_eq!(state.selected_frame(), 2);
    assert_eq!(state.variables()[0].variables[0].name, "in_frame_3");
    // java-debug runs the exception's `toString()`, after which it has to look
    // at the frames anew.
    let names = names_of(&asked);
    let at = |name: &str| names.iter().position(|command| command == name).unwrap();
    assert!(at("exceptionInfo") < at("scopes"), "{names:?}");

    state.select_frame(0);
    assert_eq!(state.paused_location(), Some((Path::new("/p/src/c.py"), 3)), "it is still paused there");
}

#[test]
fn an_exception_outside_of_the_project_is_shown_where_it_was_thrown_and_a_breakpoint_tells_of_none() {
    let thrown = json!([{ "id": 1, "name": "f", "line": 4, "thrown": true, "source": { "path": "/usr/lib/a.py" } }]);
    let (state, _program) = paused_in(thrown);
    assert_eq!(state.paused_location(), Some((Path::new("/usr/lib/a.py"), 3)));

    let (state, _program) = paused_in(json!([{ "id": 1, "name": "f", "line": 4, "source": { "path": "/usr/lib/a.py" } }]));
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
