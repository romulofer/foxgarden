//! What an extension declares of a language server, and how one is started.

use std::path::PathBuf;

use super::LanguageId;
use crate::servers::ServerInstall;

/// A language server an extension provides, as a description rather than a
/// running process — the core owns process lifecycle (`lsp_state`), and an
/// extension only says what to start and how to configure it.
///
/// `initialization_options` is a plain JSON string rather than a parsed
/// value specifically so this crate needs no JSON dependency: the core
/// parses it when it builds the `initialize` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageServerContribution {
    pub id: String,
    /// Human-readable name for error messages and the status bar — "Eclipse
    /// JDT Language Server", not the stable `id` the registry keys on.
    pub display_name: String,
    /// Which registered languages this server serves. More than one is
    /// legitimate — a single server handling several languages is common.
    pub language_ids: Vec<LanguageId>,
    /// The executable to launch, resolved by the core against settings and
    /// `PATH` the same way it resolves external tools today.
    pub binary_name: String,
    pub args: Vec<String>,
    /// LSP `initializationOptions`, as unparsed JSON. `None` sends none.
    pub initialization_options: Option<String>,
    /// How FoxGarden installs the server. `None` for one the user has to
    /// provide. A server that also names a `binary_name` is used where it is
    /// found, too: see [`ServerStartContext::installed_launcher`].
    pub install: Option<ServerInstall>,
    /// Documents the server serves under a URI scheme of its own (a
    /// decompiled library class, say) rather than from a file on disk.
    pub virtual_documents: Option<VirtualDocuments>,
    /// The runtime the server itself runs on (a JVM, say), when it has one
    /// the user may need to point it at. `None` for a self-contained binary.
    pub host_runtime: Option<HostRuntime>,
}

/// A server's non-file documents: definitions can point at `uri_scheme`
/// URIs, whose text is fetched by sending `request_method` with `{"uri": ..}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDocuments {
    /// Without the colon: `"jdt"`.
    pub uri_scheme: String,
    pub request_method: String,
    /// The extension the text is saved under to open it, without the dot:
    /// `"java"`.
    pub file_extension: String,
    /// What the text starts with when the server wrote it itself, from compiled
    /// code: its lines are not those the program was compiled from, so no
    /// breakpoint can be set in it. Empty when it never does.
    pub decompiled_mark: String,
}

/// The runtime a language server runs on, and the oldest version it accepts.
/// The settings dialog offers a home-directory field for it, filled in from
/// the matching [`RuntimeContribution`]'s discovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRuntime {
    /// The id of the [`RuntimeContribution`] whose installs can host it.
    pub runtime_id: String,
    /// The oldest `RuntimeInstall::major_version` the server runs on.
    pub minimum_major_version: u32,
    /// The field's label: `"Java Home"`.
    pub home_label: String,
    /// Explains the requirement, shown as the field's tooltip.
    pub note: String,
    /// Shown under the field when a scan found no install that qualifies.
    pub none_found: String,
}

/// One installation of a language runtime, for extensions that need to tell a
/// language server which runtimes are available on this machine. Kept neutral
/// of any one server's vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledRuntime {
    /// Eclipse execution environment name that jdt.ls uses to identify this
    /// release — e.g. `"JavaSE-21"`, `"JavaSE-1.8"`.
    pub name: String,
    pub path: PathBuf,
    pub major: u32,
}

/// Runtime context the core passes to an extension when starting a language
/// server — everything an extension might need to compute a final binary
/// path, launch arguments, and `initializationOptions`.
#[derive(Debug, Clone, Default)]
pub struct ServerStartContext {
    /// The binary path the user configured for this server — empty means
    /// "no path configured yet". An extension may treat that as an error
    /// (jdt.ls cannot be found on `PATH` by a bare name); a server started
    /// as declared falls back to its `binary_name`, looked up on `PATH`.
    pub configured_binary: String,
    /// The launcher of the copy FoxGarden installed, for a server that is also
    /// found by its `binary_name`. The project's own copy goes before it, and
    /// it goes before one on `PATH`: the user asked for it by a click. `None`
    /// where there is none, or its file is gone.
    pub installed_launcher: Option<PathBuf>,
    /// The home of the runtime the server runs on, from settings (empty =
    /// auto-detect). Only meaningful for servers that declare a
    /// `LanguageServerContribution::host_runtime`.
    pub runtime_home: String,
    /// The runtime release the current project declares, if any.
    pub runtime_release: Option<u32>,
    /// Every runtime found on this machine, for servers that need to tell the
    /// language server which runtimes are available.
    pub installed_runtimes: Vec<InstalledRuntime>,
    /// The open project's root, for a server that is found in, or configured
    /// from, the project itself (a Python virtual environment, say).
    pub project_root: Option<PathBuf>,
    /// The folder this server is started on, where that is not `project_root`:
    /// the user gave it one of its own. One server may run on several at once,
    /// so what it writes for itself is to be kept apart by this folder.
    pub server_root: Option<PathBuf>,
}

impl ServerStartContext {
    /// The folder the server is started on.
    pub fn root(&self) -> Option<&std::path::Path> {
        self.server_root.as_deref().or(self.project_root.as_deref())
    }
}

/// How an extension says to actually start one of its servers, computed from
/// the `ServerStartContext` the core supplies.
#[derive(Debug, Clone)]
pub struct ResolvedServerStart {
    pub binary: PathBuf,
    pub args: Vec<String>,
    /// Environment variables for its process, besides the editor's own.
    pub env: Vec<(String, String)>,
    /// `initializationOptions`, as unparsed JSON. `None` sends none.
    pub initialization_options: Option<String>,
    /// Opaque string the core stores as a restart-detection key. If this
    /// value differs from the previously stored one the running session is
    /// retired and a new one started. An empty string means "never restart
    /// because of environment changes" — correct for servers whose
    /// configuration is entirely static.
    pub restart_key: String,
}
