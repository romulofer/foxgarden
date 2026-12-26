//! `PLAN.md` Track 23 Phase 1: the DAP (Debug Adapter Protocol) client core.
//!
//! DAP is a real *second* protocol, not a thin skin over LSP — its own message shape (`type`: `request`/`response`/`event`,
//! correlated by `seq`/`request_seq` rather than JSON-RPC's `method`/`id`),
//! so `classify`/`IncomingMessage` here are new, not reused from
//! `lsp_client`. What genuinely *is* shared: the wire framing itself — DAP
//! specifies the exact same `Content-Length`-header-then-JSON-body shape LSP
//! uses, so `lsp_client::read_message`/`write_message` (already generic over
//! `serde_json::Value`, no LSP-specific parsing inside either) are reused
//! verbatim rather than reimplemented — the "shared framing code with Track
//! 20's LSP client where genuinely reusable" `PLAN.md` itself calls for.
//!
//! An adapter is reached in one of two ways. `java-debug`
//! (`com.microsoft.java.debug.plugin`) runs *inside* the already-running jdt.ls
//! JVM as a loaded OSGi bundle; a `workspace/executeCommand` call for
//! `vscode.java.startDebugSession` (`lsp_state`) is what actually starts its DAP
//! server and hands back the TCP port to connect to (`DapSession::connect`),
//! verified against the real `vscode-java-debug` extension's own client code.
//! Others, such as debugpy, are a process of their own that speaks DAP on its
//! standard input and output (`DapSession::spawn`).
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::lsp_client::{Waker, read_message, write_message};
use crate::tied_child::{TiedChild, spawn_tied};

/// One message read off the adapter's socket, already classified enough to
/// route it. Unlike LSP's `id` (present on every request/response), DAP
/// gives every message a `seq` but only a *response* carries `request_seq`
/// (the `seq` of the request it answers) — that's the correlation key.
#[derive(Debug, PartialEq)]
enum IncomingMessage {
    /// A response to a request this client sent, correlated by
    /// `request_seq`. `success: false` carries `message` (a human-readable
    /// failure reason, per the DAP spec) rather than a structured error
    /// object the way LSP's `error.code` does.
    Response {
        request_seq: i64,
        success: bool,
        body: Value,
        message: Option<String>,
    },
    /// An event the adapter originated on its own (`initialized`, `output`,
    /// `stopped`, `terminated`, ...) — Phase 1 has no handler for any
    /// specific one yet, just the plumbing to not drop them unrouted; later
    /// phases (breakpoints/stepping, Phase 2; variables/call stack, Phase 3)
    /// read these off `poll_events`.
    Event { event: String, body: Value },
    /// A reverse request (adapter-to-client, e.g. `runInTerminal`) — real
    /// per the DAP spec, but java-debug's own default launch console
    /// (`internalConsole`) never sends one, so Phase 1 has no reply logic
    /// for this shape yet, same "plumbing without a handler" scope
    /// `lsp_client`'s own Phase 1 held itself to for server-to-client
    /// notifications it didn't yet need to act on.
    ReverseRequest {
        seq: i64,
        command: String,
        arguments: Value,
    },
    /// Not a message shape this client expects — dropped by the reader loop
    /// rather than panicking on a malformed/unexpected adapter message.
    Unroutable,
}

/// Classifies one already-parsed DAP message. Pure/no I/O, directly
/// testable against hand-built `Value`s — mirrors `lsp_client::classify`'s
/// own shape for the same reason: keep the protocol-shape decision testable
/// without a real socket.
fn classify(value: Value) -> IncomingMessage {
    let Some(obj) = value.as_object() else {
        return IncomingMessage::Unroutable;
    };
    match obj.get("type").and_then(Value::as_str) {
        Some("response") => {
            let Some(request_seq) = obj.get("request_seq").and_then(Value::as_i64) else {
                return IncomingMessage::Unroutable;
            };
            let success = obj.get("success").and_then(Value::as_bool).unwrap_or(false);
            let body = obj.get("body").cloned().unwrap_or(Value::Null);
            let message = obj.get("message").and_then(Value::as_str).map(str::to_string);
            IncomingMessage::Response {
                request_seq,
                success,
                body,
                message,
            }
        }
        Some("event") => {
            let Some(event) = obj.get("event").and_then(Value::as_str) else {
                return IncomingMessage::Unroutable;
            };
            let body = obj.get("body").cloned().unwrap_or(Value::Null);
            IncomingMessage::Event {
                event: event.to_string(),
                body,
            }
        }
        Some("request") => {
            let (Some(seq), Some(command)) = (
                obj.get("seq").and_then(Value::as_i64),
                obj.get("command").and_then(Value::as_str),
            ) else {
                return IncomingMessage::Unroutable;
            };
            let arguments = obj.get("arguments").cloned().unwrap_or(Value::Null);
            IncomingMessage::ReverseRequest {
                seq,
                command: command.to_string(),
                arguments,
            }
        }
        _ => IncomingMessage::Unroutable,
    }
}

