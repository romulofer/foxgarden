//! What is asked of the language servers, and which of them a file is served by.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Receiver;

use fg_core::{Diagnostic, Document, Severity};
use lsp_types::TextDocumentIdentifier;
use lsp_types::request::{
    CodeActionRequest, Completion, ExecuteCommand, GotoDefinition, HoverRequest, References, Rename, Request as _,
    ResolveCompletionItem,
};
use serde_json::json;

use fg_extension::VirtualDocuments;

use super::document_sync::{serves_path, sync_one_document};
use super::file_uri::file_uri;
use super::positions::byte_to_utf16_position;
use super::server_messages::with_server_fields;
use super::server_roots::{ServedRoot, key_for};
use super::{CompletionServer, CompletionTrigger, DebugServer, Debugged, LspState, Missing, RunningSession, Slot, slot_display_name};
use crate::completion_resolve::{PendingResolve, ResolvedEdit};
use crate::lsp_client::ResponseError;
use crate::style::indent::IndentSettings;

impl LspState {
    /// The server for `doc`: that of its language, on the root that holds it.
    fn slot_of(&self, doc: &Document) -> Option<&Slot> {
        let server_id = self.lang_to_server.get(doc.language?.id())?;
        self.servers.get(key_for(&self.server_root.roots, server_id, &doc.path))
    }

    /// The same, to ask it something: what its answer leads to is asked of it
    /// too.
    fn slot_asked_by(&mut self, doc: &Document) -> Option<&mut Slot> {
        let server_id = self.lang_to_server.get(doc.language?.id())?;
        let key = key_for(&self.server_root.roots, server_id, &doc.path);
        if self.last_asked.get(server_id).is_none_or(|last| last != key) {
            self.last_asked.insert(server_id.clone(), key.to_string());
        }
        self.servers.get_mut(key)
    }

    /// Which of the servers of `server_id` debugs, where it has several roots:
    /// the one that has the file of the program. Where that is not known, the one
    /// last asked something, whose files are being worked on, if it runs, else any
    /// that does.
    pub(super) fn debug_key<'a>(&'a self, server_id: &'a str) -> &'a str {
        self.debug_key_in(&self.server_root.roots, server_id)
    }

