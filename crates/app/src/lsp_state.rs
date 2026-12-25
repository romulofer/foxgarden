//! App-owned lifecycle for language servers registered via the extension
//! model (`fg_extension::Registry`).
//!
//! `lsp_client` intentionally knows only how to speak JSON-RPC to one child
//! process. This module decides *whether* a process should exist for the
//! current project and keeps every wait/poll non-blocking, so an unavailable
//! or slow server never joins the editor's input-to-pixels path.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fg_core::{Diagnostic, Document, Severity};
use fg_extension::{Registry, ServerStartContext};
use serde_json::{self, json};
use lsp_types::notification::Notification as _;
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument, PublishDiagnostics,
};
use lsp_types::request::Request as _;
use lsp_types::request::{
    CodeActionRequest, Completion, ExecuteCommand, ResolveCompletionItem, GotoDefinition, HoverRequest, References, Rename,
    WorkspaceDiagnosticRefresh,
};
use lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams, InitializeParams,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem, Uri, WorkspaceFolder,
};

use crate::file_watch::ChangedFiles;
use crate::completion_resolve::{PendingResolve, PendingResolves, ResolvedEdit};
use crate::lsp_client::{LspSession, ResponseError, Waker};
use crate::lsp_settings::LspSettings;
use crate::style::indent::IndentSettings;

mod file_watchers;
mod project_problems;
mod pull_diagnostics;
use file_watchers::FileWatchers;
pub use project_problems::{FileProblem, ProjectProblems};
use pull_diagnostics::PullDiagnostics;

fn slot_display_name(slot: &Slot) -> &str {
    match slot {
        Slot::Starting(running) => &running.config.display_name,
        Slot::Ready { config, .. } => &config.display_name,
        Slot::Failed { config } => &config.display_name,
        Slot::Empty => "",
    }
}

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);


#[derive(Clone, PartialEq, Eq)]
struct SessionConfig {
    root: PathBuf,
    /// `root` with symlinks resolved. Every URI a server sends back is
    /// canonical (`file_uri` canonicalizes too), so a document opened from
    /// one can carry this form instead of `root`'s; see `serves_path`.
    canonical_root: PathBuf,
    binary: PathBuf,
    args: Vec<String>,
    /// Pre-built `initializationOptions` JSON string from the extension.
    initialization_options: Option<String>,
    /// Opaque key from the extension — any change triggers a session restart.
    restart_key: String,
    /// Human-readable name for error messages and the status bar.
    display_name: String,
    /// Language ids this server handles, for document filtering.
    language_ids: Vec<String>,
}

struct RunningSession {
    config: SessionConfig,
    session: LspSession,
    initialize_rx: Receiver<Result<serde_json::Value, ResponseError>>,
}

struct RetiringSession {
    session: LspSession,
    shutdown_rx: Receiver<Result<serde_json::Value, ResponseError>>,
    started: Instant,
}

#[derive(Default)]
enum Slot {
    #[default]
    Empty,
    Starting(RunningSession),
    Ready {
        config: SessionConfig,
        session: LspSession,
        /// Every document this session has been sent a `didOpen` for,
        /// mapped to the exact text the server currently believes it has.
        /// Keeping that copy is what makes incremental `didChange` possible
        /// (`incremental_change` diffs against it); it costs one extra copy
        /// per open document, which the previous full-text sync was already
        /// allocating on *every* keystroke anyway.
        open_documents: HashMap<PathBuf, String>,
        /// What the server said it wants in its own `initialize` reply.
        /// A server that asks for `Full` still gets whole-document
        /// `didChange`s — sending it ranges it never agreed to parse would
        /// silently corrupt its copy of the file.
        sync_kind: lsp_types::TextDocumentSyncKind,
        save: SaveNotice,
        /// Whether the server answers `completionItem/resolve`.
        resolves_completions: bool,
        /// Whether the server answers `textDocument/signatureHelp`.
        offers_signature_help: bool,
        /// Whether the server answers `textDocument/formatting`.
        offers_formatting: bool,
        /// For a server that gives diagnostics only when asked.
        pull_diagnostics: Option<Box<PullDiagnostics>>,
        /// The files the server asked to be told about when they change on
        /// disk (`files_changed_on_disk`).
        file_watchers: FileWatchers,
        /// The most recent `language/status` message jdt.ls sent since its
        /// `initialize` response landed, if any — `None` once a
        /// `"ServiceReady"` status arrives (the project import this
        /// message tracks is actually done by then) or for a server (every
        /// `ServiceKind::Kotlin` session) that never sends this jdt.ls-only
        /// notification at all.
        ///
        /// This is the gap `starting_servers` alone leaves: this app's own
        /// handshake (`initialize` request/response) finishes in a couple
        /// of seconds regardless of project size, well before jdt.ls's own
        /// project import does — on a real multi-module Maven reactor that
        /// import alone measured 24s (a real ~40-module Maven reactor).
        /// Once `initialize` answers, this `Slot` is already `Ready`
        /// (correctly — `didOpen`/requests are legal to send), so without
        /// this field the status bar's "Starting…" line simply vanishes for
        /// however long that import keeps running with nothing anywhere
        /// to say completions/diagnostics are about to be wrong or empty.
        status_message: Option<String>,
        /// Whether `"ServiceReady"` came. jdt.ls reports its progress from
        /// another thread, so a last `"Starting"` often arrives after it, and
        /// nothing would ever clear that one.
        service_ready: bool,
    },
    Failed {
        config: SessionConfig,
    },
}

/// Where a URI scheme's documents come from: which server, which request,
/// and the extension their text is saved under.
struct VirtualDocumentRoute {
    server_id: String,
    method: String,
    file_extension: String,
}

/// One session per registered server for FoxGarden's one project.
/// Failed configurations stay failed until their project/binary setting
/// changes, preventing an invalid executable from being spawned every frame.
#[derive(Default)]
pub struct LspState {
    /// Keyed by the server's registered id (e.g. `"jdtls"`).
    servers: HashMap<String, Slot>,
    retiring: Vec<RetiringSession>,
    runtime_release: RuntimeReleaseCache,
    server_root: ServerRootCache,
    /// Maps language id → server id, rebuilt each `sync` call.
    lang_to_server: HashMap<String, String>,
    /// URI scheme → the server that serves it, rebuilt each `sync` call.
    virtual_documents: HashMap<String, VirtualDocumentRoute>,
    /// The accepted completion items whose import is still to come.
    pending_resolves: PendingResolves,
    /// What the servers published, for the files no tab has open.
    problems: ProjectProblems,
    /// The language whose server debugs the project last debugged, and that
    /// project's root: it runs without a tab in its language too, and stays for
    /// the next session.
    debugging: Option<(String, PathBuf)>,
    /// The servers that are turned on and have a program to run, needed or not,
    /// as of the last `sync`.
    startable: HashSet<String>,
}

