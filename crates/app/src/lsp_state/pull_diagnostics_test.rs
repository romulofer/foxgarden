use std::time::{Duration, Instant};

use serde_json::json;

use super::*;

/// Answers every `textDocument/diagnostic` with one error on the first
/// character, whose message counts the questions so far and names the file.
const SERVER: &str = r#"
import json, sys
asked = 0
while True:
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line: sys.exit()
        if not line.strip(): break
        if line.lower().startswith(b"content-length"): length = int(line.split(b":")[1])
    message = json.loads(sys.stdin.buffer.read(length))
    if message.get("method") != "textDocument/diagnostic": continue
    asked += 1
    start, end = {"line": 0, "character": 0}, {"line": 0, "character": 1}
    name = message["params"]["textDocument"]["uri"].rsplit("/", 1)[1]
    text = "%d %s %s" % (asked, name, message["params"].get("identifier"))
    body = json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": {"kind": "full", "items": [
        {"range": {"start": start, "end": end}, "severity": 1, "message": text}]}}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
"#;

fn session() -> LspSession {
    LspSession::spawn(Path::new("python3"), &["-c".to_string(), SERVER.to_string()], &[], None, serde_json::Value::Null, 0, std::sync::Arc::new(|| {}))
        .expect("python3 is always available")
}

fn offered(inter_file: bool) -> PullDiagnostics {
    PullDiagnostics::offered_by(&json!({ "capabilities": { "diagnosticProvider": {
        "identifier": "typescript", "interFileDependencies": inter_file, "workspaceDiagnostics": false
    } } }))
    .expect("the server offers them")
}

fn documents(dir: &Path) -> Vec<Document> {
    ["a.ts", "b.ts"]
        .map(|name| Document::open(test_support::write_file(dir, name, "let x;\n"), test_support::languages()).unwrap())
        .into()
}

/// Polls until nothing is in flight or left to ask.
fn settle(pull: &mut PullDiagnostics, session: &mut LspSession, documents: &mut [Document]) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        pull.poll(session, None, documents, |_| true);
        if pull.in_flight.is_none() {
            return;
        }
        assert!(Instant::now() < deadline, "the server never answers");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn messages(documents: &[Document]) -> Vec<&str> {
    documents.iter().flat_map(|doc| &doc.lsp_diagnostics).map(|d| d.message.as_str()).collect()
}

#[test]
fn a_server_that_publishes_is_not_asked() {
    assert!(PullDiagnostics::offered_by(&json!({ "capabilities": {} })).is_none());
}

#[test]
fn every_open_document_is_asked_about_once_until_it_is_edited() {
    let dir = test_support::tempdir();
    let mut docs = documents(dir.path());
    let (mut pull, mut session) = (offered(false), session());
    settle(&mut pull, &mut session, &mut docs);
    assert_eq!(messages(&docs), ["1 a.ts typescript", "2 b.ts typescript"]);

    settle(&mut pull, &mut session, &mut docs);
    assert_eq!(messages(&docs), ["1 a.ts typescript", "2 b.ts typescript"], "nothing changed, nothing asked");

    docs[1].lsp_version += 1;
    settle(&mut pull, &mut session, &mut docs);
    assert_eq!(messages(&docs), ["1 a.ts typescript", "3 b.ts typescript"]);
}

#[test]
fn an_edit_is_asked_about_again_in_the_files_that_may_depend_on_it() {
    let dir = test_support::tempdir();
    let mut docs = documents(dir.path());
    let (mut pull, mut session) = (offered(true), session());
    settle(&mut pull, &mut session, &mut docs);

    docs[1].lsp_version += 1;
    settle(&mut pull, &mut session, &mut docs);
    // The edited file first.
    assert_eq!(messages(&docs), ["4 a.ts typescript", "3 b.ts typescript"]);
}

#[test]
fn a_refresh_asks_about_every_document_again() {
    let dir = test_support::tempdir();
    let mut docs = documents(dir.path());
    let (mut pull, mut session) = (offered(false), session());
    settle(&mut pull, &mut session, &mut docs);

    pull.refresh();
    settle(&mut pull, &mut session, &mut docs);
    assert_eq!(messages(&docs), ["3 a.ts typescript", "4 b.ts typescript"]);
}

#[test]
fn an_answer_about_older_text_is_not_shown() {
    let dir = test_support::tempdir();
    let mut docs = documents(dir.path());
    docs.truncate(1);
    let (mut pull, mut session) = (offered(false), session());
    pull.poll(&mut session, None, &mut docs, |_| true);
    assert!(pull.in_flight.is_some());

    docs[0].lsp_version += 1;
    settle(&mut pull, &mut session, &mut docs);
    assert_eq!(messages(&docs), ["2 a.ts typescript"]);
}

#[test]
fn a_document_the_server_does_not_have_is_not_asked_about() {
    let dir = test_support::tempdir();
    let mut docs = documents(dir.path());
    let (mut pull, mut session) = (offered(false), session());
    pull.poll(&mut session, None, &mut docs, |_| false);
    assert!(pull.in_flight.is_none());
}
