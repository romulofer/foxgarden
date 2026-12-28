//! App-owned lifecycle for language servers registered via the extension
//! model (`fg_extension::Registry`).
//!
//! `lsp_client` intentionally knows only how to speak JSON-RPC to one child
//! process. This module decides *whether* a process should exist for the
//! current project and keeps every wait/poll non-blocking, so an unavailable
//! or slow server never joins the editor's input-to-pixels path.

mod document_sync;
mod file_uri;
mod file_watchers;
mod initialize;
mod memory_limit;
mod positions;
mod project_problems;
mod pull_diagnostics;
mod requests;
mod server_messages;
mod server_roots;
mod slots;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fg_core::Document;
use fg_extension::{Registry, ServerStartContext, VirtualDocuments};
use lsp_types::notification::Notification as _;
use lsp_types::notification::DidChangeWatchedFiles;

use crate::file_watch::ChangedFiles;
use crate::completion_resolve::PendingResolves;
use crate::lsp_client::{LspSession, ResponseError, Waker};
use crate::lsp_settings::LspSettings;
use file_watchers::FileWatchers;
pub use project_problems::{FileProblem, ProjectProblems};
use pull_diagnostics::PullDiagnostics;

use document_sync::{SaveNotice, serves_path, sync_documents};
pub(crate) use file_uri::{file_uri, uri_to_path};
use file_uri::changed_file_uri;
pub(crate) use positions::utf16_range_to_bytes;
use server_messages::{apply_server_messages, set_server_diagnostics};
use memory_limit::MemoryWatch;
use server_roots::{ROOT_MARK, ServerRootCache, key_for};
pub use server_roots::{ServerRoot, ServerRootChange, ServerRoots};
use slots::{RuntimeReleaseCache, ServerSettingsCache, desired_config, reconcile_slot, retire_slot, startable};

fn slot_display_name(slot: &Slot) -> &str {
    match slot {
        Slot::Starting(running) => &running.config.display_name,
        Slot::Ready { config, .. } => &config.display_name,
        Slot::Failed { config } => &config.display_name,
        Slot::Empty => "",
    }
}

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// What the key of an analyzer's findings starts with, among the servers' ids.
const ANALYZER_MARK: &str = "analyzer: ";

#[derive(Clone, PartialEq, Eq)]
struct SessionConfig {
    root: PathBuf,
    /// `root` with symlinks resolved. Every URI a server sends back is
    /// canonical (`file_uri` canonicalizes too), so a document opened from
    /// one can carry this form instead of `root`'s; see `serves_path`.
    canonical_root: PathBuf,
    binary: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    /// Pre-built `initializationOptions` JSON string from the extension.
    initialization_options: Option<String>,
    /// What every extension tells this server of the project, joined; `null` for
    /// nothing. Another one starts the server anew.
    settings: serde_json::Value,
    /// Opaque key from the extension — any change triggers a session restart.
    restart_key: String,
    /// Human-readable name for error messages and the status bar.
    display_name: String,
    /// Language ids this server handles, for document filtering.
    language_ids: Vec<String>,
    /// Whether FoxGarden can install the server and has not: what a user whose
    /// machine lacks it is told.
    is_installable: bool,
    /// Whether the user has just removed it: that it is missing is no news.
    was_uninstalled: bool,
    /// Whether its files do well without it: that it is missing is not told
    /// either.
    is_optional: bool,
    /// What it may use at most, in megabytes; 0 for no limit.
    memory_limit_mb: u32,
    /// How many processor cores it may use; 0 for all.
    cores: u32,
}

struct RunningSession {
    config: SessionConfig,
    session: LspSession,
    initialize_rx: Receiver<Result<serde_json::Value, ResponseError>>,
}

struct RetiringSession {
    config: SessionConfig,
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
    documents: VirtualDocuments,
}

/// What a server was asked to run for by `LspState::start_to_debug`.
struct Debugged {
    language: String,
    /// The project's folder.
    root: PathBuf,
    /// The source file of the program, where that is known.
    file: Option<PathBuf>,
}

