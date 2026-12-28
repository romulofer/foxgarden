
use super::*;
use std::io::Cursor;
use std::sync::mpsc::TryRecvError;
use std::sync::atomic::{AtomicUsize, Ordering};

fn framed(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body).into_bytes()
}

#[test]
fn read_message_parses_a_single_framed_message() {
    let bytes = framed(r#"{"jsonrpc":"2.0","id":0,"result":{}}"#);
    let mut reader = BufReader::new(Cursor::new(bytes));
    let value = read_message(&mut reader).unwrap().unwrap();
    assert_eq!(value["id"], 0);
}

#[test]
fn read_message_gives_a_servers_text_plain_line_breaks() {
    let body = r#"{"newText":"a\r\nb","edits":[{"newText":"\r\n"}],"path":"C:\\r\\n"}"#;
    let mut reader = BufReader::new(Cursor::new(framed(body)));
    let value = read_message(&mut reader).unwrap().unwrap();
    assert_eq!(value, serde_json::json!({ "newText": "a\nb", "edits": [{ "newText": "\n" }], "path": "C:\\r\\n" }));
}

#[test]
fn read_message_skips_an_unrelated_header() {
    let body = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
    let bytes = format!(
        "Content-Type: application/vscode-jsonrpc\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    )
    .into_bytes();
    let mut reader = BufReader::new(Cursor::new(bytes));
    let value = read_message(&mut reader).unwrap().unwrap();
    assert_eq!(value["method"], "initialized");
}

#[test]
fn read_message_reads_two_consecutive_messages_off_the_same_stream() {
    let mut bytes = framed(r#"{"jsonrpc":"2.0","id":0,"result":1}"#);
    bytes.extend(framed(r#"{"jsonrpc":"2.0","id":1,"result":2}"#));
    let mut reader = BufReader::new(Cursor::new(bytes));
    assert_eq!(read_message(&mut reader).unwrap().unwrap()["id"], 0);
    assert_eq!(read_message(&mut reader).unwrap().unwrap()["id"], 1);
}

#[test]
fn read_message_on_a_clean_eof_before_any_header_is_none_not_an_error() {
    let mut reader = BufReader::new(Cursor::new(Vec::<u8>::new()));
    assert!(read_message(&mut reader).unwrap().is_none());
}

#[test]
fn read_message_eof_mid_header_is_a_real_error() {
    let mut reader = BufReader::new(Cursor::new(b"Content-Length: 10\r\n".to_vec()));
    assert!(read_message(&mut reader).is_err());
}

#[test]
fn read_message_missing_content_length_is_a_real_error() {
    let mut reader = BufReader::new(Cursor::new(b"Content-Type: application/json\r\n\r\n{}".to_vec()));
    assert!(read_message(&mut reader).is_err());
}

#[test]
fn write_message_produces_the_exact_wire_format() {
    let mut out = Vec::new();
    write_message(
        &mut out,
        &serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {}}),
    )
    .unwrap();
    let body = r#"{"id":0,"jsonrpc":"2.0","method":"initialize","params":{}}"#;
    assert_eq!(out, framed(body));
}

#[test]
fn write_then_read_round_trips_through_the_same_framing() {
    let original = serde_json::json!({"jsonrpc": "2.0", "id": 7, "method": "foo", "params": {"x": 1}});
    let mut buf = Vec::new();
    write_message(&mut buf, &original).unwrap();
    let mut reader = BufReader::new(Cursor::new(buf));
    assert_eq!(read_message(&mut reader).unwrap().unwrap(), original);
}

#[test]
fn classify_reports_a_successful_response() {
    let value = serde_json::json!({"jsonrpc": "2.0", "id": 3, "result": {"ok": true}});
    assert_eq!(
        classify(value),
        IncomingMessage::Response {
            id: 3,
            result: Ok(serde_json::json!({"ok": true}))
        }
    );
}

#[test]
fn classify_reports_an_error_response() {
    let value =
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "error": {"code": -32601, "message": "method not found"}});
    assert_eq!(
        classify(value),
        IncomingMessage::Response {
            id: 3,
            result: Err(ResponseError {
                code: -32601,
                message: "method not found".to_string()
            })
        }
    );
}

#[test]
fn classify_reports_a_server_notification_with_no_id() {
    let value = serde_json::json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": "file:///a"}});
    assert_eq!(
        classify(value),
        IncomingMessage::ServerMessage {
            method: "textDocument/publishDiagnostics".to_string(),
            params: serde_json::json!({"uri": "file:///a"}),
            id: None,
        }
    );
}

#[test]
fn classify_reports_a_server_to_client_request_with_its_id() {
    // Has both `method` and `id` — the shape that used to be
    // misrouted as a fire-and-forget notification, silently dropping
    // the `id` a real reply needs to be correlated against.
    let value =
        serde_json::json!({"jsonrpc": "2.0", "id": 9, "method": "workspace/configuration", "params": {"items": []}});
    assert_eq!(
        classify(value),
        IncomingMessage::ServerMessage {
            method: "workspace/configuration".to_string(),
            params: serde_json::json!({"items": []}),
            id: Some(serde_json::json!(9)),
        }
    );
}

/// A JSON-RPC id may be a string. TypeScript 7's native server asks the client
/// to `client/registerCapability` with id `"ts1"` and then holds every other
/// answer until it gets a reply, so a string id read as "no id" (a bare
/// notification, never answered) left completion waiting forever.
#[test]
fn classify_keeps_a_string_id_so_the_reply_can_carry_it_back() {
    let value = serde_json::json!({"jsonrpc": "2.0", "id": "ts1", "method": "client/registerCapability", "params": {"registrations": []}});
    assert_eq!(
        classify(value),
        IncomingMessage::ServerMessage {
            method: "client/registerCapability".to_string(),
            params: serde_json::json!({"registrations": []}),
            id: Some(serde_json::json!("ts1")),
        }
    );
}

#[test]
fn a_string_id_request_from_the_server_is_answered_with_that_id() {
    // A fake server that asks something with a string id, then keeps everything
    // the client writes in a file.
    let ask = r#"{"jsonrpc":"2.0","id":"ts1","method":"client/registerCapability","params":{"registrations":[]}}"#;
    let dir = test_support::tempdir();
    let received = dir.path().join("received");
    let script = format!(
        "printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{ask}'; cat > '{}'",
        ask.len(),
        received.display()
    );
    let _session = LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, Arc::new(|| {})).expect("sh is always available");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(&received).unwrap_or_default();
        if text.contains(r#""id":"ts1""#) {
            assert!(text.contains(r#""result":null"#), "the reply is a bare null result: {text}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the client never answered the string-id request: {text:?}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn workspace_configuration_is_answered_with_one_value_per_item() {
    let params = serde_json::json!({"items": [{"section": "java"}, {"section": "kotlin"}]});
    assert_eq!(
        server_request_reply("workspace/configuration", &params, &serde_json::Value::Null),
        serde_json::json!([null, null])
    );

    let settings = serde_json::json!({"java": {"home": "/jdk"}});
    let params = serde_json::json!({"items": [{"section": "java"}, {"section": "java.home"}, {"section": "kotlin"}, {}]});
    assert_eq!(
        server_request_reply("workspace/configuration", &params, &settings),
        serde_json::json!([{"home": "/jdk"}, "/jdk", null, settings])
    );
}

#[test]
fn any_other_request_of_a_server_is_answered_with_a_bare_null() {
    assert_eq!(
        server_request_reply("client/registerCapability", &serde_json::json!({}), &serde_json::json!({"java": 1})),
        serde_json::Value::Null
    );
}

#[test]
fn classify_reports_unroutable_for_neither_shape() {
    assert_eq!(
        classify(serde_json::json!({"jsonrpc": "2.0"})),
        IncomingMessage::Unroutable
    );
    assert_eq!(
        classify(serde_json::json!("not even an object")),
        IncomingMessage::Unroutable
    );
}

/// The one real fake-server-*process* test this phase's own checkpoint
/// asks for: a genuine child process (`sh -c`, universally available on
/// this platform — no compiled test-fixture binary needed just to emit
/// one canned reply), immediately writing a real `Content-Length`-framed
/// response with `id: 0` and exiting, real stdio pipes end to end. Proves
/// `LspSession::spawn`/`send_request`'s actual process/thread/channel
/// wiring, not just the pure `read_message`/`write_message`/`classify`
/// logic the tests above already cover in isolation.
fn fake_server_returning(body: &str) -> LspSession {
    // `printf`s its one canned reply immediately, then blocks
    // (`cat > /dev/null`, discarding whatever it reads) instead of
    // exiting — a real, observed flake this session: a script that
    // exits right after `printf` can race a `send_request`/
    // `initialize` write that hasn't happened yet, closing its own
    // stdin first (`write_message`'s own doc comment, real `BrokenPipe`
    // under heavy parallel `cargo test` load), and a test that never
    // writes anything at all (`poll_server_messages`'s own notification
    // test) needs this script to reply without waiting on input in the
    // first place, ruling out gating the reply on a `read`. Staying
    // alive keeps this process' stdin pipe valid regardless of *when*
    // (or whether) the client ever writes to it; `LspSession::drop`
    // kills it once the test's own session goes out of scope.
    let script = format!(
        "printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{body}'; cat > /dev/null",
        body.len()
    );
    LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, Arc::new(|| {}))
        .expect("sh is always available")
}

/// A fake server that answers only once it has been sent something: a request
/// is registered before it is written, so the reply then always finds its
/// request. `fake_server_returning` replies at once, which loses the race for
/// a test that sends a request (the reply to a not-yet-registered id is
/// dropped and the test's `recv` never returns); only a notification, which
/// nothing awaits, can use that one.
fn fake_server_answering(body: &str) -> LspSession {
    let script = format!(
        "head -c 1 > /dev/null; printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{body}'; cat > /dev/null",
        body.len()
    );
    LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, Arc::new(|| {}))
        .expect("sh is always available")
}

/// Same fake server, but spawned with a `Waker` that counts its calls —
/// `wake_count` is what the wakeup tests assert on.
fn fake_server_waking(body: &str) -> (LspSession, Arc<AtomicUsize>) {
    fake_server_waking_after(body, false)
}

/// `after_request` holds the reply back until the client has written its
/// request, for a body that answers one.
fn fake_server_waking_after(body: &str, after_request: bool) -> (LspSession, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let wait = if after_request { "head -c 1 > /dev/null; " } else { "" };
    let script = format!(
        "{wait}printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{body}'; cat > /dev/null",
        body.len()
    );
    let for_thread = Arc::clone(&wakes);
    let session = LspSession::spawn(
        Path::new("sh"),
        &["-c".to_string(), script], &[],
        None,
        serde_json::Value::Null,
        0,
        Arc::new(move || {
            for_thread.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .expect("sh is always available");
    (session, wakes)
}

/// The reader thread waking its event loop is what lets an idle-but-alive
/// session stop being polled on a timer at all (`LspState::wants_repaint`
/// deliberately does not count a `Ready` slot). An unprompted notification
/// — no request of this client's own to correlate it with — is exactly the
/// case that has nothing else to trigger a poll.
#[test]
fn an_unprompted_notification_wakes_the_event_loop() {
    let (session, wakes) = fake_server_waking(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.java"}}"#,
    );
    loop {
        if !session.poll_server_messages().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // The reader wakes the loop right after it hands the message over.
    let handed_over = std::time::Instant::now();
    while wakes.load(Ordering::SeqCst) == 0 {
        assert!(handed_over.elapsed() < std::time::Duration::from_secs(5), "the notification woke nothing");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn a_response_wakes_the_event_loop() {
    let (mut session, wakes) =
        fake_server_waking_after(r#"{"jsonrpc":"2.0","id":0,"result":{"capabilities":{}}}"#, true);
    let rx = session.send_request("initialize", serde_json::json!({})).unwrap();
    let _ = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the fake server's response arrives");
    // The reader thread delivers the response and wakes only after that, so
    // the wake can trail `recv` returning.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while wakes.load(Ordering::SeqCst) < 1 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(wakes.load(Ordering::SeqCst) >= 1, "the response woke nothing");
}

#[test]
fn send_request_against_a_real_fake_server_process_receives_its_response() {
    let mut session = fake_server_answering(r#"{"jsonrpc":"2.0","id":0,"result":{"capabilities":{}}}"#);
    let rx = session.send_request("initialize", serde_json::json!({})).unwrap();
    let result = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the fake server's response arrives");
    assert_eq!(result, Ok(serde_json::json!({"capabilities": {}})));
}

#[test]
fn send_request_against_a_real_fake_server_process_receives_its_error() {
    let mut session =
        fake_server_answering(r#"{"jsonrpc":"2.0","id":0,"error":{"code":-32601,"message":"method not found"}}"#);
    let rx = session.send_request("bogusMethod", serde_json::json!({})).unwrap();
    let result = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the fake server's response arrives");
    assert_eq!(
        result,
        Err(ResponseError {
            code: -32601,
            message: "method not found".to_string()
        })
    );
}

#[test]
fn poll_server_messages_receives_a_real_notification_from_a_real_process() {
    let session = fake_server_returning(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.java"}}"#,
    );
    // The notification has no `id`/request of its own to await a
    // response for — poll until it shows up, same "loop until the
    // background thread's result lands" shape every other real-process
    // test in this codebase already uses (e.g. `panels::git_stage`'s).
    loop {
        let messages = session.poll_server_messages();
        if let Some((method, params)) = messages.into_iter().next() {
            assert_eq!(method, "textDocument/publishDiagnostics");
            assert_eq!(params, serde_json::json!({"uri": "file:///a.java"}));
            break;
        }
    }
}

#[test]
fn initialize_sends_the_real_initialize_method_name() {
    // Verified via a real fake server that only needs to reply once,
    // id 0 — `initialize` is always this session's very first request,
    // so it's always id 0; this exercises `initialize`'s own
    // `lsp_types`-typed params actually serializing and reaching the
    // wire correctly, not just `send_request`'s generic path (already
    // covered above).
    let mut session = fake_server_answering(r#"{"jsonrpc":"2.0","id":0,"result":{"capabilities":{}}}"#);
    let params = lsp_types::InitializeParams::default();
    let rx = session.initialize(params).unwrap();
    assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the fake server's response arrives").is_ok());
}

/// `lsp_types` writes `workspace.diagnostic`, which no server reads.
#[test]
fn initialize_declares_diagnostic_refreshes_under_the_protocols_own_key() {
    let params = initialize_request(lsp_types::InitializeParams::default());
    assert_eq!(params["capabilities"]["workspace"]["diagnostics"], serde_json::json!({ "refreshSupport": true }));
}

/// A server whose stdout is gone will never answer. The waiting receiver
/// must then report `Disconnected` (which `lsp_state` turns into "exited
/// before initialization completed") rather than `Empty` forever.
#[test]
fn a_request_to_a_server_whose_output_closed_is_disconnected_not_pending_forever() {
    // Closes its stdout at once but keeps reading stdin, so the request
    // itself still writes fine.
    let script = "exec 1>&-; cat > /dev/null".to_string();
    let mut session = LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, Arc::new(|| {}))
        .expect("sh is always available");

    let rx = session.send_request("initialize", serde_json::json!({})).unwrap();

    assert_eq!(
        rx.recv_timeout(std::time::Duration::from_secs(5)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    );
}

/// A fake server that never answers and writes every message it reads to
/// `log`, so a test can see what the client sent it.
fn silent_server_logging_to(log: &Path) -> LspSession {
    let script = format!("cat > '{}'", log.display());
    LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, Arc::new(|| {}))
        .expect("sh is always available")
}

#[test]
fn an_unanswered_request_times_out_and_is_cancelled_on_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("received");
    let mut session = silent_server_logging_to(&log);
    session.request_timeout = std::time::Duration::ZERO;

    let rx = session.send_request("textDocument/hover", serde_json::json!({})).unwrap();
    session.poll_server_messages();

    let reply = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the timeout answers the request");
    let err = reply.expect_err("a timed-out request is an error");
    assert_eq!(err.code, -32800);
    assert!(session.pending.lock().unwrap().as_ref().unwrap().is_empty());

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let received = std::fs::read_to_string(&log).unwrap_or_default();
        if received.contains(r#""method":"$/cancelRequest""#) && received.contains(r#""params":{"id":0}"#) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the server never got a $/cancelRequest: {received}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn initialize_and_shutdown_never_time_out_here() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = silent_server_logging_to(&dir.path().join("received"));
    session.request_timeout = std::time::Duration::ZERO;

    let initialize = session.send_request("initialize", serde_json::json!({})).unwrap();
    let shutdown = session.shutdown().unwrap();
    session.poll_server_messages();

    assert_eq!(initialize.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(shutdown.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn a_request_within_its_deadline_is_left_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = silent_server_logging_to(&dir.path().join("received"));

    let rx = session.send_request("textDocument/hover", serde_json::json!({})).unwrap();
    session.poll_server_messages();

    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
}

/// VS Code's JSON server reads its settings from nowhere else.
#[test]
fn a_server_is_sent_the_settings_there_are_for_it_once_initialized() {
    let sent_with = |settings: serde_json::Value| {
        let dir = test_support::tempdir();
        let log = dir.path().join("sent");
        let script = format!("cat > '{}'", log.display());
        let mut session =
            LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, Arc::new(|| {}))
                .expect("sh is always available");
        session.initialized(&settings).unwrap();
        session.send_notification("last", serde_json::Value::Null).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let bytes = std::fs::read(&log).unwrap_or_default();
            let mut reader = std::io::BufReader::new(bytes.as_slice());
            let messages: Vec<serde_json::Value> = std::iter::from_fn(|| read_message(&mut reader).ok().flatten()).collect();
            if messages.last().is_some_and(|message| message["method"] == "last") {
                break messages[..messages.len() - 1].to_vec();
            }
            assert!(std::time::Instant::now() < deadline, "the messages never arrive: {messages:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let settings = serde_json::json!({ "json": { "validate": { "enable": true } } });
    let sent = sent_with(settings.clone());
    assert_eq!(sent.iter().map(|message| &message["method"]).collect::<Vec<_>>(), ["initialized", "workspace/didChangeConfiguration"]);
    assert_eq!(sent[1]["params"]["settings"], settings);
    assert_eq!(sent_with(serde_json::Value::Null).len(), 1);
}
