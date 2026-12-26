
use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn classify_reports_a_successful_response() {
    let value = serde_json::json!({
        "seq": 2, "type": "response", "request_seq": 1, "success": true, "command": "initialize", "body": {"ok": true}
    });
    assert_eq!(
        classify(value),
        IncomingMessage::Response {
            request_seq: 1,
            success: true,
            body: serde_json::json!({"ok": true}),
            message: None
        }
    );
}

#[test]
fn classify_reports_a_failed_response_with_its_message() {
    let value = serde_json::json!({
        "seq": 2, "type": "response", "request_seq": 1, "success": false, "command": "launch", "message": "main class not found"
    });
    assert_eq!(
        classify(value),
        IncomingMessage::Response {
            request_seq: 1,
            success: false,
            body: Value::Null,
            message: Some("main class not found".to_string())
        }
    );
}

#[test]
fn classify_reports_an_event_with_no_request_seq_at_all() {
    let value = serde_json::json!({"seq": 5, "type": "event", "event": "initialized"});
    assert_eq!(
        classify(value),
        IncomingMessage::Event {
            event: "initialized".to_string(),
            body: Value::Null
        }
    );
}

#[test]
fn classify_reports_an_output_event_with_its_body() {
    let value = serde_json::json!({"seq": 6, "type": "event", "event": "output", "body": {"category": "stdout", "output": "hi\n"}});
    assert_eq!(
        classify(value),
        IncomingMessage::Event {
            event: "output".to_string(),
            body: serde_json::json!({"category": "stdout", "output": "hi\n"})
        }
    );
}

#[test]
fn classify_reports_a_reverse_request() {
    let value =
        serde_json::json!({"seq": 3, "type": "request", "command": "runInTerminal", "arguments": {"cwd": "/tmp"}});
    assert_eq!(
        classify(value),
        IncomingMessage::ReverseRequest {
            seq: 3,
            command: "runInTerminal".to_string(),
            arguments: serde_json::json!({"cwd": "/tmp"})
        }
    );
}

#[test]
fn classify_reports_unroutable_for_an_unknown_type() {
    assert_eq!(
        classify(serde_json::json!({"seq": 1, "type": "bogus"})),
        IncomingMessage::Unroutable
    );
    assert_eq!(
        classify(serde_json::json!("not even an object")),
        IncomingMessage::Unroutable
    );
}

/// A genuine `TcpListener` fake adapter, mirroring `lsp_client`'s own
/// "one real fake-server-process test" discipline — proves
/// `DapSession::connect`/`send_request`'s actual socket/thread/channel
/// wiring, not just `classify`'s pure logic already covered above.
fn fake_adapter_returning(body: &str) -> (DapSession, std::thread::JoinHandle<()>) {
    fake_adapter(body, false)
}

/// Like [`fake_adapter_returning`] but replies only once the client has
/// written something. A request is registered before it is written, so the
/// reply then always finds it; replying at once loses that race (the reply to
/// a not-yet-registered `seq` is dropped and the test's `recv` never returns).
/// Only an event, which nothing awaits, can use the eager one.
fn fake_adapter_answering(body: &str) -> (DapSession, std::thread::JoinHandle<()>) {
    fake_adapter(body, true)
}

fn fake_adapter(body: &str, after_request: bool) -> (DapSession, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binding a loopback port always succeeds");
    let port = listener.local_addr().unwrap().port();
    let framed = {
        let mut buf = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        buf.extend_from_slice(body.as_bytes());
        buf
    };
    let handle = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("the client connects");
        if after_request {
            let mut first_byte = [0u8; 1];
            socket.read_exact(&mut first_byte).expect("the client writes its request");
        }
        socket.write_all(&framed).expect("writing the canned reply");
        // Stays connected (discarding whatever the client writes)
        // rather than closing right after — the same real observed-flake
        // avoidance `lsp_client::tests::fake_server_returning` already
        // documents for its own script: closing immediately can race a
        // `send_request` write that hasn't happened on the wire yet.
        let mut sink = Vec::new();
        let _ = socket.read_to_end(&mut sink);
    });
    let session = DapSession::connect(&crate::debug_state::debug_state_test::attaching_test::at(port), std::sync::Arc::new(|| ())).expect("connecting to the fake adapter");
    (session, handle)
}