/// How far the server of a debug adapter is on its way
/// (`LspState::debug_server`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugServer {
    /// None can run: it is not installed, turned off or failed.
    Absent,
    /// None runs yet, but one can.
    Stopped,
    Starting,
    Ready,
}

/// Why a `textDocument/completion` request is sent (its `CompletionContext`).
#[derive(Debug, Clone, Copy)]
pub enum CompletionTrigger<'a> {
    /// A trigger character was just typed (`.`).
    Character(&'a str),
    /// A word is being typed, or Ctrl+Space was pressed.
    Typing,
    /// The previous reply was incomplete and more of the word has been
    /// typed since.
    MoreOfIncompleteList,
}

/// How far a document's server is on its way to answering completion requests
/// (`LspState::completion_server`). A later state can answer what an earlier
/// one could not, which is when an open popup asks again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CompletionServer {
    /// None runs for the document, nor is about to.
    Absent,
    /// It takes no request yet.
    Starting,
    /// It answers, but what it says of the project's libraries may be missing.
    Importing,
    /// It answers, and has said nothing about its project.
    Ready,
    /// It answers, and said that its project is imported.
    ProjectReady,
}

impl CompletionServer {
    /// Whether it tells of the project's types and its libraries'.
    pub fn knows_the_project(self) -> bool {
        self >= Self::Ready
    }

    /// Whether its answers are still to get better.
    pub fn is_on_its_way(self) -> bool {
        matches!(self, Self::Starting | Self::Importing)
    }
}

impl LspState {
    /// Reconciles the desired sessions with the open project/documents and
    /// advances every non-blocking handshake/shutdown poll. Returned strings
    /// are one-shot lifecycle failures suitable for the app's existing error
    /// modal; no error is returned repeatedly for an unchanged bad setting.
    pub fn sync(
        &mut self,
        settings: &LspSettings,
        project_root: Option<&Path>,
        documents: &mut [Document],
        registry: &Registry,
        wake: &Waker,
    ) -> Vec<String> {
        let mut errors = self.poll_retiring();

        // Rebuild the language → server_id cache used by request methods.
        self.lang_to_server.clear();
        self.startable.clear();
        self.virtual_documents.clear();
        for server in registry.language_servers() {
            if let Some(documents) = &server.virtual_documents {
                self.virtual_documents.insert(
                    documents.uri_scheme.clone(),
                    VirtualDocumentRoute {
                        server_id: server.id.clone(),
                        method: documents.request_method.clone(),
                        file_extension: documents.file_extension.clone(),
                    },
                );
            }
            for lang_id in &server.language_ids {
                self.lang_to_server.insert(lang_id.clone(), server.id.clone());
            }
        }

        if let Some(root) = project_root {
            self.server_root.refresh(root, registry);
        }
        let installed_runtimes = registry.installed_runtimes();

        for server in registry.language_servers() {
            let root = project_root.and_then(|_| self.server_root.roots.get(&server.id));
            // A document outside the server's root is none of its business,
            // so it does not start it either.
            let needed = documents.iter().any(|doc| {
                doc.language.is_some_and(|lang| server.language_ids.iter().any(|id| id == lang.id()))
                    && root.is_none_or(|(root, canonical)| doc.path.starts_with(root) || doc.path.starts_with(canonical))
            }) || self
                .debugging
                .as_ref()
                .is_some_and(|(language, debugged)| server.language_ids.contains(language) && project_root == Some(debugged));
            let runtime_release = project_root.and_then(|root| self.runtime_release.release_for(root, registry));
            let ctx = ServerStartContext {
                configured_binary: settings.binary_for(&server.id).to_string(),
                runtime_home: settings.runtime_home_for(&server.id).to_string(),
                runtime_release,
                installed_runtimes: installed_runtimes.clone(),
                project_root: project_root.map(Path::to_path_buf),
            };
            if can_start(server, settings, &ctx) {
                self.startable.insert(server.id.clone());
            }
            let config = desired_config(server, settings, root.map(|(root, _)| root.as_path()), needed, registry, ctx)
                .map(|config| SessionConfig {
                    canonical_root: root.map_or_else(|| config.root.clone(), |(_, canonical)| canonical.clone()),
                    ..config
                });
            let slot = self.servers.entry(server.id.clone()).or_default();
            reconcile_slot(slot, config, &server.id, server.display_name.as_str(), &mut self.retiring, &mut errors, wake);
            sync_documents(slot, &server.language_ids, server.display_name.as_str(), documents, &mut errors);
            let mut published = Vec::new();
            apply_server_messages(slot, server.display_name.as_str(), project_root, documents, &mut errors, &mut published);
            if !matches!(slot, Slot::Ready { .. }) {
                self.problems.forget_server(&server.id);
            }
            for (path, problems) in published {
                self.problems.set(&server.id, path, problems);
            }
            if let Slot::Ready { session, open_documents, pull_diagnostics: Some(pull), .. } = slot {
                pull.poll(session, project_root, documents, |path| open_documents.contains_key(path));
            }
        }
        errors
    }

    /// Tells each server which files changed on disk: those its watchers
    /// match (`client/registerCapability`, jdt.ls's sources and build files),
    /// and every one to a server that gives diagnostics only when asked. Such
    /// a server reads the files no tab has open once and keeps them, so
    /// without this an error fixed or caused by one shows only at the next
    /// edit; it answers with `workspace/diagnostic/refresh`. Documents the
    /// server was sent are left out: their text is the editor's.
    pub fn files_changed_on_disk(&mut self, changed: &ChangedFiles) {
        if changed.is_empty() {
            return;
        }
        // Whether each path still exists, asked once for every server.
        let kinds: Vec<(&PathBuf, lsp_types::FileChangeType)> = changed
            .iter()
            .map(|(path, created)| {
                let typ = match (path.exists(), created) {
                    (false, _) => lsp_types::FileChangeType::DELETED,
                    (true, true) => lsp_types::FileChangeType::CREATED,
                    (true, false) => lsp_types::FileChangeType::CHANGED,
                };
                (path, typ)
            })
            .collect();
        for (server_id, slot) in &mut self.servers {
            let Slot::Ready { config, session, open_documents, pull_diagnostics, file_watchers, .. } = slot else {
                continue;
            };
            // What a server said of a file that is gone, or that changed
            // without it being told, no longer holds.
            for (path, typ) in &kinds {
                if !open_documents.contains_key(*path)
                    && (*typ == lsp_types::FileChangeType::DELETED || !file_watchers.wants(path, *typ))
                {
                    self.problems.forget_path(server_id, path);
                }
            }
            let changes: Vec<lsp_types::FileEvent> = kinds
                .iter()
                .filter(|(path, typ)| {
                    serves_path(config, path)
                        && !open_documents.contains_key(*path)
                        && (pull_diagnostics.is_some() || file_watchers.wants(path, *typ))
                })
                .filter_map(|(path, typ)| Some(lsp_types::FileEvent::new(changed_file_uri(path)?, *typ)))
                .collect();
            if changes.is_empty() {
                continue;
            }
            let params = serde_json::to_value(lsp_types::DidChangeWatchedFilesParams { changes })
                .expect("DidChangeWatchedFilesParams always serializes");
            // A server that has exited is reported where its slot is synced.
            let _ = session.send_notification(DidChangeWatchedFiles::METHOD, params);
        }
    }