/// One session per registered server for FoxGarden's one project, or one for
/// each root the user gave the server.
/// Failed configurations stay failed until their project/binary setting
/// changes, preventing an invalid executable from being spawned every frame.
#[derive(Default)]
pub struct LspState {
    /// Whether no server is to start (`project_trust`), and whether one was
    /// wanted.
    pub is_held_back: bool,
    pub was_held_back: bool,
    /// Keyed by the server's registered id (e.g. `"jdtls"`), those on a further
    /// root of its by `ServedRoot::key`.
    servers: HashMap<String, Slot>,
    retiring: Vec<RetiringSession>,
    runtime_release: RuntimeReleaseCache,
    server_settings: ServerSettingsCache,
    server_root: ServerRootCache,
    /// By server id, the key of the session last asked something.
    last_asked: HashMap<String, String>,
    memory: MemoryWatch,
    /// Has the editor look at what a thread brought, as of the last `sync`.
    wake: Option<Waker>,
    /// Maps language id → server id, rebuilt each `sync` call.
    lang_to_server: HashMap<String, String>,
    /// URI scheme → the server that serves it, rebuilt each `sync` call.
    virtual_documents: HashMap<String, VirtualDocumentRoute>,
    /// The accepted completion items whose import is still to come.
    pending_resolves: PendingResolves,
    /// What the servers published, for the files no tab has open.
    problems: ProjectProblems,
    /// The project the analyzers' findings among them are of.
    analyzed: Option<PathBuf>,
    /// The language whose server debugs the project last debugged, and that
    /// project's root: it runs without a tab in its language too, and stays for
    /// the next session.
    debugging: Option<Debugged>,
    /// Whether each server could run, needed or not, as of the last `sync`. One
    /// held back could: debugging trusts the project.
    startable: HashMap<String, Result<(), Missing>>,
    /// The servers the user uninstalled since the launch.
    uninstalled: HashSet<String>,
}

/// How far the server of a debug adapter is on its way
/// (`LspState::debug_server`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugServer {
    /// None can run.
    Absent(Missing),
    /// None runs yet, but one can.
    Stopped,
    Starting,
    Ready,
}

/// Why a server cannot run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// There is no program to run, whether servers are turned on or not.
    NotInstalled,
    TurnedOff,
    /// It ended, or could not be started.
    Failed,
}