#[test]
fn send_request_against_a_real_fake_adapter_receives_its_response() {
    let (mut session, _handle) = fake_adapter_answering(
        r#"{"seq":1,"type":"response","request_seq":1,"success":true,"command":"initialize","body":{"supportsConfigurationDoneRequest":true}}"#,
    );
    let rx = session
        .send_request("initialize", serde_json::json!({"clientID": "foxgarden"}))
        .unwrap();
    let result = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the fake adapter's response arrives");
    assert_eq!(
        result,
        Ok(serde_json::json!({"supportsConfigurationDoneRequest": true}))
    );
}

#[test]
fn send_request_against_a_real_fake_adapter_receives_its_failure_message() {
    let (mut session, _handle) = fake_adapter_answering(
        r#"{"seq":1,"type":"response","request_seq":1,"success":false,"command":"launch","message":"main class not found"}"#,
    );
    let rx = session.send_request("launch", serde_json::json!({})).unwrap();
    let result = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the fake adapter's response arrives");
    assert_eq!(result, Err("main class not found".to_string()));
}

#[test]
fn poll_events_receives_a_real_event_from_a_real_socket() {
    let (mut session, _handle) = fake_adapter_returning(r#"{"seq":1,"type":"event","event":"initialized"}"#);
    loop {
        let events = session.poll_events();
        if let Some((event, body)) = events.into_iter().next() {
            assert_eq!(event, "initialized");
            assert_eq!(body, Value::Null);
            break;
        }
    }
}

/// Of what an adapter may ask only another session is granted, but all of it is
/// answered: it waits.
#[test]
fn what_the_adapter_asks_is_answered_and_a_session_is_handed_on() {
    for (command, is_granted) in [("startDebugging", true), ("runInTerminal", false)] {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binding a loopback port always succeeds");
        let port = listener.local_addr().unwrap().port();
        let asking = serde_json::json!({ "seq": 7, "type": "request", "command": command, "arguments": { "request": "attach" } }).to_string();
        let adapter = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("the client connects");
            write!(socket, "Content-Length: {}\r\n\r\n{asking}", asking.len()).unwrap();
            let mut received = Vec::new();
            let _ = socket.read_to_end(&mut received);
            String::from_utf8_lossy(&received).into_owned()
        });
        let mut session = DapSession::connect(&crate::debug_state::debug_state_test::attaching_test::at(port), std::sync::Arc::new(|| ())).unwrap();
        // The one that is not granted is told of nowhere: the answer is all there is.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        let mut events = Vec::new();
        while events.is_empty() && std::time::Instant::now() < deadline {
            events = session.poll_events();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drop(session);
        let answer = adapter.join().unwrap();
        assert!(answer.contains("\"request_seq\":7") && answer.contains(&format!("\"success\":{is_granted}")), "{answer}");
        let expected = is_granted.then(|| ("startDebugging".to_string(), serde_json::json!({ "request": "attach" })));
        assert_eq!(events, Vec::from_iter(expected));
    }
}

/// What `debug_state::stop` does: queue `disconnect`, then drop the session
/// at once. The adapter must still receive the request before the socket
/// closes — closing it straight from `drop` raced the writer thread and
/// usually lost it, leaving the debuggee running.
#[test]
fn a_request_queued_right_before_drop_still_reaches_the_adapter() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binding a loopback port always succeeds");
    let port = listener.local_addr().unwrap().port();
    let adapter = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("the client connects");
        let mut received = Vec::new();
        let _ = socket.read_to_end(&mut received);
        String::from_utf8_lossy(&received).into_owned()
    });

    let mut session = DapSession::connect(&crate::debug_state::debug_state_test::attaching_test::at(port), std::sync::Arc::new(|| ())).expect("connecting to the fake adapter");
    let _ = session.send_request("disconnect", serde_json::json!({ "terminateDebuggee": true }));
    drop(session);

    let received = adapter.join().unwrap();
    assert!(received.contains("\"disconnect\""), "{received:?}");
}
