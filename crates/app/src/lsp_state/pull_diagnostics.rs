//! Diagnostics a server only gives when asked (`textDocument/diagnostic`).
//! Most servers publish theirs; TypeScript 7's publishes none for an open
//! file, so without asking a project on it shows no errors at all.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::Document;
use lsp_types::request::{DocumentDiagnosticRequest, Request as _};

use super::{file_uri, set_server_diagnostics};
use crate::lsp_client::{LspSession, ResponseError};

/// What an answer was about: the document's own version, and `epoch`, which
/// stands for the state of every other open document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Asked {
    version: i32,
    epoch: u64,
}

struct InFlight {
    path: PathBuf,
    asked: Asked,
    rx: Receiver<Result<serde_json::Value, ResponseError>>,
}

/// One session's questions. At most one is in flight, so a server slower than
/// the typing gets no backlog of them: the next one asks about the text as it
/// is by then.
#[derive(Default)]
pub(super) struct PullDiagnostics {
    /// Sent back with each question, when the server named one.
    identifier: Option<String>,
    /// Whether an edit to one file can change another's errors.
    inter_file: bool,
    /// The open documents and their versions as of the last `poll`.
    seen: Vec<(PathBuf, i32)>,
    epoch: u64,
    answered: HashMap<PathBuf, Asked>,
    in_flight: Option<InFlight>,
}

impl PullDiagnostics {
    /// `None` for a server whose `initialize` reply offers no pull
    /// diagnostics.
    pub(super) fn offered_by(initialize_result: &serde_json::Value) -> Option<Self> {
        let provider = initialize_result.pointer("/capabilities/diagnosticProvider")?.as_object()?;
        Some(Self {
            identifier: provider.get("identifier").and_then(serde_json::Value::as_str).map(str::to_string),
            inter_file: provider.get("interFileDependencies").and_then(serde_json::Value::as_bool).unwrap_or(false),
            ..Default::default()
        })
    }

    /// The server says its answers are out of date (a file that is not open
    /// changed on disk): the next `poll` asks about every document again.
    pub(super) fn refresh(&mut self) {
        self.answered.clear();
    }

    /// Takes the answer in flight, if it has landed, and asks the next
    /// question, if any document still needs one. Call it once the server has
    /// been sent every edit; `is_open` says whether it has a document at all.
    /// With nothing edited since the last answers, this only compares the
    /// open documents' versions.
    pub(super) fn poll(
        &mut self,
        session: &mut LspSession,
        project_root: Option<&Path>,
        documents: &mut [Document],
        is_open: impl Fn(&Path) -> bool,
    ) {
        self.take_answer(project_root, documents);

        let open = || documents.iter().filter(|doc| is_open(&doc.path));
        if !open().map(|doc| (&doc.path, doc.lsp_version)).eq(self.seen.iter().map(|(path, version)| (path, *version))) {
            self.seen = open().map(|doc| (doc.path.clone(), doc.lsp_version)).collect();
            self.epoch += 1;
            let seen = &self.seen;
            self.answered.retain(|path, _| seen.iter().any(|(open, _)| open == path));
        }
        if self.in_flight.is_some() {
            return;
        }
        let Some((path, version)) = self.next_question() else { return };
        let asked = Asked { version, epoch: self.epoch };
        // Whatever becomes of it, the question is not asked again for the
        // same text.
        self.answered.insert(path.clone(), asked);
        let Ok(uri) = file_uri(&path) else { return };
        let mut params = serde_json::json!({ "textDocument": { "uri": uri } });
        if let Some(identifier) = &self.identifier {
            params["identifier"] = identifier.as_str().into();
        }
        if let Ok(rx) = session.send_request(DocumentDiagnosticRequest::METHOD, params) {
            self.in_flight = Some(InFlight { path, asked, rx });
        }
    }

    /// Whether some question was asked and none is waiting for its answer.
    #[cfg(test)]
    pub(super) fn has_answered_everything(&self) -> bool {
        self.in_flight.is_none() && !self.answered.is_empty()
    }

    /// An edited document first, then those an edit elsewhere may have
    /// changed the errors of.
    fn next_question(&self) -> Option<(PathBuf, i32)> {
        let edited = self.seen.iter().find(|(path, version)| self.answered.get(path).is_none_or(|asked| asked.version != *version));
        edited
            .or_else(|| {
                self.seen
                    .iter()
                    .find(|(path, _)| self.inter_file && self.answered.get(path).is_none_or(|asked| asked.epoch != self.epoch))
            })
            .cloned()
    }

    fn take_answer(&mut self, project_root: Option<&Path>, documents: &mut [Document]) {
        let Some(in_flight) = &self.in_flight else { return };
        let reply = match in_flight.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
            Ok(reply) => reply.ok(),
        };
        let Some(InFlight { path, asked, .. }) = self.in_flight.take() else { return };
        let Some(diagnostics) = reply.and_then(full_report) else { return };
        // Counted from text that has been edited since: the question about the
        // new text follows.
        if let Some(doc) = documents.iter_mut().find(|doc| doc.path == path && doc.lsp_version == asked.version) {
            set_server_diagnostics(doc, project_root, diagnostics);
        }
    }
}

/// The diagnostics of a full report. `None` for anything else: an "unchanged"
/// one answers a result id this client never sends.
fn full_report(reply: serde_json::Value) -> Option<Vec<lsp_types::Diagnostic>> {
    match serde_json::from_value(reply).ok()? {
        lsp_types::DocumentDiagnosticReport::Full(report) => Some(report.full_document_diagnostic_report.items),
        lsp_types::DocumentDiagnosticReport::Unchanged(_) => None,
    }
}

#[cfg(test)]
#[path = "pull_diagnostics_test.rs"]
mod pull_diagnostics_test;
