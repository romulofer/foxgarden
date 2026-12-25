//! Tells the servers of the open files and of each change to them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::Document;
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument, Notification as _,
};
use lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams, TextDocumentContentChangeEvent,
    TextDocumentIdentifier, TextDocumentItem,
};

use super::file_uri::file_uri;
use super::positions::byte_to_utf16_position;
use super::{SessionConfig, Slot};

/// Documents are synchronized incrementally against servers that ask for
/// it (`advertised_sync_kind`) and whole-document against the rest — see
/// `incremental_change`, which derives the edit by diffing against the text
/// the server was last actually sent rather than trusting the editor's edit
/// paths to report themselves.
pub(super) fn sync_documents(
    slot: &mut Slot,
    language_ids: &[String],
    display_name: &str,
    documents: &mut [Document],
    errors: &mut Vec<String>,
) {
    let Slot::Ready {
        session,
        open_documents,
        config,
        ..
    } = slot
    else {
        return;
    };
    let config = config.clone();
    let serves = |doc: &&Document| {
        serves_path(&config, &doc.path)
            && doc
                .language
                .is_some_and(|lang| language_ids.iter().any(|id| id == lang.id()))
    };
    let current: HashSet<PathBuf> = documents.iter().filter(serves).map(|doc| doc.path.clone()).collect();
    let closed: Vec<PathBuf> = open_documents
        .keys()
        .filter(|path| !current.contains(*path))
        .cloned()
        .collect();
    for path in closed {
        match file_uri(&path) {
            Ok(uri) => {
                let params = DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier { uri },
                };
                if let Err(error) =
                    session.send_notification(DidCloseTextDocument::METHOD, serde_json::to_value(params).unwrap())
                {
                    errors.push(format!("failed to close {display_name} LSP document: {error}"));
                    return;
                }
            }
            Err(error) => errors.push(error),
        }
        open_documents.remove(&path);
    }
    let language_ids = language_ids.to_vec();
    for doc in documents.iter_mut().filter(|doc| {
        serves_path(&config, &doc.path)
            && doc
                .language
                .is_some_and(|lang| language_ids.iter().any(|id| id == lang.id()))
    }) {
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        if !sync_one_document(slot, lang_id, display_name, doc, errors) {
            return;
        }
        if std::mem::take(&mut doc.lsp_save_pending)
            && let Err(error) = send_did_save(slot, doc)
        {
            errors.push(format!("failed to report a save to {display_name}: {error}"));
            return;
        }
    }
}

/// Tells the server `doc`, whose text it already has, was saved. A server
/// that builds the project reads the file only then, so without it the errors
/// a change causes in other files never show.
fn send_did_save(slot: &mut Slot, doc: &Document) -> Result<(), String> {
    let Slot::Ready { session, open_documents, save, .. } = slot else { return Ok(()) };
    let text = match save {
        SaveNotice::No => return Ok(()),
        SaveNotice::WithoutText => None,
        SaveNotice::WithText => open_documents.get(&doc.path).cloned(),
    };
    let params = lsp_types::DidSaveTextDocumentParams {
        text_document: TextDocumentIdentifier { uri: file_uri(&doc.path)? },
        text,
    };
    let params = serde_json::to_value(params).expect("DidSaveTextDocumentParams always serializes");
    session.send_notification(DidSaveTextDocument::METHOD, params).map_err(|error| error.to_string())
}

/// Sends whatever `doc` itself still needs — an initial `didOpen` if this
/// session has never seen its path, otherwise a `didChange` only if
/// `lsp_sync_pending` is actually set. Extracted out of `sync_documents`'s
/// own per-document loop so `LspState::request_completion` can flush one
/// specific document's own pending edit on demand (immediately before a
/// completion request, so the server sees it in time — see that function's
/// own doc comment) without reimplementing this same open-vs-change
/// branching, and without the bug a naive `sync_documents(slot, kind,
/// std::slice::from_mut(doc), ...)` call would have: that function's own
/// *closed*-document detection compares `open_documents` against whatever
/// slice it's given, so a 1-element slice would misdetect every other
/// currently-open document of this language as newly closed.
///
/// Returns `false` on a notification-send failure (a broken pipe — no
/// point this frame's `sync_documents` loop trying any later document,
/// same abort-the-rest-of-this-frame behavior as before this was
/// extracted); `true` otherwise, including the common "nothing to send"
/// case.
/// Whether `path` lies under the server's root, in either spelling of it.
pub(super) fn serves_path(config: &SessionConfig, path: &Path) -> bool {
    path.starts_with(&config.root) || path.starts_with(&config.canonical_root)
}

