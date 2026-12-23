
use fg_core::Breakpoint;

use super::*;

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

#[test]
fn parse_call_stack_keeps_every_frame_including_ones_without_a_file() {
    let body = serde_json::json!({
        "stackFrames": [
            { "id": 1, "name": "main", "line": 12, "column": 1, "source": { "name": "Main.java", "path": "/projects/demo-app/src/main/java/com/example/Main.java" } },
            { "id": 2, "name": "decompiled", "line": 3, "column": 1, "source": { "name": "Foo.class", "sourceReference": 42 } },
        ],
    });
    let stack = parse_call_stack(&body);
    assert_eq!(stack.len(), 2);
    assert_eq!(stack[0].id, 1);
    assert_eq!(stack[0].name, "main");
    assert_eq!(
        stack[0].file,
        Some(PathBuf::from("/projects/demo-app/src/main/java/com/example/Main.java"))
    );
    assert_eq!(stack[0].line, 11);
    assert_eq!(stack[1].id, 2);
    assert_eq!(stack[1].file, None);
    assert_eq!(stack[1].line, 2);
}

#[test]
fn parse_call_stack_is_empty_for_no_frames() {
    assert!(parse_call_stack(&serde_json::json!({ "stackFrames": [] })).is_empty());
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
}

#[test]
fn library_and_native_frames_stay_in_the_stack_without_a_file() {
    let body = serde_json::json!({
        "stackFrames": [
            { "id": 1, "name": "ArrayList.add(E)", "line": 10, "source": { "name": "ArrayList.class", "path": "jdt://contents/java.base/java.util/ArrayList.class?=x" } },
            { "id": 2, "name": "Object.wait0(long)", "line": -1, "presentationHint": "subtle" },
        ],
    });
    let stack = parse_call_stack(&body);
    assert_eq!(stack.len(), 2);
    assert!(stack.iter().all(|frame| frame.file.is_none()));
    assert_eq!((stack[0].line, stack[1].line), (9, 0));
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

/// An adapter that accepts every request, sending what it was asked, one
/// session after another. The program stops as soon as it is set up, in the
/// first of `frames`, and ends when continued; with none, it ends at once.
fn agreeable_adapter(frames: Value) -> (u16, Receiver<(String, Value)>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut writer = stream.try_clone().unwrap();
            let mut reader = std::io::BufReader::new(stream);
            let mut send = |message: Value| crate::lsp_client::write_message(&mut writer, &message).is_ok();
            while let Ok(Some(request)) = crate::lsp_client::read_message(&mut reader) {
                let command = request["command"].as_str().unwrap().to_string();
                let body = json!({ "stackFrames": frames, "scopes": [] });
                send(json!({ "seq": 1, "type": "response", "request_seq": request["seq"], "success": true, "command": command, "body": body }));
                match command.as_str() {
                    "attach" => send(json!({ "seq": 2, "type": "event", "event": "initialized" })),
                    "configurationDone" if frames != json!([]) => {
                        send(json!({ "seq": 3, "type": "event", "event": "stopped", "body": { "threadId": 7 } }))
                    }
                    "configurationDone" | "continue" => send(json!({ "seq": 3, "type": "event", "event": "terminated" })),
                    _ => true,
                };
                let _ = tx.send((command, request["arguments"].clone()));
            }
        }
    });
    (port, rx)
}

/// A session waiting for its program, as it is once the language server gave
/// the adapter's port.
fn awaiting_program(adapter_port: u16) -> DebugState {
    let adapter = test_support::languages().debug_adapter().unwrap().clone();
    DebugState {
        phase: Phase::AwaitingProgram,
        run: Some(Run { relay: DebugRelay::listen().unwrap(), adapter: Some((adapter, adapter_port)) }),
        last_sent_breakpoints: HashMap::new(),
        notices: Vec::new(),
        output: Vec::new(),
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

#[test]
fn an_adapter_that_cannot_be_reached_fails_the_session_once() {
    // A port just given back: nobody listens there.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut state = awaiting_program(port);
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

fn poll_until(state: &mut DebugState, what: &str, done: impl Fn(&DebugState) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done(state) {
        state.poll(test_support::languages(), std::iter::empty());
        assert!(std::time::Instant::now() < deadline, "{what} never came: {:?}", state.status());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn paused_in(frames: Value) -> (DebugState, std::net::TcpStream) {
    let (port, _asked) = agreeable_adapter(frames);
    let mut state = awaiting_program(port);
    let program = std::net::TcpStream::connect(("127.0.0.1", state.run.as_ref().unwrap().relay.port())).unwrap();
    poll_until(&mut state, "the pause", DebugState::is_paused);
    (state, program)
}

#[test]
fn a_pause_is_handed_to_the_editor_once() {
    let file = std::env::temp_dir().join("Main.java");
    let (mut state, _program) =
        paused_in(json!([{ "id": 1, "name": "main", "line": 4, "source": { "path": file.display().to_string() } }]));

    assert_eq!(state.paused_location(), Some((file.as_path(), 3)));
    assert_eq!(state.take_new_pause(), Some((file.clone(), 3)));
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
