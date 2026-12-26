//! What servers hear of saved files and of files without a tab.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use fg_core::Severity;

use super::{noop_waker, ready_slot_around, test_config};
use crate::file_watch::ChangedFiles;
use crate::lsp_client::LspSession;
use crate::lsp_state::file_uri::encode_file_uri;
use crate::lsp_state::project_problems::FileProblem;
use crate::lsp_state::*;

/// Answers `workspace/didChangeWatchedFiles` by listing what it was told, as
/// an error message, and asking for the diagnostics to be pulled again.
const WATCHING_SERVER: &str = r#"
import json, sys
def send(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()
while True:
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line: sys.exit()
        if not line.strip(): break
        if line.lower().startswith(b"content-length"): length = int(line.split(b":")[1])
    message = json.loads(sys.stdin.buffer.read(length))
    if message.get("method") != "workspace/didChangeWatchedFiles": continue
    told = ["%s %d" % (c["uri"].rsplit("/", 1)[1], c["type"]) for c in message["params"]["changes"]]
    send({"id": "r1", "method": "workspace/diagnostic/refresh"})
    send({"method": "window/showMessage", "params": {"type": 1, "message": ", ".join(told)}})
"#;

#[test]
fn a_server_asked_for_diagnostics_is_told_which_unopened_files_changed_on_disk() {
    let dir = test_support::tempdir();
    let root = dir.path().join("app");
    let open = test_support::write_file(&root, "Open.java", "");
    let changed = test_support::write_file(&root, "Changed.java", "");
    let created = test_support::write_file(&root, "Created file.java", "");
    let outside = test_support::write_file(&dir.path().join("other"), "Out.java", "");
    let files = ChangedFiles::from([
        (open.clone(), false),
        (changed, false),
        (created, true),
        (root.join("Gone.java"), false),
        (outside, false),
    ]);
    let slot = |pull_diagnostics| Slot::Ready {
        config: test_config(&root),
        session: LspSession::spawn(Path::new("python3"), &["-c".to_string(), WATCHING_SERVER.to_string()], &[], None, serde_json::Value::Null, 0, noop_waker())
            .expect("python3 is always available"),
        open_documents: HashMap::from([(open.clone(), String::new())]),
        sync_kind: lsp_types::TextDocumentSyncKind::INCREMENTAL,
        save: SaveNotice::No,
        resolves_completions: false,
        offers_signature_help: true,
        offers_formatting: true,
        pull_diagnostics,
        file_watchers: Default::default(),
        status_message: None,
        service_ready: false,
    };
    let mut state = LspState::default();
    state.servers.insert("pulls".to_string(), slot(Some(Box::default())));
    state.files_changed_on_disk(&files);

    let mut errors = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while errors.is_empty() {
        assert!(Instant::now() < deadline, "the server was told nothing");
        apply_server_messages(state.servers.get_mut("pulls").unwrap(), "Pulls", None, &mut [], &mut errors, &mut Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(errors, ["Pulls: Changed.java 2, Created%20file.java 1, Gone.java 3"]);
}

#[test]
fn a_server_is_told_of_the_changed_files_its_watchers_registered() {
    let dir = test_support::tempdir();
    let root = dir.path().join("app");
    let source = test_support::write_file(&root, "Source.java", "");
    let notes = test_support::write_file(&root, "notes.md", "");
    // `WATCHING_SERVER`, registering a watcher for Java sources first.
    let script = WATCHING_SERVER.replace(
        "while True:\n    length = 0",
        "send({\"id\": \"reg\", \"method\": \"client/registerCapability\", \"params\": {\"registrations\": [\
         {\"id\": \"w\", \"method\": \"workspace/didChangeWatchedFiles\", \
         \"registerOptions\": {\"watchers\": [{\"globPattern\": \"**/*.java\"}]}}]}})\nwhile True:\n    length = 0",
    );
    let mut state = LspState::default();
    state.servers.insert(
        "watches".to_string(),
        Slot::Ready {
            config: test_config(&root),
            session: LspSession::spawn(Path::new("python3"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, noop_waker())
                .expect("python3 is always available"),
            open_documents: HashMap::new(),
            sync_kind: lsp_types::TextDocumentSyncKind::INCREMENTAL,
            save: SaveNotice::No,
            resolves_completions: false,
            offers_signature_help: true,
            offers_formatting: true,
            pull_diagnostics: None,
            file_watchers: Default::default(),
            status_message: None,
            service_ready: false,
        },
    );
    let mut errors = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        apply_server_messages(state.servers.get_mut("watches").unwrap(), "Watches", None, &mut [], &mut errors, &mut Vec::new());
        let Some(Slot::Ready { file_watchers, .. }) = state.servers.get("watches") else { unreachable!() };
        if file_watchers.wants(&source, lsp_types::FileChangeType::CHANGED) {
            break;
        }
        assert!(Instant::now() < deadline, "the registration never arrived");
        std::thread::sleep(Duration::from_millis(2));
    }

    state.files_changed_on_disk(&ChangedFiles::from([(source, false), (notes, false)]));
    while errors.is_empty() {
        assert!(Instant::now() < deadline, "the server was told nothing");
        apply_server_messages(state.servers.get_mut("watches").unwrap(), "Watches", None, &mut [], &mut errors, &mut Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(errors, ["Watches: Source.java 2"], "only what its watchers match");
}

/// What a server publishes about a file no tab has open is handed over under
/// the path the project tree uses, whatever symlink the project was opened
/// through; about a file outside the server's root, not at all.
#[test]
#[cfg(unix)]
fn diagnostics_of_an_unopened_file_are_handed_over_under_the_projects_own_path() {
    let real = test_support::tempdir();
    let links = test_support::tempdir();
    let root = links.path().join("project");
    std::os::unix::fs::symlink(real.path(), &root).unwrap();
    let canonical_root = real.path().canonicalize().unwrap();
    let uri = encode_file_uri(&canonical_root.join("src/A b.java")).unwrap();
    for (uri, expected) in [(uri.as_str(), Some(root.join("src/A b.java"))), ("file:///elsewhere/B.java", None)] {
        let body = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":"{uri}","diagnostics":[{{"range":{{"start":{{"line":3,"character":4}},"end":{{"line":3,"character":9}}}},"severity":1,"message":"broken"}}]}}}}"#
        );
        // A second message, so the first is known to have been read.
        let status = r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Started","message":"done"}}"#;
        let script = format!(
            "printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{body}'; printf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{status}'; cat > /dev/null",
            body.len(),
            status.len()
        );
        let session = LspSession::spawn(Path::new("sh"), &["-c".to_string(), script], &[], None, serde_json::Value::Null, 0, noop_waker()).unwrap();
        let mut slot = ready_slot_around(session);
        if let Slot::Ready { config, .. } = &mut slot {
            config.root = root.clone();
            config.canonical_root = canonical_root.clone();
        }
        let mut published = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !matches!(&slot, Slot::Ready { status_message: Some(_), .. }) {
            assert!(Instant::now() < deadline, "the server's messages never arrived");
            apply_server_messages(&mut slot, "JDTLS", None, &mut [], &mut Vec::new(), &mut published);
            std::thread::sleep(Duration::from_millis(2));
        }
        let problem = FileProblem {
            line: 3,
            column: 4,
            severity: Severity::Error,
            message: "broken".to_string(),
        };
        assert_eq!(published, expected.map(|path| (path, vec![problem])).into_iter().collect::<Vec<_>>());
    }
}

#[test]
fn a_server_is_told_of_a_save_the_way_it_asked_to_be() {
    let asked = |sync: serde_json::Value| SaveNotice::wanted_by(&serde_json::json!({ "capabilities": { "textDocumentSync": sync } }));
    assert_eq!(asked(serde_json::json!(2)), SaveNotice::WithoutText);
    assert_eq!(asked(serde_json::json!({ "change": 2 })), SaveNotice::No);
    assert_eq!(asked(serde_json::json!({ "save": false })), SaveNotice::No);
    assert_eq!(asked(serde_json::json!({ "save": true })), SaveNotice::WithoutText);
    assert_eq!(asked(serde_json::json!({ "save": {} })), SaveNotice::WithoutText);
    assert_eq!(asked(serde_json::json!({ "save": { "includeText": true } })), SaveNotice::WithText);
    assert_eq!(SaveNotice::wanted_by(&serde_json::json!({})), SaveNotice::No);

    let (_dir, mut doc) = test_support::temp_document("Foo.java", "class Foo {}");
    let language = doc.language.unwrap().id().to_string();
    for (save, expected) in [(SaveNotice::WithText, r#""class Bar {}\n""#), (SaveNotice::WithoutText, "null")] {
        // Shows the text of the first `didSave` it is sent.
        let script = r#"
import json, sys
def read():
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if line in (b"\r\n", b""):
            break
        if line.lower().startswith(b"content-length:"):
            length = int(line.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(length))
message = read()
while message["method"] != "textDocument/didSave":
    message = read()
text = json.dumps(message["params"].get("text"))
body = json.dumps({"jsonrpc": "2.0", "method": "window/showMessage", "params": {"type": 1, "message": text}}).encode()
sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
sys.stdout.buffer.flush()
sys.stdin.buffer.read()
"#;
        let session = LspSession::spawn(Path::new("python3"), &["-c".to_string(), script.to_string()], &[], None, serde_json::Value::Null, 0, noop_waker()).unwrap();
        let mut slot = ready_slot_around(session);
        if let Slot::Ready { config, save: wanted, .. } = &mut slot {
            config.root = doc.path.parent().unwrap().to_path_buf();
            *wanted = save;
        }
        let mut errors = Vec::new();
        doc.buffer.replace("class Bar {}".into());
        doc.save(&Default::default()).unwrap();
        sync_documents(&mut slot, std::slice::from_ref(&language), "Test", std::slice::from_mut(&mut doc), &mut errors);
        assert!(!doc.lsp_save_pending, "told once");
        assert!(errors.is_empty(), "{errors:?}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while errors.is_empty() {
            assert!(Instant::now() < deadline, "the server was never told");
            apply_server_messages(&mut slot, "Test", None, &mut [], &mut errors, &mut Vec::new());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(errors, [format!("Test: {expected}")]);
    }
}