/// The outcome of one request this client sent — `Ok` carries the
/// response's own `body` (the adapter's `success: false` `message`, when
/// present, becomes the `Err` string; a bare `Err("<command> failed")`
/// fallback when the adapter didn't explain).
pub type DapResult = Result<Value, String>;

/// The requests without an answer yet; `None` once the adapter is gone.
type PendingResponses = Arc<Mutex<Option<HashMap<i64, Sender<DapResult>>>>>;

/// What an adapter sends of its own accord.
enum Told {
    Event(String, Value),
    /// A request to the editor, still to be answered.
    Asked { seq: i64, command: String, arguments: Value },
}

/// The one request of an adapter's that is granted: to open another session, for
/// a program it has found.
pub const START_DEBUGGING: &str = "startDebugging";

/// A running debug-adapter connection: the background writer thread's send
/// half, plus the background reader thread's parsed messages routed either
/// to a pending request's own one-shot `Receiver` (a `Response`) or to
/// `events_rx` (an `Event`) — the same split `lsp_client::LspSession`
/// already uses for its own response/server-message routing.
pub struct DapSession {
    writer_tx: Sender<Value>,
    next_seq: i64,
    pending: PendingResponses,
    events_rx: Receiver<Told>,
    process: Option<Process>,
}

/// An adapter that is a process of its own. It goes with its session: the
/// program it debugs is the build panel's to end.
struct Process {
    child: TiedChild,
    /// The last line it wrote on its standard error, where it says why it
    /// ended.
    last_error: Arc<Mutex<String>>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill_tree();
        let _ = self.child.wait();
    }
}

impl DapSession {
    /// Connects to `java-debug`'s DAP server on `127.0.0.1`, where the answer
    /// to `vscode.java.startDebugSession` says it listens, sends the greeting
    /// it asks for and starts the background reader/writer threads. No DAP
    /// message is sent here (the `initialize`/`launch`/`configurationDone`
    /// sequence is a *caller* concern, `debug_state`'s own job, mirroring
    /// `LspSession::spawn` leaving `initialize`/`initialized` to its own
    /// caller too). `wake` runs after each message, and once the adapter is gone.
    pub fn connect(address: &fg_extension::DebugAdapterAddress, wake: Waker) -> std::io::Result<Self> {
        let mut stream = TcpStream::connect(("127.0.0.1", address.port))?;
        // A few bytes: they fit in the socket's buffer, nothing waits here.
        stream.write_all(address.greeting.as_bytes())?;
        let read_stream = stream.try_clone()?;
        let write_stream = stream;
        // Bounds how long the writer thread can sit in a write to an adapter
        // that stopped reading, so the close below always happens.
        write_stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;

        // Reached once the session is dropped and every message queued before
        // that has been written — so a `disconnect` sent just before dropping
        // actually goes out before the socket closes.
        let close = |stream: TcpStream| drop(stream.shutdown(std::net::Shutdown::Both));
        Ok(Self::over(read_stream, write_stream, close, || (), wake))
    }