    /// Where each server is rooted, for the project tree to mark and offer
    /// (`TECHNICAL_DEBT.md` #30), and the problems it marks files for.
    pub fn tree_marks(&mut self, project_root: &Path, registry: &Registry) -> (&ServerRoots, &ProjectProblems) {
        self.server_root.refresh(project_root, registry);
        (&self.server_root.view, &self.problems)
    }

    pub fn problems(&self) -> &ProjectProblems {
        &self.problems
    }

    /// Applies `change` to the servers' roots, saved in the project's
    /// `.foxgarden/project.json`. The next `sync` restarts every server whose
    /// root moved, since the root is part of its configuration.
    pub fn set_server_root(&mut self, project_root: &Path, change: &ServerRootChange) -> std::io::Result<()> {
        let mut config = fg_core::load_project_config(project_root);
        match change {
            ServerRootChange::All(folder) => {
                config.language_server_root = fg_core::relative_language_server_root(project_root, folder);
            }
            ServerRootChange::One { server, folder } => match fg_core::relative_language_server_root(project_root, folder) {
                Some(relative) => {
                    config.language_server_roots.insert(server.clone(), relative);
                }
                None => {
                    config.language_server_roots.remove(server);
                }
            },
            ServerRootChange::Reset(folder) => {
                if config.language_server_root(project_root) == *folder {
                    config.language_server_root = None;
                }
                let rooted_there: Vec<String> = config
                    .language_server_roots
                    .keys()
                    .filter(|id| config.language_server_root_for(project_root, id) == *folder)
                    .cloned()
                    .collect();
                for id in rooted_there {
                    config.language_server_roots.remove(&id);
                }
            }
        }
        fg_core::save_project_config(project_root, &config)?;
        self.server_root.forget();
        Ok(())
    }

    /// The display names of every server whose `initialize` handshake is
    /// still in flight, for the status bar to report.
    pub fn starting_servers(&self) -> Vec<String> {
        self.servers
            .values()
            .filter_map(|slot| match slot {
                Slot::Starting(running) => Some(running.config.display_name.clone()),
                _ => None,
            })
            .collect()
    }

    /// The display name plus latest `language/status` message of every
    /// `Ready` server still importing its project, for the status bar to
    /// report.
    pub fn indexing_servers(&self) -> Vec<(String, String)> {
        self.servers
            .values()
            .filter_map(|slot| match slot {
                Slot::Ready {
                    config,
                    status_message: Some(message),
                    ..
                } => Some((config.display_name.clone(), message.clone())),
                _ => None,
            })
            .collect()
    }

