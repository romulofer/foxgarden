//! A Java language server the test leads through its start, for what the
//! editor does while one is not ready yet.

use std::sync::mpsc::Sender;

use super::*;

use std::path::{Path, PathBuf};

use crate::lsp_client::{LspSession, ResponseError};
use crate::lsp_state::slots::poll_slot;

/// Answers each completion request with what the file `argv[1]` holds then, and
/// notes where it was asked in the file `argv[2]`.
const COMPLETING_SERVER: &str = r#"
import json, sys
while True:
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line: sys.exit()
        if not line.strip(): break
        if line.lower().startswith(b"content-length"): length = int(line.split(b":")[1])
    message = json.loads(sys.stdin.buffer.read(length))
    if message.get("method") != "textDocument/completion": continue
    at = message["params"]["position"]
    with open(sys.argv[2], "a") as log: log.write("%d:%d\n" % (at["line"], at["character"]))
    with open(sys.argv[1]) as file: reply = json.load(file)
    body = json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": reply}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
"#;

const SERVER: &str = "jdtls";

#[test]
fn a_document_knows_how_far_its_server_is_on_its_way() {
    let (dir, doc) = test_support::temp_document("Foo.java", "class Foo {}\n");
    let mut server = LedServer::starting(dir.path(), serde_json::json!(null));
    let mut seen = vec![LspState::default().completion_server(&doc), server.lsp.completion_server(&doc)];
    server.initialized();
    seen.push(server.lsp.completion_server(&doc));
    server.importing();
    seen.push(server.lsp.completion_server(&doc));
    server.service_ready();
    seen.push(server.lsp.completion_server(&doc));
    use CompletionServer::*;
    assert_eq!(seen, [Absent, Starting, Ready, Importing, ProjectReady]);

    let (_elsewhere, other) = test_support::temp_document("Bar.java", "class Bar {}\n");
    assert_eq!(server.lsp.completion_server(&other), Absent, "it is outside the server's project");
    let (_beside, text) = test_support::temp_document("notes.txt", "");
    assert_eq!(server.lsp.completion_server(&text), Absent);
}

pub(crate) struct LedServer {
    pub(crate) lsp: LspState,
    root: PathBuf,
    reply: PathBuf,
    log: PathBuf,
    initialize: Option<Sender<Result<serde_json::Value, ResponseError>>>,
}

impl LedServer {
    /// One that has started for the project at `root`, and has not answered
    /// `initialize`. `reply` is its answer to a completion request.
    pub(crate) fn starting(root: &Path, reply: serde_json::Value) -> Self {
        let mut lsp = LspState::default();
        for language in ["java", "json"] {
            lsp.lang_to_server.insert(language.to_string(), SERVER.to_string());
        }
        let mut server = Self {
            lsp,
            root: root.to_path_buf(),
            reply: root.join("reply.json"),
            log: root.join("asked.log"),
            initialize: None,
        };
        server.answers_with(reply);
        server.restart();
        server
    }

    /// Changes the answer to a completion request, from the next one on.
    pub(crate) fn answers_with(&mut self, reply: serde_json::Value) {
        std::fs::write(&self.reply, reply.to_string()).unwrap();
    }

    /// Replaces the process with one that is starting again.
    pub(crate) fn restart(&mut self) {
        let args = ["-c", COMPLETING_SERVER, &self.reply.display().to_string(), &self.log.display().to_string()].map(str::to_string);
        let session = LspSession::spawn(Path::new("python3"), &args, &[], None, serde_json::Value::Null, 0, noop_waker()).expect("python3 is always available");
        let (initialize, initialize_rx) = std::sync::mpsc::channel();
        self.initialize = Some(initialize);
        let running = RunningSession { config: test_config(&self.root), session, initialize_rx };
        self.lsp.servers.insert(SERVER.to_string(), Slot::Starting(running));
    }

    /// Answers `initialize`: requests are accepted from here on.
    pub(crate) fn initialized(&mut self) {
        self.initialize.take().expect("a starting server").send(Ok(serde_json::json!({}))).unwrap();
        let mut errors = Vec::new();
        poll_slot(self.lsp.servers.get_mut(SERVER).unwrap(), &mut errors);
        assert!(errors.is_empty(), "{errors:?}");
    }

    /// Reports that the project is being imported, as jdt.ls does.
    pub(crate) fn importing(&mut self) {
        let Some(Slot::Ready { status_message, .. }) = self.lsp.servers.get_mut(SERVER) else { panic!("not initialized") };
        *status_message = Some("Importing Maven project(s)".to_string());
    }

    /// Reports that the import is done.
    pub(crate) fn service_ready(&mut self) {
        let Some(Slot::Ready { status_message, service_ready, .. }) = self.lsp.servers.get_mut(SERVER) else {
            panic!("not initialized")
        };
        *status_message = None;
        *service_ready = true;
    }

    /// Where each completion request was asked, as `line:character`.
    pub(crate) fn asked(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().map(str::to_string).collect()
    }
}
