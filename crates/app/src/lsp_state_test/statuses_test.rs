//! What servers say of themselves.

use std::time::Duration;

use super::{fake_server_sending, ready_slot_around};
use crate::lsp_state::*;

/// A plain (non-`"Error"`, non-`"ServiceReady"`) `language/status` —
/// what jdt.ls sends throughout a project import (`"Starting"`,
/// `"Started"`, `"ProjectStatus"`, ...) — lands as `status_message`,
/// polled until the background reader thread has actually delivered it
/// (same "loop until it shows up" shape `poll_server_messages_receives_
/// a_real_notification_from_a_real_process` in `lsp_client` already
/// uses for a bare notification with no response to block on instead).
#[test]
fn a_language_status_notification_becomes_the_slots_status_message() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Starting","message":"Importing project com.example.app"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    loop {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
        let Slot::Ready { status_message, .. } = &slot else {
            unreachable!()
        };
        if status_message.is_some() {
            assert_eq!(
                status_message.as_deref(),
                Some("Importing project com.example.app")
            );
            assert!(
                errors.is_empty(),
                "a non-Error status must never be reported as a lifecycle failure"
            );
            break;
        }
    }
}

/// `"ServiceReady"` — jdt.ls's own terminal "the import this status was
/// tracking is actually done" signal — clears `status_message` back to
/// `None` rather than leaving the last progress line stuck on screen.
#[test]
fn a_service_ready_status_clears_the_status_message() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"ServiceReady","message":"ServiceReady"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let Slot::Ready { status_message, .. } = &mut slot else {
        unreachable!()
    };
    *status_message = Some("Importing project com.example.app".to_string());
    let mut documents = [];
    let mut errors = Vec::new();
    loop {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
        let Slot::Ready { status_message, .. } = &slot else {
            unreachable!()
        };
        if status_message.is_none() {
            break;
        }
    }
}

/// A progress line overtaken by `"ServiceReady"`, as jdt.ls often sends it,
/// must not put the server back to "indexing" for the rest of the session.
#[test]
fn a_progress_status_after_service_ready_is_ignored() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Starting","message":"1100% Starting Java Language Server"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let Slot::Ready { service_ready, .. } = &mut slot else {
        unreachable!()
    };
    *service_ready = true;
    // Long enough for the reader thread to have delivered it.
    for _ in 0..50 {
        apply_server_messages(&mut slot, "JDTLS", None, &mut [], &mut Vec::new(), &mut Vec::new());
        assert!(matches!(&slot, Slot::Ready { status_message: None, .. }));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `"Error"` — jdt.ls's own report that a project import actually
/// failed (real, observed case: a stale `.project` file referencing an
/// unregistered `org.jetbrains.kotlin.core.filesystem` linked-resource
/// scheme aborts the whole reactor import) — is the one status type
/// that must also reach `errors`, this app's existing one-shot
/// lifecycle-failure channel (`sync`'s own doc comment), or it's
/// invisible: the JSON-RPC handshake still succeeds and the slot stays
/// `Ready` regardless, so nothing else here would ever surface it.
#[test]
fn an_error_status_is_reported_through_errors_too() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"language/status","params":{"type":"Error","message":"Failed to import projects"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    loop {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
        if !errors.is_empty() {
            assert_eq!(errors, vec!["JDTLS: Failed to import projects".to_string()]);
            let Slot::Ready { status_message, .. } = &slot else {
                unreachable!()
            };
            assert_eq!(status_message.as_deref(), Some("Failed to import projects"));
            break;
        }
    }
}

/// A server's own `window/showMessage` error (here a failed import, as any
/// server may report one) reaches `errors` under the server's name; it is
/// otherwise invisible, since the slot stays `Ready` either way.
#[test]
fn a_show_message_error_is_reported_through_errors() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","method":"window/showMessage","params":{"type":1,"message":"Project import failed: no build file"}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    while errors.is_empty() {
        apply_server_messages(&mut slot, "Pyright", None, &mut documents, &mut errors, &mut Vec::new());
    }
    assert_eq!(errors, vec!["Pyright: Project import failed: no build file".to_string()]);
}

/// The request form carries the same `type`/`message` (plus `actions`, which
/// this client does not offer) and is reported the same way.
#[test]
fn a_show_message_request_warning_is_reported_through_errors() {
    let session = fake_server_sending(
        r#"{"jsonrpc":"2.0","id":7,"method":"window/showMessageRequest","params":{"type":2,"message":"SDK not found","actions":[{"title":"Configure"}]}}"#,
    );
    let mut slot = ready_slot_around(session);
    let mut documents = [];
    let mut errors = Vec::new();
    while errors.is_empty() {
        apply_server_messages(&mut slot, "JDTLS", None, &mut documents, &mut errors, &mut Vec::new());
    }
    assert_eq!(errors, vec!["JDTLS: SDK not found".to_string()]);
}

/// Info and log messages arrive throughout normal work; only errors and
/// warnings are worth a toast, and a blank message never is.
#[test]
fn only_error_and_warning_show_messages_are_reported() {
    let report = |params: &str| crate::lsp_state::server_messages::server_message_report("S", serde_json::from_str(params).unwrap());
    assert_eq!(report(r#"{"type":1,"message":" boom \n"}"#).as_deref(), Some("S: boom"));
    assert_eq!(report(r#"{"type":2,"message":"careful"}"#).as_deref(), Some("S: careful"));
    assert_eq!(report(r#"{"type":3,"message":"indexing"}"#), None);
    assert_eq!(report(r#"{"type":4,"message":"started"}"#), None);
    assert_eq!(report(r#"{"type":1,"message":"  "}"#), None);
    assert_eq!(report(r#"{"message":"no type"}"#), None);
}

/// Marks nobody updates would stay over a text that has long changed.
#[test]
fn what_a_server_said_of_an_open_file_goes_with_the_server() {
    let marked = |file: &str| {
        let (dir, mut doc) = test_support::temp_document(file, "class Foo {}");
        doc.lsp_diagnostics.push(fg_core::Diagnostic {
            range: 0..5,
            severity: fg_core::Severity::Error,
            message: "gone".to_string(),
            server: None,
        });
        (dir, doc)
    };
    let ((java_dir, java), (_kotlin_dir, kotlin)) = (marked("Foo.java"), marked("Foo.kt"));
    let mut documents = [java, kotlin];
    let registry = super::test_registry("jdtls", "java");
    let off = crate::lsp_settings::LspSettings::default();

    let mut state = LspState::default();
    state.servers.insert("jdtls".to_string(), ready_slot_around(fake_server_sending("{}")));
    state.sync(&off, Some(java_dir.path()), &mut documents, &registry, &super::noop_waker());
    assert!(documents[0].lsp_diagnostics.is_empty());
    assert_eq!(documents[1].lsp_diagnostics.len(), 1, "another server's");
}