    /// Whether anything here is still waiting on a background reply — a
    /// handshake in flight, or a shutdown awaiting its response. Both are
    /// bounded waits on a reply that may never come (a server that dies
    /// mid-handshake sends nothing at all), so they keep polling on a timer.
    ///
    /// A `Ready` slot deliberately does *not* count, even though its server
    /// can publish diagnostics unprompted at any time: those arrive on the
    /// reader thread, which wakes the event loop itself via the
    /// `lsp_client::Waker` every session is spawned with. Counting `Ready`
    /// here instead meant a single idle-but-alive language server pinned the
    /// whole app to a permanent 5/second repaint that never settled — one
    /// open Java file was enough to keep it awake indefinitely with nothing
    /// in flight and no input.
    pub fn wants_repaint(&self) -> bool {
        fn slot_pending(slot: &Slot) -> bool {
            matches!(slot, Slot::Starting(_))
        }
        self.servers.values().any(slot_pending) || !self.retiring.is_empty()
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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
        let server = doc.language.and_then(|lang| self.lang_to_server.get(lang.id()));
        let Some(Slot::Ready { session, resolves_completions: true, .. }) = server.and_then(|id| self.servers.get_mut(id)) else {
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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

    /// Whether a language server that is up and running answers for `doc`'s
    /// language — the condition under which a quick fix can ever be offered
    /// on one of its lines. Two map lookups, cheap enough to ask every frame.
    pub fn serves(&self, doc: &Document) -> bool {
        doc.language
            .and_then(|lang| self.lang_to_server.get(lang.id()))
            .and_then(|server_id| self.servers.get(server_id))
            .is_some_and(|slot| matches!(slot, Slot::Ready { .. }))
    }

    /// How far `doc`'s server is on its way to answering
    /// `request_completion`. Two map lookups and a path prefix, cheap enough
    /// for every frame a popup is open.
    pub fn completion_server(&self, doc: &Document) -> CompletionServer {
        let slot = doc
            .language
            .and_then(|lang| self.lang_to_server.get(lang.id()))
            .and_then(|server_id| self.servers.get(server_id));
        match slot {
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
        let server_id = doc.language.and_then(|lang| self.lang_to_server.get(lang.id())).cloned()?;
        let slot = self.servers.get_mut(&server_id)?;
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

    /// The file extension for documents under `scheme`, when a server
    /// answers for that scheme — a definition pointing at one names no file
    /// on disk, so its text has to be fetched with `request_virtual_document`.
    pub fn virtual_document_extension(&self, scheme: &str) -> Option<String> {
        self.virtual_documents.get(scheme).map(|route| route.file_extension.clone())
    }

    /// Asks the server that serves `uri`'s scheme for the document's text
    /// (`VirtualDocuments::request_method`). `None` whenever no server serves
    /// the scheme or its session isn't `Ready` — same best-effort degrade
    /// every other LSP path here already has.
    pub fn request_virtual_document(&mut self, uri: &str) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let scheme = uri.split_once(':')?.0;
        let route = self.virtual_documents.get(scheme)?;
        let Slot::Ready { session, .. } = self.servers.get_mut(&route.server_id)? else {
            return None;
        };
        session.send_request(&route.method, json!({ "uri": uri })).ok()
    }

    /// Starts the server of `language_id` at the next `sync`, if it does not
    /// run, to debug the project at `root`.
    pub fn start_to_debug(&mut self, language_id: &str, root: &Path) {
        self.debugging = Some((language_id.to_string(), root.to_path_buf()));
    }

    pub fn debug_server(&self, language_id: &str) -> DebugServer {
        let Some(id) = self.lang_to_server.get(language_id) else { return DebugServer::Absent };
        match self.servers.get(id) {
            Some(Slot::Ready { .. }) => DebugServer::Ready,
            Some(Slot::Starting(_)) => DebugServer::Starting,
            None | Some(Slot::Empty) if self.startable.contains(id) => DebugServer::Stopped,
            None | Some(Slot::Empty | Slot::Failed { .. }) => DebugServer::Absent,
        }
    }

    /// Runs `command` (`DebugAdapterStart::LanguageServer`) on the
    /// server of `language_id` — a workspace command the server's debug
    /// plugin registers, not a real LSP method. It starts the plugin's own
    /// DAP server inside the running server and answers with the TCP port
    /// it's listening on. No document/byte-offset to flush first (unlike
    /// every `request_*` above); it just needs the session `Ready`. A
    /// server without the plugin answers with its own "unknown command"
    /// error, a real inspectable message rather than a client-side guess.
    pub fn request_start_debug_session(
        &mut self,
        language_id: &str,
        command: &str,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        self.request_command(language_id, &fg_extension::ServerCommand { command: command.to_string(), arguments: Vec::new() })
    }

    /// Has the server of `language_id` run `command`; `None` when it is not
    /// ready.
    pub fn request_command(
        &mut self,
        language_id: &str,
        command: &fg_extension::ServerCommand,
    ) -> Option<Receiver<Result<serde_json::Value, ResponseError>>> {
        let server_id = self.lang_to_server.get(language_id).cloned()?;
        let Slot::Ready { session, .. } = self.servers.get_mut(&server_id)? else {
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

    fn poll_retiring(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        self.retiring
            .retain_mut(|retiring| match retiring.shutdown_rx.try_recv() {
                Ok(Ok(_)) => {
                    let _ = retiring.session.exit();
                    false
                }
                Ok(Err(error)) => {
                    errors.push(format!("language server rejected shutdown: {}", error.message));
                    false
                }
                Err(TryRecvError::Disconnected) => false,
                Err(TryRecvError::Empty) if retiring.started.elapsed() >= SHUTDOWN_TIMEOUT => false,
                Err(TryRecvError::Empty) => true,
            });
        errors
    }
}

impl Drop for LspState {
    fn drop(&mut self) {
        for slot in self.servers.values_mut() {
            retire_slot(std::mem::take(slot), &mut self.retiring);
        }
        // App shutdown cannot rely on another UI frame to receive shutdown
        // responses. `LspSession::Drop` kills whatever remains as the
        // bounded fallback documented by the Phase 1 plan.
    }
}

/// The project's declared runtime release, remembered between frames.
/// `LspState::sync` runs every frame and a config is rebuilt each time, but
/// the answer only changes when a build file does — so it's re-read on a
/// new project root and otherwise at most once every `RECHECK_AFTER`,
/// which picks up an edited `pom.xml` without stat-ing four paths per frame.
#[derive(Default)]
struct RuntimeReleaseCache {
    root: Option<PathBuf>,
    release: Option<u32>,
    checked: Option<Instant>,
}

impl RuntimeReleaseCache {
    const RECHECK_AFTER: Duration = Duration::from_secs(2);

    fn release_for(&mut self, root: &Path, registry: &Registry) -> Option<u32> {
        let stale =
            self.root.as_deref() != Some(root) || self.checked.is_none_or(|at| at.elapsed() >= Self::RECHECK_AFTER);
        if stale {
            self.root = Some(root.to_path_buf());
            self.release = registry.project_release(root).map(|found| found.major);
            self.checked = Some(Instant::now());
        }
        self.release
    }
}

/// A change the project tree asks for (`LspState::set_server_root`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerRootChange {
    /// Every server without a root of its own to this folder.
    All(PathBuf),
    /// The server with this id to this folder, whatever the others use.
    One { server: String, folder: PathBuf },
    /// Every server rooted at this folder back to where the others are: the
    /// shared root if this was not it, else the project root.
    Reset(PathBuf),
}

/// Where the registered servers are rooted, for the project tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerRoots {
    /// The root shared by every server without one of its own, when not the
    /// project root.
    pub shared: Option<PathBuf>,
    /// Every registered server, by display name.
    pub servers: Vec<ServerRoot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerRoot {
    pub id: String,
    pub name: String,
    /// The folder it is rooted at, when not the project root.
    pub root: Option<PathBuf>,
}

impl ServerRoots {
    /// The names of the servers rooted at `folder`.
    pub fn servers_at<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a str> + 'a {
        self.servers
            .iter()
            .filter(move |server| server.root.as_deref() == Some(folder))
            .map(|server| server.name.as_str())
    }

    /// Whether some server is rooted at `folder`, or every server without a
    /// root of its own would be.
    pub fn is_root(&self, folder: &Path) -> bool {
        self.shared.as_deref() == Some(folder) || self.servers_at(folder).next().is_some()
    }

    /// Whether every server is rooted at `folder`.
    pub fn all_at(&self, folder: &Path) -> bool {
        !self.servers.is_empty() && self.servers.iter().all(|server| server.root.as_deref() == Some(folder))
    }
}

/// Each server's root for the open project, read from its
/// `.foxgarden/project.json` once per project rather than every frame.
#[derive(Default)]
struct ServerRootCache {
    project: Option<PathBuf>,
    /// By server id: the root, and the root with symlinks resolved.
    roots: HashMap<String, (PathBuf, PathBuf)>,
    view: ServerRoots,
}

impl ServerRootCache {
    fn refresh(&mut self, project_root: &Path, registry: &Registry) {
        if self.project.as_deref() == Some(project_root) {
            return;
        }
        let config = fg_core::load_project_config(project_root);
        self.roots.clear();
        let mut servers = Vec::new();
        for server in registry.language_servers() {
            let root = config.language_server_root_for(project_root, &server.id);
            let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
            servers.push(ServerRoot {
                id: server.id.clone(),
                name: server.display_name.clone(),
                root: (root != project_root).then(|| root.clone()),
            });
            self.roots.insert(server.id.clone(), (root, canonical));
        }
        servers.sort_by(|a, b| a.name.cmp(&b.name));
        let shared = config.language_server_root(project_root);
        self.view = ServerRoots {
            shared: (shared != project_root).then_some(shared),
            servers,
        };
        self.project = Some(project_root.to_path_buf());
    }

    fn forget(&mut self) {
        self.project = None;
    }
}

/// Whether `server` is turned on and has a program to run. One with no configured
/// path starts from the `binary_name` it declares, looked up on `PATH`; one that
/// declares none (the JVM ones, which are installed) waits for a path.
fn can_start(server: &fg_extension::LanguageServerContribution, settings: &LspSettings, ctx: &ServerStartContext) -> bool {
    settings.enabled && !(ctx.configured_binary.trim().is_empty() && server.binary_name.is_empty())
}

fn desired_config(
    server: &fg_extension::LanguageServerContribution,
    settings: &LspSettings,
    root: Option<&Path>,
    needed: bool,
    registry: &Registry,
    ctx: ServerStartContext,
) -> Option<SessionConfig> {
    if !needed || !can_start(server, settings, &ctx) {
        return None;
    }
    let root = root?;
    let resolved = match registry.resolve_server_start(&server.id, &ctx)? {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {e}", server.display_name);
            return None;
        }
    };
    Some(SessionConfig {
        root: root.to_path_buf(),
        canonical_root: root.to_path_buf(),
        binary: resolved.binary,
        args: resolved.args,
        initialization_options: resolved.initialization_options,
        restart_key: resolved.restart_key,
        display_name: server.display_name.clone(),
        language_ids: server.language_ids.clone(),
    })
}

fn reconcile_slot(
    slot: &mut Slot,
    desired: Option<SessionConfig>,
    server_id: &str,
    display_name: &str,
    retiring: &mut Vec<RetiringSession>,
    errors: &mut Vec<String>,
    wake: &Waker,
) {
    if !slot_matches(slot, desired.as_ref()) {
        retire_slot(std::mem::take(slot), retiring);
    }
    if !matches!(slot, Slot::Empty) {
        poll_slot(slot, errors);
        return;
    }
    let Some(config) = desired else { return };
    match start_session(server_id, display_name, config.clone(), wake) {
        Ok(starting) => *slot = Slot::Starting(starting),
        Err(message) => {
            errors.push(message.clone());
            *slot = Slot::Failed { config };
        }
    }
}

fn slot_matches(slot: &Slot, desired: Option<&SessionConfig>) -> bool {
    match (slot, desired) {
        (Slot::Empty, None) => true,
        (Slot::Starting(running), Some(config)) => configs_equivalent(&running.config, config),
        (Slot::Ready { config: existing, .. }, Some(config)) => configs_equivalent(existing, config),
        (Slot::Failed { config: existing, .. }, Some(config)) => configs_equivalent(existing, config),
        _ => false,
    }
}

fn configs_equivalent(a: &SessionConfig, b: &SessionConfig) -> bool {
    a.root == b.root
        && a.binary == b.binary
        && a.args == b.args
        && a.restart_key == b.restart_key
        && a.initialization_options == b.initialization_options
}

fn poll_slot(slot: &mut Slot, errors: &mut Vec<String>) {
    match slot {
        Slot::Starting(running) => match running.initialize_rx.try_recv() {
            Ok(Ok(result)) => {
                let sync_kind = advertised_sync_kind(&result);
                let save = SaveNotice::wanted_by(&result);
                let resolves_completions = resolves_completions(&result);
                let offers_signature_help = offers(&result, "signatureHelpProvider");
                let offers_formatting = offers(&result, "documentFormattingProvider");
                let pull_diagnostics = PullDiagnostics::offered_by(&result).map(Box::new);
                if let Err(error) = running.session.initialized() {
                    let config = running.config.clone();
                    let message = format!("failed to finish {} initialization: {error}", config.display_name);
                    errors.push(message.clone());
                    *slot = Slot::Failed { config };
                } else {
                    let running = std::mem::replace(slot, Slot::Empty);
                    let Slot::Starting(running) = running else {
                        unreachable!()
                    };
                    *slot = Slot::Ready {
                        config: running.config,
                        session: running.session,
                        open_documents: HashMap::new(),
                        sync_kind,
                        save,
                        resolves_completions,
                        offers_signature_help,
                        offers_formatting,
                        pull_diagnostics,
                        file_watchers: FileWatchers::default(),
                        status_message: None,
                        service_ready: false,
                    };
                }
            }
            Ok(Err(error)) => {
                let config = running.config.clone();
                let message = format!("{} initialization failed: {}", config.display_name, error.message);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
            Err(TryRecvError::Disconnected) => {
                let config = running.config.clone();
                let message = format!("{} exited before initialization completed", config.display_name);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
            Err(TryRecvError::Empty) => {}
        },
        Slot::Ready { config, session, .. } => match session.try_wait() {
            Ok(Some(status)) => {
                let config = config.clone();
                let message = format!("{} exited unexpectedly ({status})", config.display_name);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
            Ok(None) => {}
            Err(error) => {
                let config = config.clone();
                let message = format!("failed to poll {}: {error}", config.display_name);
                errors.push(message.clone());
                *slot = Slot::Failed { config };
            }
        },
        Slot::Empty | Slot::Failed { .. } => {}
    }
}

/// Documents are synchronized incrementally against servers that ask for
/// it (`advertised_sync_kind`) and whole-document against the rest — see
/// `incremental_change`, which derives the edit by diffing against the text
/// the server was last actually sent rather than trusting the editor's edit
/// paths to report themselves.
fn sync_documents(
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
fn serves_path(config: &SessionConfig, path: &Path) -> bool {
    path.starts_with(&config.root) || path.starts_with(&config.canonical_root)
}

fn sync_one_document(slot: &mut Slot, lang_id: &str, display_name: &str, doc: &mut Document, errors: &mut Vec<String>) -> bool {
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
fn advertised_sync_kind(initialize_result: &serde_json::Value) -> lsp_types::TextDocumentSyncKind {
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
enum SaveNotice {
    No,
    WithoutText,
    WithText,
}

impl SaveNotice {
    fn wanted_by(initialize_result: &serde_json::Value) -> Self {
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

/// Whether `initialize`'s reply offers `completionItem/resolve`.
fn resolves_completions(initialize_result: &serde_json::Value) -> bool {
    initialize_result.pointer("/capabilities/completionProvider/resolveProvider") == Some(&serde_json::Value::Bool(true))
}

/// Whether `initialize`'s reply offers what the capability `provider` stands for.
fn offers(initialize_result: &serde_json::Value, provider: &str) -> bool {
    initialize_result["capabilities"].get(provider).is_some_and(|offered| !matches!(offered, serde_json::Value::Null | serde_json::Value::Bool(false)))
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
fn incremental_change(old: &str, new: &str) -> Option<TextDocumentContentChangeEvent> {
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

/// jdt.ls' own custom `language/status` notification's params — `type` is
/// one of `Starting`/`Started`/`Error`/`ServiceReady`/`ProjectStatus` in
/// practice, none of them part of `lsp_types` since this is jdt.ls-specific,
/// not standard LSP. `kotlin-language-server` never sends this at all, so a
/// Kotlin session's `status_message` simply stays `None` throughout.
#[derive(serde::Deserialize)]
struct LanguageStatusParams {
    #[serde(rename = "type")]
    kind: String,
    message: String,
}

/// The line a `window/showMessage` (or `showMessageRequest`) earns in the
/// error toast: only errors and warnings, since info and log messages
/// arrive throughout normal work and would bury the ones that matter.
fn server_message_report(display_name: &str, params: serde_json::Value) -> Option<String> {
    // `ShowMessageRequestParams` adds only `actions`, which serde ignores here.
    let shown = serde_json::from_value::<lsp_types::ShowMessageParams>(params).ok()?;
    let message = shown.message.trim();
    let is_reported = matches!(shown.typ, lsp_types::MessageType::ERROR | lsp_types::MessageType::WARNING);
    (is_reported && !message.is_empty()).then(|| format!("{display_name}: {message}"))
}

/// Whether an extension knows `diagnostic` to be a false positive in this
/// project, as when a server does not understand its source-set layout. Only
/// a diagnostic carrying a string code is asked about.
fn is_spurious(project_root: Option<&Path>, file: &Path, diagnostic: &lsp_types::Diagnostic) -> bool {
    let (Some(root), Some(lsp_types::NumberOrString::String(code))) = (project_root, &diagnostic.code) else {
        return false;
    };
    syntax::is_spurious_server_diagnostic(root, file, code, &diagnostic.message)
}

/// What the server attached to `diagnostic` beyond range, severity and
/// message, kept on the editor's diagnostic for a later `codeAction` request.
fn server_fields(diagnostic: &lsp_types::Diagnostic) -> fg_core::ServerDiagnostic {
    fg_core::ServerDiagnostic {
        code: diagnostic.code.as_ref().and_then(|code| serde_json::to_string(code).ok()),
        source: diagnostic.source.clone(),
        data: diagnostic.data.as_ref().map(|data| data.to_string()),
        unnecessary: diagnostic
            .tags
            .as_ref()
            .is_some_and(|tags| tags.contains(&lsp_types::DiagnosticTag::UNNECESSARY)),
    }
}

/// Puts the fields `server_fields` kept back on `diagnostic`.
fn with_server_fields(mut diagnostic: lsp_types::Diagnostic, server: &fg_core::ServerDiagnostic) -> lsp_types::Diagnostic {
    diagnostic.code = server.code.as_deref().and_then(|code| serde_json::from_str(code).ok());
    diagnostic.source = server.source.clone();
    diagnostic.data = server.data.as_deref().and_then(|data| serde_json::from_str(data).ok());
    diagnostic.tags = server.unnecessary.then(|| vec![lsp_types::DiagnosticTag::UNNECESSARY]);
    diagnostic
}

fn severity_of(diagnostic: &lsp_types::Diagnostic) -> Severity {
    match diagnostic.severity {
        Some(lsp_types::DiagnosticSeverity::ERROR) => Severity::Error,
        _ => Severity::Warning,
    }
}

/// `uri`'s file as the project tree spells it. `None` for one outside the
/// server's root.
fn project_file(config: &SessionConfig, uri: &Uri) -> Option<PathBuf> {
    let path = uri_to_path(uri)?;
    if path.starts_with(&config.root) {
        return Some(path);
    }
    Some(config.root.join(path.strip_prefix(&config.canonical_root).ok()?))
}

/// `diagnostics` of the file at `path`, open or not. Not the hints and remarks
/// a server also makes: jdt.ls sends every `TODO` of the project as one.
fn file_problems(project_root: Option<&Path>, path: &Path, diagnostics: &[lsp_types::Diagnostic]) -> Vec<FileProblem> {
    diagnostics
        .iter()
        .filter(|diagnostic| {
            use lsp_types::DiagnosticSeverity as Level;
            !matches!(diagnostic.severity, Some(Level::INFORMATION | Level::HINT)) && !is_spurious(project_root, path, diagnostic)
        })
        .map(|diagnostic| FileProblem {
            line: diagnostic.range.start.line,
            column: diagnostic.range.start.character,
            severity: severity_of(diagnostic),
            message: diagnostic.message.clone(),
        })
        .collect()
}

/// Takes `diagnostics`, counted from `doc`'s current text, as everything its
/// language server has to say about it.
fn set_server_diagnostics(doc: &mut Document, project_root: Option<&Path>, diagnostics: Vec<lsp_types::Diagnostic>) {
    let text = doc.buffer.to_string();
    doc.lsp_diagnostics = diagnostics
        .into_iter()
        .filter(|diagnostic| !is_spurious(project_root, &doc.path, diagnostic))
        .filter_map(|diagnostic| {
            utf16_range_to_bytes(&text, diagnostic.range).map(|range| Diagnostic {
                range,
                severity: severity_of(&diagnostic),
                server: Some(server_fields(&diagnostic)),
                message: diagnostic.message,
            })
        })
        .collect();
}

fn apply_server_messages(
    slot: &mut Slot,
    display_name: &str,
    project_root: Option<&Path>,
    documents: &mut [Document],
    errors: &mut Vec<String>,
    published_problems: &mut Vec<(PathBuf, Vec<FileProblem>)>,
) {
    let Slot::Ready {
        config,
        session,
        status_message,
        service_ready,
        pull_diagnostics,
        file_watchers,
        ..
    } = slot
    else {
        return;
    };
    for (method, params) in session.poll_server_messages() {
        match method.as_str() {
            m if m == PublishDiagnostics::METHOD => {
                let Ok(published) = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(params) else {
                    errors.push("language server sent malformed publishDiagnostics params".to_string());
                    continue;
                };
                let doc = documents
                    .iter_mut()
                    .find(|doc| file_uri(&doc.path).ok().as_ref() == Some(&published.uri));
                if let Some(doc) = &doc
                    && published.version.is_some_and(|version| version < doc.lsp_version)
                {
                    continue;
                }
                if let Some(path) = project_file(config, &published.uri) {
                    let problems = file_problems(project_root, &path, &published.diagnostics);
                    published_problems.push((path, problems));
                }
                if let Some(doc) = doc {
                    set_server_diagnostics(doc, project_root, published.diagnostics);
                }
            }
            m if m == WorkspaceDiagnosticRefresh::METHOD => {
                if let Some(pull) = pull_diagnostics {
                    pull.refresh();
                }
            }
            // Already answered by the reader thread; what is kept here is
            // which files the server wants to hear about.
            "client/registerCapability" => file_watchers.register(&params),
            "client/unregisterCapability" => file_watchers.unregister(&params),
            "language/status" => {
                let Ok(status) = serde_json::from_value::<LanguageStatusParams>(params) else {
                    continue;
                };
                match status.kind.as_str() {
                    // The project import this message was tracking is done
                    // (successfully or not — a prior `"Error"` status
                    // already reported the failure) — nothing left to show.
                    "ServiceReady" => *service_ready = true,
                    "Error" => {
                        errors.push(format!("{}: {}", display_name, status.message));
                        *status_message = Some(status.message);
                    }
                    _ => *status_message = Some(status.message),
                }
                if *service_ready {
                    *status_message = None;
                }
            }
            // The standard way any server reports what went wrong on its
            // side (a failed project import, a missing SDK, a crashed
            // worker); without it such a failure only shows as features
            // that silently stop resolving (`TECHNICAL_DEBT.md` #30). The
            // request form was already answered `null` by the reader
            // thread, which the spec reads as "dismissed".
            "window/showMessage" | "window/showMessageRequest" => {
                errors.extend(server_message_report(display_name, params));
            }
            _ => {}
        }
    }
}

pub(crate) fn utf16_range_to_bytes(text: &str, range: lsp_types::Range) -> Option<std::ops::Range<usize>> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let point = |position: lsp_types::Position| -> Option<usize> {
        // `{line: lines.len(), character: 0}` is LSP's own legal way to
        // point just past the final line's `\n` — the shape a server
        // reports for an EOF-anchored diagnostic (unterminated block/
        // string, unexpected EOF) — so it's an empty virtual last line,
        // not an out-of-range lookup to reject.
        let line = match lines.get(position.line as usize) {
            Some(line) => *line,
            None if position.line as usize == lines.len() && position.character == 0 => "",
            None => return None,
        };
        // Each strip falls back to what the previous one left, not to the
        // original: falling back to `line` itself put an LF-only line's
        // `\n` back, so a position one past its end landed on the next line.
        let line = line.strip_suffix('\n').unwrap_or(line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut units = 0u32;
        for (byte, character) in line.char_indices() {
            if units == position.character {
                return Some(byte);
            }
            units += character.len_utf16() as u32;
            if units > position.character {
                return None;
            }
        }
        (units == position.character).then_some(line.len())
    };
    let line_start = |line_number: u32| {
        lines
            .iter()
            .take(line_number as usize)
            .map(|line| line.len())
            .sum::<usize>()
    };
    let start = line_start(range.start.line) + point(range.start)?;
    let end = line_start(range.end.line) + point(range.end)?;
    (start <= end).then_some(start..end)
}

/// `utf16_range_to_bytes`'s own reverse direction — a byte offset (always
/// one this app's own cursor/anchor math produced, so always a valid char
/// boundary) to the UTF-16 `Position` a completion request's own
/// `textDocument/completion` needs. Walks every *complete* (newline-
/// terminated) line strictly before `byte_offset` to find `line`/its own
/// start byte, then counts UTF-16 units from there to `byte_offset` for
/// `character` — the same per-line UTF-16-counting approach
/// `utf16_range_to_bytes` already uses, just measuring forward instead of
/// resolving a target position backward.
fn byte_to_utf16_position(text: &str, byte_offset: usize) -> lsp_types::Position {
    let byte_offset = byte_offset.min(text.len());
    let mut line = 0u32;
    let mut line_start_byte = 0usize;
    for l in text[..byte_offset].split_inclusive('\n') {
        if l.ends_with('\n') {
            line += 1;
            line_start_byte += l.len();
        }
    }
    let character = text[line_start_byte..byte_offset]
        .chars()
        .map(|c| c.len_utf16() as u32)
        .sum();
    lsp_types::Position { line, character }
}

fn retire_slot(slot: Slot, retiring: &mut Vec<RetiringSession>) {
    match slot {
        Slot::Ready { mut session, .. } => {
            if let Ok(shutdown_rx) = session.shutdown() {
                retiring.push(RetiringSession {
                    session,
                    shutdown_rx,
                    started: Instant::now(),
                });
            }
        }
        Slot::Starting(_) | Slot::Failed { .. } | Slot::Empty => {}
    }
}

fn start_session(
    server_id: &str,
    display_name: &str,
    config: SessionConfig,
    wake: &Waker,
) -> Result<RunningSession, String> {
    let _ = server_id;
    let mut session = LspSession::spawn(&config.binary, &config.args, Some(&config.root), Arc::clone(wake))
        .map_err(|error| spawn_error_message(display_name, &config.binary, &error))?;
    let params = initialize_params(display_name, &config)?;
    let initialize_rx = session
        .initialize(params)
        .map_err(|error| format!("failed to initialize {display_name}: {error}"))?;
    Ok(RunningSession {
        config,
        session,
        initialize_rx,
    })
}

/// What the user is told when a server's process could not be spawned. A
/// missing program is the expected case for a server the user installs
/// themselves (`install: None`), so it says what to do instead of showing
/// the OS error.
fn spawn_error_message(display_name: &str, binary: &Path, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        fg_i18n::msg::language_server_not_found(display_name, &binary.display().to_string())
    } else {
        format!("failed to start {} at {}: {error}", display_name, binary.display())
    }
}

fn initialize_params(display_name: &str, config: &SessionConfig) -> Result<InitializeParams, String> {
    let root = config.root.as_path();
    let uri = file_uri(root)?;
    let init_opts = config
        .initialization_options
        .as_deref()
        .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap_or(serde_json::Value::Null));
    let _ = display_name;
    #[allow(deprecated)]
    let params = InitializeParams {
        process_id: Some(std::process::id()),
        root_uri: Some(uri.clone()),
        workspace_folders: Some(vec![WorkspaceFolder {
            uri,
            name: root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("FoxGarden project")
                .to_string(),
        }]),
        initialization_options: init_opts,
        // `snippet_support: Some(false)` — Phase 5's own completion
        // candidates are inserted as plain text (`completion::
        // bare_label_and_has_params`), never a real tab-stop-navigable
        // snippet; declaring this lets a compliant server send `PlainText`-
        // formatted items itself rather than relying solely on this
        // client's own defensive label-parsing to undo a `Snippet` one.
        //
        // `resolve_support` is left out although `resolve_completion` reads
        // `additionalTextEdits`: naming them makes jdt.ls hold back the
        // imports it otherwise sends with the list, so each would come a
        // round trip late. Servers that only ever give them on resolve
        // (typescript-language-server) do so without being told.
        //
        // `hover.content_format` is `[PlainText, Markdown]` — the order is
        // the client's own stated *preference*, per the protocol, and this
        // client's tooltip is a plain `ui.label` (`hover::HoverState::
        // paint`) with no markdown renderer behind it, so a server left to
        // its own default (JDTLS picks Markdown) would have its `**bold**`
        // and fenced code blocks painted as literal punctuation. Markdown
        // stays listed as the accepted fallback for servers that only
        // speak it.
        capabilities: lsp_types::ClientCapabilities {
            text_document: Some(lsp_types::TextDocumentClientCapabilities {
                synchronization: Some(lsp_types::TextDocumentSyncClientCapabilities {
                    did_save: Some(true),
                    ..Default::default()
                }),
                completion: Some(lsp_types::CompletionClientCapabilities {
                    completion_item: Some(lsp_types::CompletionItemCapability {
                        snippet_support: Some(false),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                code_action: Some(lsp_types::CodeActionClientCapabilities {
                    code_action_literal_support: Some(lsp_types::CodeActionLiteralSupport {
                        code_action_kind: lsp_types::CodeActionKindLiteralSupport {
                            value_set: vec![
                                lsp_types::CodeActionKind::QUICKFIX.as_str().to_string(),
                                lsp_types::CodeActionKind::REFACTOR.as_str().to_string(),
                                lsp_types::CodeActionKind::SOURCE.as_str().to_string(),
                            ],
                        },
                    }),
                    ..Default::default()
                }),
                hover: Some(lsp_types::HoverClientCapabilities {
                    dynamic_registration: Some(false),
                    content_format: Some(vec![lsp_types::MarkupKind::PlainText, lsp_types::MarkupKind::Markdown]),
                }),
                signature_help: Some(lsp_types::SignatureHelpClientCapabilities {
                    dynamic_registration: Some(false),
                    signature_information: Some(lsp_types::SignatureInformationSettings {
                        documentation_format: Some(vec![lsp_types::MarkupKind::PlainText]),
                        parameter_information: Some(lsp_types::ParameterInformationSettings {
                            label_offset_support: Some(true),
                        }),
                        active_parameter_support: Some(true),
                    }),
                    context_support: Some(false),
                }),
                // Servers tag unused code (jdtls: an unused import or
                // variable) only when the client says it reads the tag; the
                // editor paints such a range faded (`TECHNICAL_DEBT.md` #35).
                publish_diagnostics: Some(lsp_types::PublishDiagnosticsClientCapabilities {
                    tag_support: Some(lsp_types::TagSupport {
                        value_set: vec![lsp_types::DiagnosticTag::UNNECESSARY],
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            // Servers register the files they want to hear about when they
            // change on disk (`files_changed_on_disk`); jdt.ls registers
            // none without this.
            workspace: Some(lsp_types::WorkspaceClientCapabilities {
                did_change_watched_files: Some(lsp_types::DidChangeWatchedFilesClientCapabilities {
                    dynamic_registration: Some(true),
                    relative_pattern_support: Some(true),
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        client_info: Some(lsp_types::ClientInfo {
            name: "FoxGarden".to_string(),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }),
        ..Default::default()
    };
    Ok(params)
}

/// Memo table for `file_uri` — every successful `path -> Uri` resolution,
/// so the `canonicalize` syscall inside it is paid once per file instead of
/// once per call. It's called in a linear scan over every open document on
/// *every* `publishDiagnostics` a server sends (jdt.ls sends them in bursts
/// while indexing), which turned a background server's chatter into
/// hundreds of stat calls per frame.
///
/// Only successes are cached: a failure means the path didn't resolve
/// *yet* (a file being written out from under an open tab), and must be
/// retried rather than remembered. Capped, and cleared wholesale when full,
/// since the working set is "files open in this session" — a bounded
/// number in practice, and a rebuild costs one syscall per file.
static FILE_URI_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Uri>>> =
    std::sync::OnceLock::new();

/// How many resolved URIs `FILE_URI_CACHE` keeps before it's cleared.
const FILE_URI_CACHE_CAP: usize = 1024;

fn file_uri(path: &Path) -> Result<Uri, String> {
    let cache = FILE_URI_CACHE.get_or_init(Default::default);
    if let Ok(cached) = cache.lock()
        && let Some(uri) = cached.get(path)
    {
        return Ok(uri.clone());
    }
    let uri = resolve_file_uri(path)?;
    if let Ok(mut cached) = cache.lock() {
        if cached.len() >= FILE_URI_CACHE_CAP {
            cached.clear();
        }
        cached.insert(path.to_path_buf(), uri.clone());
    }
    Ok(uri)
}

/// The URI of a file that may be gone by now: its folder is resolved as
/// `file_uri` would, its own name is taken as it is. Not memoized, so a large
/// checkout does not push the open documents out of `FILE_URI_CACHE`.
fn changed_file_uri(path: &Path) -> Option<Uri> {
    let folder = path.parent()?.canonicalize().ok()?;
    encode_file_uri(&folder.join(path.file_name()?)).ok()
}

fn resolve_file_uri(path: &Path) -> Result<Uri, String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("cannot resolve LSP project root {}: {error}", path.display()))?;
    encode_file_uri(&path)
}

fn encode_file_uri(path: &Path) -> Result<Uri, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("LSP project root is not UTF-8: {}", path.display()))?;
    let normalized = if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_string()
    };
    let encoded: String = normalized
        .bytes()
        .flat_map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' | b':' => vec![byte as char],
            other => format!("%{other:02X}").chars().collect(),
        })
        .collect();
    let uri = if cfg!(windows) {
        format!("file:///{encoded}")
    } else {
        format!("file://{encoded}")
    };
    Uri::from_str(&uri).map_err(|error| format!("invalid LSP file URI: {error}"))
}

/// `file_uri`'s own reverse direction — decodes a `file`-scheme URI (as a
/// real server's `textDocument/definition` reply carries) back to a
/// filesystem `PathBuf`. `None` for anything not `file`-scheme: a server's
/// own virtual document (`VirtualDocuments`, a decompiled class say) is
/// `goto_definition`'s job to resolve via `request_virtual_document`
/// instead, never a real path here.
pub(crate) fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    let text = uri.as_str();
    let rest = text.strip_prefix("file://")?;
    let rest = if cfg!(windows) {
        rest.strip_prefix('/').unwrap_or(rest)
    } else {
        rest
    };
    Some(PathBuf::from(percent_decode(rest)))
}

/// `file_uri`'s own percent-*encode* step, reversed. Malformed `%XX`
/// escapes (a stray `%` not followed by two hex digits) pass through
/// verbatim rather than erroring — real servers only ever emit escapes
/// `file_uri` itself could have produced, so this only needs to undo those,
/// not validate arbitrary input.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 3 <= bytes.len()
            && let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "lsp_state_test.rs"]
pub(crate) mod lsp_state_test;