impl Missing {
    /// What to tell a user who wants to debug.
    pub fn message(self) -> &'static str {
        let texts = &fg_i18n::t().debug;
        match self {
            Self::NotInstalled => texts.needs_server,
            Self::TurnedOff => texts.server_is_off,
            Self::Failed => texts.server_failed,
        }
    }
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
        if self.wake.is_none() {
            self.wake = Some(std::sync::Arc::clone(wake));
        }

        // Rebuild the language → server_id cache used by request methods.
        self.lang_to_server.clear();
        self.startable.clear();
        self.was_held_back = false;
        self.virtual_documents.clear();
        for server in registry.language_servers() {
            if let Some(documents) = &server.virtual_documents {
                self.virtual_documents.insert(
                    documents.uri_scheme.clone(),
                    VirtualDocumentRoute {
                        server_id: server.id.clone(),
                        documents: documents.clone(),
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

        // Taken out while the sessions are gone through, which change with them.
        let roots = std::mem::take(&mut self.server_root.roots);
        let mut wanted: HashSet<&str> = HashSet::new();
        for server in registry.language_servers() {
            let served = project_root.and_then(|_| roots.get(&server.id)).map_or(&[][..], Vec::as_slice);
            let is_debugged = self
                .debugging
                .as_ref()
                .is_some_and(|debugged| server.language_ids.contains(&debugged.language) && project_root == Some(&debugged.root));
            let handles = |doc: &Document| doc.language.is_some_and(|lang| server.language_ids.iter().any(|id| id == lang.id()));
            let runtime_release = project_root.and_then(|root| self.runtime_release.release_for(root, registry));

            // Without a project there is no root, but the slot to empty.
            for index in 0..served.len().max(1) {
                let root = served.get(index);
                let key = root.map_or(server.id.as_str(), |root| root.key.as_str());
                wanted.insert(key);
                let name = match root.and_then(|root| root.label.as_ref()) {
                    Some(label) => format!("{} ({label})", server.display_name),
                    None => server.display_name.clone(),
                };
                // One of its servers is enough to debug: any that runs, else
                // the first.
                let is_to_debug = is_debugged && (self.debug_key_in(&roots, &server.id) == key);
                // A document outside the server's root is none of its business,
                // so it does not start it either.
                let needed =
                    is_to_debug || documents.iter().any(|doc| handles(doc) && root.is_none_or(|root| root.holds(&doc.path)));
                let ctx = ServerStartContext {
                    configured_binary: settings.binary_for(&server.id).to_string(),
                    installed_launcher: settings.installed_launcher(&server.id),
                    runtime_home: settings.runtime_home_for(&server.id).to_string(),
                    runtime_release,
                    installed_runtimes: installed_runtimes.clone(),
                    project_root: project_root.map(Path::to_path_buf),
                    server_root: root.map(|root| root.path.clone()).filter(|root| Some(root.as_path()) != project_root),
                };
                let startable = startable(server, settings, &ctx);
                let can_start = startable.is_ok();
                self.was_held_back |= self.is_held_back && needed && can_start;
                self.startable.insert(server.id.clone(), startable);
                let needed = needed && !self.is_held_back;
                let config = desired_config(server, settings, root.map(|root| root.path.as_path()), needed, registry, ctx)
                    .map(|config| SessionConfig {
                        canonical_root: root.map_or_else(|| config.root.clone(), |root| root.canonical.clone()),
                        settings: self.server_settings.settings_for(key, &server.id, &config.root, registry),
                        display_name: name.clone(),
                        was_uninstalled: self.uninstalled.contains(&server.id),
                        is_optional: registry.is_server_optional(&server.id),
                        ..config
                    });
                let slot = self.servers.entry(key.to_string()).or_default();
                reconcile_slot(slot, config, &server.id, &name, &mut self.retiring, &mut errors, wake);
                sync_documents(slot, &server.language_ids, &name, documents, &mut errors);
                let mut published = Vec::new();
                apply_server_messages(slot, &name, project_root, documents, &mut errors, &mut published);
                if !matches!(slot, Slot::Ready { .. }) {
                    self.problems.forget_server(key);
                    // What it said of the open files goes too: nobody corrects it as
                    // the text changes.
                    documents
                        .iter_mut()
                        .filter(|doc| handles(doc) && key_for(&roots, &server.id, &doc.path) == key)
                        .for_each(|doc| doc.lsp_diagnostics.clear());
                }
                for (path, problems) in published {
                    self.problems.set(key, path, problems);
                }
                if let Slot::Ready { session, open_documents, pull_diagnostics: Some(pull), .. } = slot {
                    pull.poll(session, project_root, documents, |path| open_documents.contains_key(path));
                }
            }
        }
        if self.analyzed.as_deref().is_some_and(|root| Some(root) != project_root) {
            self.problems.forget_servers(|key| key.starts_with(ANALYZER_MARK));
            self.analyzed = None;
        }
        // Those on a root that was taken from their server.
        let is_stale = |key: &String| key.contains(ROOT_MARK) && !wanted.contains(key.as_str());
        let stale: Vec<String> = self.servers.keys().filter(|key| is_stale(key)).cloned().collect();
        for key in stale {
            let Some(slot) = self.servers.remove(&key) else { continue };
            if let Slot::Ready { config, .. } = &slot {
                let was_served = |doc: &&mut Document| {
                    doc.language.is_some_and(|lang| config.language_ids.iter().any(|id| id == lang.id()))
                        && serves_path(config, &doc.path)
                };
                documents.iter_mut().filter(was_served).for_each(|doc| doc.lsp_diagnostics.clear());
            }
            self.problems.forget_server(&key);
            retire_slot(slot, &mut self.retiring);
        }
        self.server_root.roots = roots;
        self.stop_over_limit(settings.memory_limit_mb, &mut errors, wake);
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

    /// Lists what an analyzer found in the project at `root` beside what the
    /// servers say of the files no tab has open, in place of its last findings.
    pub fn set_analyzer_problems(&mut self, analyzer_id: &str, root: PathBuf, problems: Vec<(PathBuf, FileProblem)>) {
        let key = format!("{ANALYZER_MARK}{analyzer_id}");
        self.problems.forget_server(&key);
        let mut by_file: HashMap<PathBuf, Vec<FileProblem>> = HashMap::new();
        for (path, problem) in problems {
            by_file.entry(path).or_default().push(problem);
        }
        for (path, problems) in by_file {
            self.problems.set(&key, path, problems);
        }
        self.analyzed = Some(root);
    }

    pub fn problems(&self) -> &ProjectProblems {
        &self.problems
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

    /// The user uninstalled `servers`: one of them that is found nowhere else is
    /// not told of as missing.
    pub fn note_uninstalled(&mut self, servers: Vec<String>) {
        self.uninstalled.extend(servers);
    }

    /// Whether a server runs from a file in `folder`, one that is being shut
    /// down included.
    pub fn runs_from(&self, folder: &Path) -> bool {
        let running = self.servers.values().filter_map(|slot| match slot {
            Slot::Starting(running) => Some(&running.config),
            Slot::Ready { config, .. } => Some(config),
            Slot::Empty | Slot::Failed { .. } => None,
        });
        running
            .chain(self.retiring.iter().map(|retiring| &retiring.config))
            .any(|config| config.binary.starts_with(folder) || config.args.iter().any(|arg| Path::new(arg).starts_with(folder)))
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

#[cfg(test)]
#[path = "lsp_state_test.rs"]
pub(crate) mod lsp_state_test;