    pub(super) fn debug_key_in<'a>(&'a self, roots: &'a HashMap<String, Vec<ServedRoot>>, server_id: &'a str) -> &'a str {
        if let Some(Debugged { language, file: Some(file), .. }) = &self.debugging
            && self.lang_to_server.get(language).is_some_and(|server| server == server_id)
            && let Some(root) = roots.get(server_id).into_iter().flatten().find(|root| root.holds(file))
        {
            return &root.key;
        }
        let runs = |key: &&String| matches!(self.servers.get(*key), Some(Slot::Starting(_) | Slot::Ready { .. }));
        let mut others = roots.get(server_id).into_iter().flatten().map(|root| &root.key);
        self.last_asked.get(server_id).filter(runs).or_else(|| others.find(runs)).map_or(server_id, String::as_str)
    }

    /// Sends a `textDocument/completion` request at `byte_offset` in
    /// `doc`, for whichever session matches `doc.language` — `None` if no
    /// server serves that language, or no session for it is `Ready`.
    ///
    /// Flushes `doc`'s own pending edit first, via `sync_one_document`
    /// (the same per-document logic `sync`'s own `sync_documents` loop
    /// uses), rather than assuming it's already been sent. This matters on
    /// the exact frame a dot-completion trigger fires: this frame's own
    /// `sync` call already ran earlier (`FoxGardenApp::ui`'s own ordering),
    /// *before* the keystroke that both landed the triggering `.` and
    /// called this method — so without an explicit flush right here, this
    /// request would race ahead of its own document's `didChange` on a
    /// single, strictly-ordered JSON-RPC stdin pipe, and the server would
    /// compute completions against content missing the just-typed `.`.
    pub fn request_completion(
        &mut self,
        doc: &mut Document,
        byte_offset: usize,
        trigger: CompletionTrigger,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let slot = self.slot_asked_by(doc)?;
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        let mut errors = Vec::new();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut errors) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let uri = file_uri(&doc.path).ok()?;
        let position = byte_to_utf16_position(&doc.buffer.to_string(), byte_offset);
        let params = lsp_types::CompletionParams {
            text_document_position: lsp_types::TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: Some(match trigger {
                CompletionTrigger::Character(ch) => lsp_types::CompletionContext {
                    trigger_kind: lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER,
                    trigger_character: Some(ch.to_string()),
                },
                CompletionTrigger::Typing => lsp_types::CompletionContext {
                    trigger_kind: lsp_types::CompletionTriggerKind::INVOKED,
                    trigger_character: None,
                },
                CompletionTrigger::MoreOfIncompleteList => lsp_types::CompletionContext {
                    trigger_kind: lsp_types::CompletionTriggerKind::TRIGGER_FOR_INCOMPLETE_COMPLETIONS,
                    trigger_character: None,
                },
            }),
        };
        session
            .send_request(Completion::METHOD, serde_json::to_value(params).ok()?)
            .ok()
    }

    /// Asks `doc`'s server for the rest of `item`, a completion item accepted
    /// in place of the word that follows `before_word` in the buffer: the
    /// import it did not send with the list. `take_resolved_completion` hands
    /// over the reply. Nothing is flushed first, since `item` belongs to the
    /// text the server already has.
    pub fn resolve_completion(&mut self, doc: &Document, item: &lsp_types::CompletionItem, before_word: &str) {
        let Some(Slot::Ready { session, resolves_completions: true, .. }) = self.slot_asked_by(doc) else {
            return;
        };
        let Ok(params) = serde_json::to_value(item) else { return };
        if let Ok(rx) = session.send_request(ResolveCompletionItem::METHOD, params) {
            self.pending_resolves.push(PendingResolve::new(&doc.path, before_word, rx));
        }
    }

    /// Stands in for a sent `resolve_completion`, for widget tests.
    #[cfg(test)]
    pub fn push_pending_resolve(&mut self, pending: PendingResolve) {
        self.pending_resolves.push(pending);
    }

    /// The edits of an item sent to `resolve_completion`, once they have
    /// arrived, applied to `text` (the buffer of the file at `path`). Another
    /// item's may have arrived too: ask again with the new text.
    pub fn take_resolved_completion(&mut self, path: &Path, text: &str) -> Option<ResolvedEdit> {
        self.pending_resolves.take_resolved(path, text)
    }

    /// Sends a `textDocument/hover` request at `byte_offset` in `doc` — same
    /// session-lookup/flush-then-send shape as `request_completion` above
    /// (including the same pre-request `sync_one_document` flush, for the
    /// same reason: whichever frame first hovers a just-edited position
    /// must not race ahead of that edit's own `didChange` on the session's
    /// single ordered stdin pipe), just a different LSP method and no
    /// completion-specific trigger context.
    pub fn request_hover(
        &mut self,
        doc: &mut Document,
        byte_offset: usize,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let slot = self.slot_asked_by(doc)?;
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        let mut errors = Vec::new();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut errors) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let uri = file_uri(&doc.path).ok()?;
        let position = byte_to_utf16_position(&doc.buffer.to_string(), byte_offset);
        let params = lsp_types::HoverParams {
            text_document_position_params: lsp_types::TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
        };
        session
            .send_request(HoverRequest::METHOD, serde_json::to_value(params).ok()?)
            .ok()
    }

    /// Asks what the call at `byte_offset` in `doc` takes
    /// (`textDocument/signatureHelp`). `None` when the server does not tell, or
    /// does not know the project yet.
    pub fn request_signature_help(
        &mut self,
        doc: &mut Document,
        byte_offset: usize,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        if !self.completion_server(doc).knows_the_project() {
            return None;
        }
        let slot = self.slot_asked_by(doc)?;
        if !matches!(slot, Slot::Ready { offers_signature_help: true, .. }) {
            return None;
        }
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut Vec::new()) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let params = lsp_types::SignatureHelpParams {
            context: None,
            text_document_position_params: lsp_types::TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: file_uri(&doc.path).ok()? },
                position: byte_to_utf16_position(&doc.buffer.to_string(), byte_offset),
            },
            work_done_progress_params: Default::default(),
        };
        session.send_request(lsp_types::request::SignatureHelpRequest::METHOD, serde_json::to_value(params).ok()?).ok()
    }

    /// Sends a `textDocument/definition` request at `byte_offset` in `doc` —
    /// same session-lookup/flush-then-send shape as `request_hover` above,
    /// just a different LSP method. `goto_definition::GotoDefinitionState`
    /// owns decoding the reply (`PLAN.md` Track 20 Phase 4).
    pub fn request_definition(
        &mut self,
        doc: &mut Document,
        byte_offset: usize,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let slot = self.slot_asked_by(doc)?;
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        let mut errors = Vec::new();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut errors) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let uri = file_uri(&doc.path).ok()?;
        let position = byte_to_utf16_position(&doc.buffer.to_string(), byte_offset);
        let params = lsp_types::GotoDefinitionParams {
            text_document_position_params: lsp_types::TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        session
            .send_request(GotoDefinition::METHOD, serde_json::to_value(params).ok()?)
            .ok()
    }

    /// Sends a `textDocument/references` request at `byte_offset` in
    /// `doc` — same session-lookup/flush-then-send shape as
    /// `request_definition` above, just a different LSP method and params
    /// type. `include_declaration: true` (`PLAN.md` Track 20 Phase 6): a
    /// symbol's own declaration is itself a legitimate "place this is
    /// used", and a real server's own reply list either includes or omits
    /// it consistently based on this flag rather than always including
    /// it, so it has to be requested explicitly to get a genuinely
    /// complete list. `references::FindReferencesState` owns decoding the
    /// reply.
    pub fn request_references(
        &mut self,
        doc: &mut Document,
        byte_offset: usize,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let slot = self.slot_asked_by(doc)?;
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        let mut errors = Vec::new();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut errors) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let uri = file_uri(&doc.path).ok()?;
        let position = byte_to_utf16_position(&doc.buffer.to_string(), byte_offset);
        let params = lsp_types::ReferenceParams {
            text_document_position: lsp_types::TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: lsp_types::ReferenceContext {
                include_declaration: true,
            },
        };
        session
            .send_request(References::METHOD, serde_json::to_value(params).ok()?)
            .ok()
    }

    /// Sends a `textDocument/rename` request at `byte_offset` in `doc`,
    /// asking the server to rename that symbol to `new_name` — same
    /// session-lookup/flush-then-send shape as `request_references`
    /// above, just a different LSP method and an extra plain-string
    /// argument. `crate::rename::RenameState` owns decoding the reply
    /// (an `Option<WorkspaceEdit>`) and actually applying it.
    pub fn request_rename(
        &mut self,
        doc: &mut Document,
        byte_offset: usize,
        new_name: &str,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let slot = self.slot_asked_by(doc)?;
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        let mut errors = Vec::new();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut errors) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let uri = file_uri(&doc.path).ok()?;
        let position = byte_to_utf16_position(&doc.buffer.to_string(), byte_offset);
        let params = lsp_types::RenameParams {
            text_document_position: lsp_types::TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri },
                position,
            },
            new_name: new_name.to_string(),
            work_done_progress_params: Default::default(),
        };
        session
            .send_request(Rename::METHOD, serde_json::to_value(params).ok()?)
            .ok()
    }

    /// Asks for `doc` formatted (`textDocument/formatting`), indented as
    /// `indent` says. `None` when no server that formats is up for it.
    pub fn request_formatting(
        &mut self,
        doc: &mut Document,
        indent: IndentSettings,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let slot = self.slot_asked_by(doc)?;
        if !matches!(slot, Slot::Ready { offers_formatting: true, .. }) {
            return None;
        }
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut Vec::new()) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let params = lsp_types::DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: file_uri(&doc.path).ok()? },
            options: lsp_types::FormattingOptions {
                tab_size: indent.width as u32,
                insert_spaces: !indent.use_tabs,
                // The HTML server takes away the one there is, which saving
                // puts back.
                insert_final_newline: Some(doc.buffer.to_string().ends_with('\n')),
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        };
        session.send_request(lsp_types::request::Formatting::METHOD, serde_json::to_value(params).ok()?).ok()
    }

    /// What wakes the editor for something that takes the place of a server's answer.
    pub fn waker(&self) -> Option<crate::lsp_client::Waker> {
        self.wake.clone()
    }

    /// Whether a language server that is up and running answers for `doc`'s
    /// language — the condition under which a quick fix can ever be offered
    /// on one of its lines. Two map lookups, cheap enough to ask every frame.
    pub fn serves(&self, doc: &Document) -> bool {
        self.slot_of(doc).is_some_and(|slot| matches!(slot, Slot::Ready { .. }))
    }

    /// How far `doc`'s server is on its way to answering
    /// `request_completion`. Two map lookups and a path prefix, cheap enough
    /// for every frame a popup is open.
    pub fn completion_server(&self, doc: &Document) -> CompletionServer {
        match self.slot_of(doc) {
            Some(Slot::Starting(RunningSession { config, .. })) if serves_path(config, &doc.path) => CompletionServer::Starting,
            Some(Slot::Ready { config, status_message, service_ready, .. }) if serves_path(config, &doc.path) => {
                if *service_ready {
                    CompletionServer::ProjectReady
                } else if status_message.is_some() {
                    CompletionServer::Importing
                } else {
                    CompletionServer::Ready
                }
            }
            _ => CompletionServer::Absent,
        }
    }

    /// Sends a `textDocument/codeAction` request for `diagnostic`'s own
    /// range in `doc` — same session-lookup/flush-then-send shape as
    /// `request_rename` above. `context.diagnostics` carries `diagnostic`
    /// reconstructed as a real `lsp_types::Diagnostic`: this app's own
    /// `fg_core::Diagnostic` only keeps range/severity/message (not
    /// `code`/`source`/`related_information`), which is what every quick
    /// fix observed in practice keys off; a server that needs the fuller
    /// shape to propose a fix would need those retained too, not attempted
    /// here (`PLAN.md` Track 15 Phase 1's own stated scope).
    /// `widgets::editor::code_action::CodeActionGutter` owns decoding the
    /// reply and offering it.
    pub fn request_code_action(
        &mut self,
        doc: &mut Document,
        diagnostic: &Diagnostic,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let slot = self.slot_asked_by(doc)?;
        let lang_id = doc.language.map(|l| l.id()).unwrap_or("");
        let display_name = slot_display_name(slot).to_string();
        let mut errors = Vec::new();
        if !sync_one_document(slot, lang_id, &display_name, doc, &mut errors) {
            return None;
        }
        let Slot::Ready { session, .. } = slot else { return None };
        let uri = file_uri(&doc.path).ok()?;
        let text = doc.buffer.to_string();
        let range = lsp_types::Range {
            start: byte_to_utf16_position(&text, diagnostic.range.start),
            end: byte_to_utf16_position(&text, diagnostic.range.end),
        };
        let lsp_diagnostic = lsp_types::Diagnostic {
            range,
            severity: Some(match diagnostic.severity {
                Severity::Error => lsp_types::DiagnosticSeverity::ERROR,
                Severity::Warning => lsp_types::DiagnosticSeverity::WARNING,
            }),
            message: diagnostic.message.clone(),
            ..Default::default()
        };
        let lsp_diagnostic = match &diagnostic.server {
            Some(server) => with_server_fields(lsp_diagnostic, server),
            None => lsp_diagnostic,
        };
        let params = lsp_types::CodeActionParams {
            text_document: TextDocumentIdentifier { uri },
            range,
            context: lsp_types::CodeActionContext {
                diagnostics: vec![lsp_diagnostic],
                only: None,
                trigger_kind: None,
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        session
            .send_request(CodeActionRequest::METHOD, serde_json::to_value(params).ok()?)
            .ok()
    }

    /// What the documents under `scheme` are like, when a server
    /// answers for that scheme — a definition pointing at one names no file
    /// on disk, so its text has to be fetched with `request_virtual_document`.
    pub fn virtual_documents_of(&self, scheme: &str) -> Option<VirtualDocuments> {
        self.virtual_documents.get(scheme).map(|route| route.documents.clone())
    }

    /// Asks the server that serves `uri`'s scheme for the document's text
    /// (`VirtualDocuments::request_method`). `None` whenever no server serves
    /// the scheme or its session isn't `Ready` — same best-effort degrade
    /// every other LSP path here already has.
    pub fn request_virtual_document(&mut self, uri: &str) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let scheme = uri.split_once(':')?.0;
        let route = self.virtual_documents.get(scheme)?;
        // The one that named it knows the project it is a dependency of.
        let key = self.last_asked.get(&route.server_id).unwrap_or(&route.server_id);
        let Slot::Ready { session, .. } = self.servers.get_mut(key)? else {
            return None;
        };
        session.send_request(&route.documents.request_method, json!({ "uri": uri })).ok()
    }

    /// Starts the server of `language_id` at the next `sync`, if it does not
    /// run, to debug the project at `root`: the program in `file`, where that is
    /// known.
    pub fn start_to_debug(&mut self, language_id: &str, root: &Path, file: Option<&Path>) {
        let (language, root) = (language_id.to_string(), root.to_path_buf());
        self.debugging = Some(Debugged { language, root, file: file.map(Path::to_path_buf) });
    }

    pub fn debug_server(&self, language_id: &str) -> DebugServer {
        let Some(id) = self.lang_to_server.get(language_id) else { return DebugServer::Absent(Missing::NotInstalled) };
        match self.servers.get(self.debug_key(id)) {
            Some(Slot::Ready { .. }) => DebugServer::Ready,
            Some(Slot::Starting(_)) => DebugServer::Starting,
            Some(Slot::Failed { .. }) => DebugServer::Absent(Missing::Failed),
            None | Some(Slot::Empty) => match self.startable.get(id) {
                Some(Ok(())) => DebugServer::Stopped,
                Some(Err(missing)) => DebugServer::Absent(*missing),
                None => DebugServer::Absent(Missing::NotInstalled),
            },
        }
    }

    /// Has the server of `language_id` run `command`; `None` when it is not
    /// ready. A server that does not know it, as one without its debug plugin,
    /// answers with an error of its own.
    pub fn request_command(
        &mut self,
        language_id: &str,
        command: &fg_extension::ServerCommand,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let key = self.debug_key(self.lang_to_server.get(language_id)?).to_string();
        let Slot::Ready { session, .. } = self.servers.get_mut(&key)? else {
            return None;
        };
        let params = lsp_types::ExecuteCommandParams {
            command: command.command.clone(),
            arguments: command.arguments.iter().filter_map(|json| serde_json::from_str(json).ok()).collect(),
            work_done_progress_params: Default::default(),
        };
        session
            .send_request(ExecuteCommand::METHOD, serde_json::to_value(params).ok()?)
            .ok()
    }
}

/// Whether `initialize`'s reply offers `completionItem/resolve`.
pub(super) fn resolves_completions(initialize_result: &serde_json::Value) -> bool {
    initialize_result.pointer("/capabilities/completionProvider/resolveProvider") == Some(&serde_json::Value::Bool(true))
}

/// Whether `initialize`'s reply offers what the capability `provider` stands for.
pub(super) fn offers(initialize_result: &serde_json::Value, provider: &str) -> bool {
    initialize_result["capabilities"].get(provider).is_some_and(|offered| !matches!(offered, serde_json::Value::Null | serde_json::Value::Bool(false)))
}