pub(super) fn sync_one_document(slot: &mut Slot, lang_id: &str, display_name: &str, doc: &mut Document, errors: &mut Vec<String>) -> bool {
    let Slot::Ready {
        session,
        open_documents,
        sync_kind,
        config,
        ..
    } = slot
    else {
        return true;
    };
    // Outside the server's root (`LspState::set_server_root`): the server
    // never sees it, so no request about it may be sent either.
    if !serves_path(config, &doc.path) {
        return false;
    }
    let uri = match file_uri(&doc.path) {
        Ok(uri) => uri,
        Err(error) => {
            errors.push(error);
            return true;
        }
    };
    let (result, synced_text) = match open_documents.get(&doc.path) {
        Some(last_synced) => {
            if !doc.lsp_sync_pending {
                return true;
            }
            let new_text = doc.buffer.to_string();
            let content_changes = if *sync_kind == lsp_types::TextDocumentSyncKind::INCREMENTAL {
                match incremental_change(last_synced, &new_text) {
                    Some(change) => vec![change],
                    // The buffer ended up back at what the server already
                    // has (an edit and its undo between two syncs) — there
                    // is nothing to report, so this only clears the pending
                    // flag.
                    None => {
                        doc.lsp_sync_pending = false;
                        return true;
                    }
                }
            } else {
                vec![TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: new_text.clone(),
                }]
            };
            let params = DidChangeTextDocumentParams {
                text_document: lsp_types::VersionedTextDocumentIdentifier {
                    uri,
                    version: doc.lsp_version,
                },
                content_changes,
            };
            (
                session.send_notification(DidChangeTextDocument::METHOD, serde_json::to_value(params).unwrap()),
                new_text,
            )
        }
        None => {
            let language_id = lang_id.to_string();
            let text = doc.buffer.to_string();
            let params = DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri,
                    language_id,
                    version: doc.lsp_version,
                    text: text.clone(),
                },
            };
            (
                session.send_notification(DidOpenTextDocument::METHOD, serde_json::to_value(params).unwrap()),
                text,
            )
        }
    };
    match result {
        Ok(()) => {
            // Recorded only on a successful send: a failed notification
            // leaves the server's copy at whatever it had, and the next
            // sync must diff against *that*, not against text the server
            // never received.
            open_documents.insert(doc.path.clone(), synced_text);
            doc.lsp_sync_pending = false;
            true
        }
        Err(error) => {
            errors.push(format!(
                "failed to synchronize {} with {}: {error}",
                doc.path.display(),
                display_name
            ));
            false
        }
    }
}

/// What `initialize`'s reply says about how this server wants document
/// changes delivered. LSP allows either a bare number
/// (`textDocumentSync: 2`) or the full options object
/// (`textDocumentSync: { "change": 2, ... }`) — real servers use both
/// shapes, so both are read here. Anything missing or unrecognized falls
/// back to `Full`, the conservative choice: a server that gets a whole
/// document when it expected one is merely doing redundant work, whereas
/// one that gets a range it never agreed to apply ends up with a corrupt
/// copy of the file and starts reporting diagnostics for text that isn't
/// there.
pub(super) fn advertised_sync_kind(initialize_result: &serde_json::Value) -> lsp_types::TextDocumentSyncKind {
    let sync = initialize_result
        .get("capabilities")
        .and_then(|c| c.get("textDocumentSync"));
    let change = match sync {
        Some(serde_json::Value::Number(n)) => n.as_u64(),
        Some(serde_json::Value::Object(_)) => sync.and_then(|s| s.get("change")).and_then(serde_json::Value::as_u64),
        _ => None,
    };
    match change {
        Some(2) => lsp_types::TextDocumentSyncKind::INCREMENTAL,
        _ => lsp_types::TextDocumentSyncKind::FULL,
    }
}

/// What the server asked in its `initialize` reply to be told of a save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SaveNotice {
    No,
    WithoutText,
    WithText,
}

impl SaveNotice {
    pub(super) fn wanted_by(initialize_result: &serde_json::Value) -> Self {
        let Some(sync) = initialize_result.pointer("/capabilities/textDocumentSync") else { return Self::No };
        // The bare-number form names no save option and stands for one
        // without the text, as VS Code's client reads it.
        if sync.is_number() {
            return Self::WithoutText;
        }
        match sync.get("save") {
            Some(serde_json::Value::Bool(true)) => Self::WithoutText,
            Some(serde_json::Value::Object(options)) => match options.get("includeText") {
                Some(serde_json::Value::Bool(true)) => Self::WithText,
                _ => Self::WithoutText,
            },
            _ => Self::No,
        }
    }
}

/// The one `TextDocumentContentChangeEvent` that turns `old` into `new`:
/// the shared prefix and suffix are skipped, and only what's between them
/// is sent, as a range into `old`.
///
/// This is what keeps typing in a large file cheap. A whole-document
/// `didChange` per keystroke means serializing the entire file — hundreds
/// of kilobytes on a real Spring service class — to tell the server about
/// one inserted character, on every keystroke, forever. Diffing here rather
/// than instrumenting every edit path in the editor keeps that bookkeeping
/// in one place (and correct by construction: the result is computed
/// *from* the two texts, so it can't drift out of sync with an edit path
/// that forgot to report itself).
///
/// `None` when the texts are identical — nothing to tell the server.
pub(super) fn incremental_change(old: &str, new: &str) -> Option<TextDocumentContentChangeEvent> {
    if old == new {
        return None;
    }

    let mut prefix = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    // Byte-wise scanning can stop in the middle of a multi-byte character
    // (typing an accent onto an existing letter, say); backing up to a
    // boundary keeps every slice below a valid `str`.
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }

    let max_suffix = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(max_suffix);
    while suffix > 0 && (!old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix)) {
        suffix -= 1;
    }

    let old_end = old.len() - suffix;
    Some(TextDocumentContentChangeEvent {
        range: Some(lsp_types::Range {
            start: byte_to_utf16_position(old, prefix),
            end: byte_to_utf16_position(old, old_end),
        }),
        range_length: None,
        text: new[prefix..new.len() - suffix].to_string(),
    })
}