    /// Starts `command`, an adapter that speaks DAP on its standard input and
    /// output, and the threads that read and write it, as `connect` does.
    pub fn spawn(mut command: Command, wake: Waker) -> std::io::Result<Self> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = spawn_tied(command)?;
        let missing = || std::io::Error::other("the debug adapter has no standard streams");
        let (stdin, stdout) = (child.stdin.take().ok_or_else(missing)?, child.stdout.take().ok_or_else(missing)?);
        let stderr = child.stderr.take().ok_or_else(missing)?;
        let last_error = Arc::new(Mutex::new(String::new()));
        let kept = Arc::clone(&last_error);
        let errors = std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = Vec::new();
            while matches!(reader.read_until(b'\n', &mut line), Ok(1..)) {
                let text = String::from_utf8_lossy(&line).trim().to_string();
                if !text.is_empty() {
                    *kept.lock().unwrap() = text;
                }
                line.clear();
            }
        });
        // Its last words are there before anyone learns that it is gone.
        let ended = move || drop(errors.join());
        let session = Self::over(stdout, stdin, drop, ended, wake);
        Ok(Self { process: Some(Process { child, last_error }), ..session })
    }

    /// A session over the two ends of a connection. `close` ends the writing
    /// one after the last message; `ended` runs once the adapter sends nothing
    /// more, before the requests it left unanswered are given up.
    fn over<W: Write + Send + 'static>(
        reader: impl Read + Send + 'static,
        mut writer: W,
        close: impl FnOnce(W) + Send + 'static,
        ended: impl FnOnce() + Send + 'static,
        wake: Waker,
    ) -> Self {
        let pending: PendingResponses = Arc::new(Mutex::new(Some(HashMap::new())));
        let (events_tx, events_rx) = mpsc::channel();
        let pending_for_thread = Arc::clone(&pending);

        std::thread::spawn(move || {
            let mut reader = BufReader::new(reader);
            loop {
                match read_message(&mut reader) {
                    Ok(Some(value)) => match classify(value) {
                        IncomingMessage::Response {
                            request_seq,
                            success,
                            body,
                            message,
                        } => {
                            if let Some(tx) = pending_for_thread.lock().unwrap().as_mut().and_then(|pending| pending.remove(&request_seq)) {
                                let result = if success {
                                    Ok(body)
                                } else {
                                    Err(message.unwrap_or_else(|| "request failed".to_string()))
                                };
                                let _ = tx.send(result);
                            }
                        }
                        IncomingMessage::Event { event, body } => {
                            if events_tx.send(Told::Event(event, body)).is_err() {
                                break; // DapSession (and its Receiver) dropped
                            }
                        }
                        IncomingMessage::ReverseRequest { seq, command, arguments } => {
                            if events_tx.send(Told::Asked { seq, command, arguments }).is_err() {
                                break;
                            }
                        }
                        IncomingMessage::Unroutable => {}
                    },
                    Ok(None) => break, // the adapter closed the connection
                    Err(_) => break,
                }
                wake();
            }
            ended();
            // Whoever waits for an answer learns that there will be none, and so
            // does whoever asks from now on.
            *pending_for_thread.lock().unwrap() = None;
            wake();
        });

        let (writer_tx, writer_rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            for message in writer_rx {
                if write_message(&mut writer, &message).is_err() {
                    break; // the adapter closed the connection or the write failed
                }
            }
            close(writer);
        });

        Self {
            writer_tx,
            next_seq: 1,
            pending,
            events_rx,
            process: None,
        }
    }

    /// Whether the adapter is a process of its own (`spawn`).
    pub fn is_process(&self) -> bool {
        self.process.is_some()
    }

    /// What the adapter's process last wrote on its standard error; empty for
    /// one that is not its own process.
    pub fn last_error(&self) -> String {
        self.process.as_ref().map(|process| process.last_error.lock().unwrap().clone()).unwrap_or_default()
    }

    /// Sends a DAP request, returning a `Receiver` for its eventual
    /// response — never blocks (queues onto the writer thread's channel
    /// exactly like `LspSession::send_request`, and for the identical
    /// reason: a stalled adapter must never freeze the caller's thread).
    pub fn send_request(&mut self, command: &str, arguments: Value) -> std::io::Result<Receiver<DapResult>> {
        let seq = self.next_seq;
        self.next_seq += 1;
        let (tx, rx) = mpsc::channel();
        if let Some(pending) = self.pending.lock().unwrap().as_mut() {
            pending.insert(seq, tx);
        }
        let message = serde_json::json!({ "seq": seq, "type": "request", "command": command, "arguments": arguments });
        if self.writer_tx.send(message).is_err() {
            self.pending.lock().unwrap().as_mut().map(|pending| pending.remove(&seq));
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "debug adapter's writer thread has exited",
            ));
        }
        Ok(rx)
    }

    /// Drains every event the adapter has sent since the last poll — called
    /// once a frame, same shape `LspSession::poll_server_messages` already
    /// uses for its own per-frame drain. What it asked is answered: only
    /// [`START_DEBUGGING`] is granted, and is then among the events.
    pub fn poll_events(&mut self) -> Vec<(String, Value)> {
        let told: Vec<Told> = self.events_rx.try_iter().collect();
        let events = told.into_iter().filter_map(|told| match told {
            Told::Event(event, body) => Some((event, body)),
            Told::Asked { seq, command, arguments } => {
                let is_granted = command == START_DEBUGGING;
                let answer = serde_json::json!({
                    "seq": self.next_seq, "type": "response", "request_seq": seq, "command": command, "success": is_granted, "body": {},
                });
                self.next_seq += 1;
                let _ = self.writer_tx.send(answer);
                is_granted.then_some((command, arguments))
            }
        });
        events.collect()
    }
}

// Dropping a session closes its socket, but from the writer thread, after
// it has written everything already queued — there is no `Drop` impl here.
// Shutting the socket down directly in `drop` raced that thread, so the
// `disconnect` (`terminateDebuggee: true`) that `debug_state::stop` queues
// right before dropping was usually never sent and the debuggee JVM kept
// running. Dropping `writer_tx` is what ends the writer's loop.

#[cfg(test)]
#[path = "dap_client_test.rs"]
mod dap_client_test;
