//! `PLAN.md` Track 24 Phase 1: what an extension may contribute, and the
//! registry that holds it.
//!
//! This crate is the seam between a language-agnostic core and the things
//! that know about particular languages. It deliberately depends on
//! neither `fg-core` nor `syntax`: `fg-core` still owns Maven/Gradle/JDK
//! concepts today, and a registry that could reach them would be free to
//! grow JVM assumptions the same way the rest of the tree already has.
//! Keeping the dependency edge absent makes that a compile error rather
//! than a matter of discipline — which, given 76 of 138 non-test files
//! currently name a JVM concept, is the only enforcement worth relying on.
//!
//! The registry is what the running app consults for every language
//! question: which language a file is, its grammar, its language servers,
//! its build tools, what a new project of a kind is made of, and where a
//! file's run markers go. The JVM support itself lives in the `spring`
//! extension, compiled in through `fg-languages`.
//!
//! The shape follows Zed's own extension host (`../references/zed`,
//! `crates/extension/src/extension_host_proxy.rs`): an extension declares
//! a manifest and pushes contributions through `register_*` calls. The
//! call an in-process module makes here in Phase A is the same call a
//! dynamically loaded extension will make in Phase B, which is the point —
//! the API gets exercised for real by `spring` long before anything is
//! loaded from outside the binary.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tree_sitter_language::LanguageFn;

mod analyzers;
mod arguments;
mod capability;
mod code_model;
mod debug_path;
mod editing;
mod imports;
mod info;
mod linters;
mod name_match;
mod profilers;
mod project_settings;
mod registry;
mod runtimes;
mod save_actions;
mod servers;
mod tooling;
mod tree_walk;
mod type_library;

pub use analyzers::{
    AnalyzerContribution, AnalyzerFinding, AnalyzerInput, AnalyzerInstall, AnalyzerPackaging, AnalyzerRun, LatestRelease,
};
pub use arguments::split_arguments;
pub use capability::{Capability, required as required_capabilities};
pub use code_model::{
    CallTarget, CodeGeneration, FreeMember, GivenValue, LambdaParameter, MemberKind, MemberStep, MemberView, NameSite, ReceiverType, StepKind, TakenLambda, TypeDeclaration, TypeFields, TypeInUse, TypeMember,
    Visibility, split_name,
};
pub use debug_path::{DebugVariablePath, DebugVariableStep};
pub use editing::{CompletionSite, ModulePathSite, Snippet, TagClose};
pub use imports::{DocStub, ImportCandidate, ImportEdit};
pub use info::ExtensionInfo;
pub use linters::{LintFinding, LintFix, Linter, LinterHandle};
pub use name_match::{NameMatch, match_name, may_skip_letters};
pub use profilers::{ProfileEvent, ProfileRequest, ProfilerContribution, ProfilerHandle, ProfilerInstall};
pub use project_settings::{
    PROJECT_CONFIG_FILE, PROJECT_SETTINGS_KEY, ProjectSettingContribution, ProjectSettingKind, ProjectSettingOption,
};
pub use registry::{RegisterError, Registry};
pub use runtimes::{RuntimeContribution, RuntimeHandle, RuntimeInstall};
pub use save_actions::{SaveActionContribution, SaveEdit, apply_save_edits};
pub use servers::{ArchiveKind, CompanionFile, LatestVersionSource, ServerInstall, ServerInstallHandle};
pub use tree_walk::{Walk, walk_tree};
pub use type_library::TypeLibrary;
pub use tooling::{
    AnalyzerHandle, BuildProblem, BuildTask, BuildToolContribution, BuildToolHandle, BuildToolId, CommandSpec, ConfigProperty,
    CoverageReport, Counterpart, ExtensionHandle, FileDiagnostic, HttpRoute, ProjectFix, ProjectTask, ProjectTaskHandle, TaskTestResult, ProjectRelease, LocalizedText, RunKind, RunTarget, ScaffoldContribution, ScaffoldSpec,
    CoverageStatus, LineCoverage, ProblemSeverity, RunSpec, TestCase, TestFailureLocation, TestOutcome, TestSummary,
    summarize,
};

/// A registered language's stable identifier — `"java"`, `"kotlin"`,
/// `"yaml"`. Lowercase by convention and used as the key everywhere a
/// contribution needs to name a language, including across extensions: a
/// language server contributed by one extension may serve a language
/// contributed by another, and an id is the only thing they can agree on.
pub type LanguageId = String;

/// Identity and API-compatibility declaration for one extension.
///
/// `schema_version` is the stability promise (`PLAN.md` Track 24 Phase B): an
/// extension written for a schema version in
/// `OLDEST_SUPPORTED_SCHEMA_VERSION..=CURRENT_SCHEMA_VERSION` keeps loading and
/// behaving the same, and a host refuses one outside that range rather than
/// guess. It was recorded from the start because an extension format with no
/// version field has no way to *become* versioned without breaking every
/// extension that already exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub schema_version: u32,
}

/// The `schema_version` this build speaks, and the one a new extension declares.
///
/// Version 1 freezes what an extension can be today: the `extension.toml`
/// tables (`languages`, `grammars`, `language_servers`, `analyzers`,
/// `file_icons`, `snippets`, `keywords`, `injections`, `[process]`), the
/// `process_exec`/`download_file` capabilities, and the process protocol
/// (`process::PROTOCOL_VERSION`, with the methods `run_analyzer` and
/// `new_file_template`). The rules that keep it frozen:
///
/// - Adding an optional table, field or process method does **not** bump it: an
///   older extension never mentions it and a newer one on an older host is
///   refused for the unknown key, as before.
/// - Renaming or removing a key, changing what a value means, or changing a
///   process request or reply shape **does** bump it, and the host keeps
///   accepting the previous version for as long as it can answer the old shape.
/// - Extensions compiled into this binary follow the constant, so the seam in
///   `Extension` itself is free to change with the host.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// The oldest `schema_version` this build still loads. Version 0 is the
/// pre-freeze format ("no compatibility promised"); every table it could
/// declare means the same in version 1, so it is accepted rather than
/// stranding an extension someone already installed. Raise this, never lower
/// it, when an old shape can no longer be answered.
pub const OLDEST_SUPPORTED_SCHEMA_VERSION: u32 = 0;

/// Everything the core needs to recognize a file as belonging to a
/// language, with no knowledge of which language it is.
///
/// Replaces what `fg_core::Language` hardcodes today: its `from_extension`
/// map, its `display_name`, and its `from_filename` special case. That
/// last one is why `filename_patterns` exists at all — a bare `Dockerfile`
/// has no extension to key off, and real projects write it as
/// `Dockerfile`, `Dockerfile.dev` and `dev.Dockerfile` interchangeably, so
/// extension matching alone cannot recognize it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageContribution {
    pub id: LanguageId,
    /// How the language is named in the UI — the status bar's language
    /// indicator. Kept separate from `id` so that renaming what users see
    /// never silently changes the key other contributions match on.
    pub display_name: String,
    /// Extensions with no leading dot, lowercase: `["yml", "yaml"]`.
    pub file_extensions: Vec<String>,
    /// Whole-filename patterns, for files an extension cannot identify.
    pub filename_patterns: Vec<FilenamePattern>,
    /// How a line is commented out in this language (Ctrl+/). Both empty
    /// means the language has no comments (plain JSON), and Ctrl+/ does
    /// nothing in its files.
    pub comments: CommentTokens,
}

/// A language's comment delimiters. Ctrl+/ prefers `line`; a language with
/// only `block` (HTML, CSS, XML) gets each touched line wrapped on its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentTokens {
    /// The line comment marker, with no trailing space: `//`, `#`.
    pub line: Option<String>,
    /// The block comment's opening and closing markers: `("/*", "*/")`.
    pub block: Option<(String, String)>,
}

impl CommentTokens {
    pub fn line(marker: &str) -> Self {
        Self { line: Some(marker.to_string()), block: None }
    }

    pub fn block(open: &str, close: &str) -> Self {
        Self { line: None, block: Some((open.to_string(), close.to_string())) }
    }

    /// `//` line comments and `/* */` blocks, the C family's pair.
    pub fn c_style() -> Self {
        Self { line: Some("//".to_string()), block: Some(("/*".to_string(), "*/".to_string())) }
    }
}

/// A whole-filename match, for languages whose files may carry no usable
/// extension. Case-insensitive on `stem`, because a lowercase `dockerfile`
/// is common on case-sensitive filesystems, but never on the surrounding
/// free text: a stage suffix like `.dev` is user-chosen, not a keyword.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilenamePattern {
    /// The filename is exactly `stem`.
    Exact { stem: String },
    /// `stem`, or `stem.<anything>`, or `<anything>.stem` — the three
    /// spellings real Dockerfiles appear as.
    StemWithAffix { stem: String },
}

impl FilenamePattern {
    /// Whether `filename` (a bare file name, not a path) matches.
    pub fn matches(&self, filename: &str) -> bool {
        let lower = filename.to_lowercase();
        match self {
            Self::Exact { stem } => lower == stem.to_lowercase(),
            Self::StemWithAffix { stem } => {
                let stem = stem.to_lowercase();
                lower == stem
                    || lower.starts_with(&format!("{stem}."))
                    || lower.ends_with(&format!(".{stem}"))
            }
        }
    }
}

/// A tree-sitter grammar plus the highlight query that goes with it.
///
/// Carries its own `highlight_query` rather than leaving it to a separate
/// contribution because a query is written against one specific grammar's
/// node names and is meaningless apart from it — splitting them would
/// invite pairing a query with a grammar it cannot compile against.
#[derive(Debug, Clone)]
pub struct GrammarContribution {
    pub language_id: LanguageId,
    pub source: GrammarSource,
    /// Tree-sitter query source (`.scm`). `None` means the language parses
    /// but paints unhighlighted, which is already how this codebase treats
    /// a file with no grammar at all.
    pub highlight_query: Option<String>,
    /// Which of this grammar's node kinds mean what to the editor. Travels
    /// with the grammar for the same reason the query does: a node name is
    /// one grammar's vocabulary and means nothing against another's.
    pub node_kinds: NodeKinds,
}

/// The node kinds an editor feature needs to name, per grammar.
///
/// Every field defaults to empty, and empty means "this feature is a no-op
/// for this language" — which is exactly how the core treated a language it
/// had no entry for when these lists were hardcoded. A new grammar is
/// therefore never *wrong* here, only quiet, until its author fills it in
/// against the grammar's own `node-types.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeKinds {
    /// Declarations whose header line sticky scroll pins while their body
    /// scrolls underneath. Declarations only, not control flow — matching
    /// what mainstream editors pin by default.
    pub scopes: Vec<String>,
    /// Nodes whose body collapses when folded: the *bodies* and block
    /// comments, not the declarations in `scopes`, since folding hides what
    /// sits between the delimiters and leaves the opening line (where the
    /// fold marker is) visible.
    pub foldable: Vec<String>,
    /// The node kind one import statement is, for folding an import block
    /// as a unit. `None` disables that.
    pub import: Option<String>,
}

/// Where a grammar's parser comes from.
///
/// Both arms are real and both are needed: Phase 3 moves today's grammars
/// off `Builtin` and onto `SharedLibrary`, but `Builtin` does not go away,
/// because an extension compiled into the binary (which is every extension
/// in Phase A) has no reason to pay for a runtime load.
#[derive(Clone)]
pub enum GrammarSource {
    /// Linked into the binary, as every grammar is today.
    Builtin(LanguageFn),
    /// Loaded at runtime from a shared library exporting `symbol`.
    ///
    /// Verified workable against the pinned tree-sitter before this API
    /// was written — see `PLAN.md` Track 24 Checkpoint 0 for the spike,
    /// its measured 150µs load cost, and the two constraints it surfaced:
    /// the loaded library must outlive every tree parsed with it (so
    /// unloading is not supported), and a grammar's ABI version must be
    /// checked against this build's accepted range rather than assumed.
    SharedLibrary { path: PathBuf, symbol: String },
}

impl std::fmt::Debug for GrammarSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // `LanguageFn` is a bare function pointer with no useful
            // representation, so naming the arm is all this can honestly say.
            Self::Builtin(_) => f.write_str("Builtin(..)"),
            Self::SharedLibrary { path, symbol } => f
                .debug_struct("SharedLibrary")
                .field("path", path)
                .field("symbol", symbol)
                .finish(),
        }
    }
}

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
    /// How to install the server from bytes the extension carries. `None`
    /// for a server the user provides themselves.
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
}

/// How an extension says to actually start one of its servers, computed from
/// the `ServerStartContext` the core supplies.
#[derive(Debug, Clone)]
pub struct ResolvedServerStart {
    pub binary: PathBuf,
    pub args: Vec<String>,
    /// `initializationOptions`, as unparsed JSON. `None` sends none.
    pub initialization_options: Option<String>,
    /// Opaque string the core stores as a restart-detection key. If this
    /// value differs from the previously stored one the running session is
    /// retired and a new one started. An empty string means "never restart
    /// because of environment changes" — correct for servers whose
    /// configuration is entirely static.
    pub restart_key: String,
}

/// What one extension contributes, gathered in one place.
///
/// An extension builds this and hands it over; it does not reach into the
/// registry itself. Keeping registration a single handover rather than a
/// sequence of calls means a contribution set can be validated as a whole
/// (and rejected as a whole) before any of it is visible to the core —
/// there is no state in which half an extension is registered.
#[derive(Debug, Default)]
pub struct Contributions {
    pub languages: Vec<LanguageContribution>,
    pub grammars: Vec<GrammarContribution>,
    pub language_servers: Vec<LanguageServerContribution>,
    pub build_tools: Vec<BuildToolContribution>,
    /// External static-analysis tools (`Extension::run_analyzer`).
    pub analyzers: Vec<AnalyzerContribution>,
    /// Sampling profilers (`Extension::profiler_command`).
    pub profilers: Vec<ProfilerContribution>,
    /// Kinds of runtime the user keeps an inventory of (Settings lists one
    /// entry per kind).
    pub runtimes: Vec<RuntimeContribution>,
    pub scaffolds: Vec<ScaffoldContribution>,
    /// Languages this extension finds HTTP routes in (`Extension::
    /// http_routes`). Declared up front so a project-wide route scan parses
    /// only the files someone can answer for, rather than every file it
    /// has a grammar for. Several extensions may name the same language —
    /// two web frameworks on one language is ordinary — and each is asked.
    pub http_route_languages: Vec<LanguageId>,
    /// Languages whose library types this extension tells the members of
    /// (`Extension::type_library`), which only a project with files in one of
    /// them has opened.
    pub type_library_languages: Vec<LanguageId>,
    /// The files in the project's folder, besides its build files, after a
    /// change of which `Extension::type_library` is to be asked again.
    pub type_library_files: Vec<String>,
    /// Languages whose files declare functions outside of any type
    /// (`Extension::free_members`). Only their files are read for these.
    pub free_member_languages: Vec<LanguageId>,
    /// Languages whose files are read for the types they declare
    /// (`Extension::declared_types`), which completion offers in other files.
    pub declared_type_languages: Vec<LanguageId>,
    /// How the editor debugs a language — what decides which files get a
    /// breakpoint gutter and how a session is started.
    pub debug_adapters: Vec<DebugAdapterContribution>,
    /// Directory names that mark a source root (`java`, `kotlin`): everything
    /// single-child beneath one is package structure, which the project tree
    /// shows joined with `.` instead of `/`.
    pub source_root_dir_names: Vec<String>,
    /// The glyph the project tree and tabs draw beside a language's files.
    pub file_icons: Vec<FileIcon>,
    /// Where one language's files hold text in another (a `<script>` in a
    /// Svelte or HTML file).
    pub injections: Vec<InjectionContribution>,
    /// Language-server command names whose first argument is a
    /// `WorkspaceEdit` for the client to apply (what jdtls sends for
    /// "Organize imports" in place of a `CodeAction` with an `edit`).
    pub workspace_edit_commands: Vec<String>,
    /// Changes offered on save, each a setting (`Extension::save_action_edits`).
    pub save_actions: Vec<SaveActionContribution>,
    /// Settings of one project, edited in Settings > Project Settings.
    pub project_settings: Vec<ProjectSettingContribution>,
}

/// Where a language's files embed other languages, as a tree-sitter query over
/// the language's own grammar.
///
/// A pattern captures the embedded text as `@injection.content` and names the
/// language it is written in with `(#set! injection.language "css")`, where
/// the name is a registered language id. A pattern may test the surrounding
/// nodes with the usual predicates (`#eq?`, `#any-of?`). Of several patterns
/// that capture the same text, the last wins, so a general pattern goes first
/// and the specific ones after it. A name nobody registered injects nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectionContribution {
    /// The language whose files hold the embedded text — the one the query is
    /// written against.
    pub language_id: LanguageId,
    pub query: String,
}

/// The icon drawn beside the files of one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIcon {
    pub language_id: LanguageId,
    /// A Nerd Fonts codepoint: the app embeds that symbols font, so the glyph
    /// looks the same on every machine.
    pub glyph: char,
}

/// A debugger for one language. It debugs what the build tools of the extension
/// that contributes it run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugAdapterContribution {
    pub language_id: LanguageId,
    /// The `adapterID` sent in the DAP `initialize` request.
    pub adapter_id: String,
    pub start: DebugAdapterStart,
    /// Other languages whose code runs in the same programs, for an adapter
    /// that runs in a language server. The adapter does
    /// not read their files: it is given [`Extension::debug_stand_in`] for one
    /// with breakpoints, and evaluates no expression of theirs, so they have no
    /// conditions and no log points.
    pub also_debugs: Vec<LanguageId>,
    /// The exceptions it can pause on, for the user to choose from.
    pub exception_filters: Vec<ExceptionFilter>,
    /// Whether it can pause on the exceptions of chosen classes alone
    /// ([`ExceptionChoice::classes`]). They are types of `language_id`.
    pub pauses_by_class: bool,
    /// The classes of exceptions to offer by name besides the project's
    /// ([`Extension::declared_types`]) and those of its libraries
    /// ([`Extension::type_library`]).
    pub known_exceptions: Vec<String>,
}

/// The exceptions the user has a debug adapter pause on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExceptionChoice {
    /// The kinds ([`ExceptionFilter::id`]).
    pub filters: Vec<String>,
    /// Of those only these classes and the ones that extend them, each by its
    /// name in full as the source writes it (`shop.Orders.Missing`). Empty for
    /// all of them.
    pub classes: Vec<String>,
}

/// A kind of exception a debug adapter can pause on where it is thrown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionFilter {
    /// What the DAP request `setExceptionBreakpoints` calls it.
    pub id: String,
    /// What it is called in the menu, by language.
    pub labels: Vec<LocalizedText>,
    /// Whether it is chosen until the user says otherwise.
    pub is_default: bool,
}

/// A command for a language server (`workspace/executeCommand`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub command: String,
    /// Its arguments, as unparsed JSON.
    pub arguments: Vec<String>,
}

/// How a debug adapter is started, and which of the two, it or the program to
/// debug, waits for the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugAdapterStart {
    /// The language server of [`DebugAdapterContribution::language_id`] runs it:
    /// this `workspace/executeCommand` is answered with the TCP port the
    /// adapter listens on. The adapter connects to the program.
    LanguageServer { command: String },
    /// A process of its own ([`Extension::debug_adapter_command`]) that speaks
    /// DAP on its standard input and output, one for each session.
    Process {
        /// The event whose body's `port` is where the adapter waits for the
        /// program to connect.
        waiting_event: String,
        /// How the user installs it (`pip install debugpy`), told when it does
        /// not start.
        install: String,
    },
}

/// What a debug session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugTarget<'a> {
    /// The project's own program, as [`Extension::run_command`] launches it.
    Program(&'a RunSpec),
    /// The tests a filter names, as [`Extension::test_command`] runs them.
    Tests(&'a str),
    /// All of the project's tests, as [`BuildTask::Test`] runs them.
    AllTests,
}

/// Where a debug adapter reaches a program that is waiting for it. One that
/// waits for the program itself ([`DebugAdapterStart::Process`]) is to listen
/// there, on a port of its choice (`0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugAttach {
    pub host: String,
    pub port: u16,
    /// Folders where the adapter finds the names of
    /// [`Extension::debug_source_names`], for the files it does not read.
    pub source_roots: Vec<PathBuf>,
}

/// One extension.
///
/// In Phase A every implementor is a module compiled into the binary
/// (`spring` being the first and, for now, only one). Phase B adds
/// implementors backed by something loaded at runtime, which is why this
/// is a trait rather than a struct: the core consumes extensions through
/// it without knowing which kind it has.
pub trait Extension: Send + Sync {
    fn manifest(&self) -> ExtensionManifest;
    fn contributions(&self) -> Contributions;

    /// What this extension needs to be allowed to do. The registry refuses
    /// contributions that need more than is declared here, so the default —
    /// nothing — is right for a purely declarative extension.
    fn capabilities(&self) -> Vec<Capability> {
        Vec::new()
    }

    /// Every JDK this extension knows about on this machine — populated by
    /// extensions that know how to scan for JDKs (the spring extension is
    /// the canonical one). Called once per frame so the background scan
    /// result lands without a session restart.
    ///
    /// The default returns an empty list, correct for extensions that do
    /// not work with the JVM at all.
    fn installed_runtimes(&self) -> Vec<InstalledRuntime> {
        Vec::new()
    }

    /// How to start server `server_id`, given runtime `context`. Called
    /// every frame so the extension can react to environment changes
    /// (completed JDK scans, changed settings) by returning a different
    /// `restart_key`.
    ///
    /// `None` — the default — means "start it as declared": the registry
    /// then builds the start from the `LanguageServerContribution` it
    /// already holds (see `Registry::resolve_server_start`), which is right
    /// for a server whose configuration is fully static. Extensions with
    /// dynamic init options (jdt.ls runtimes, debug bundles) override this.
    /// The default used to rebuild this extension's whole `contributions()`
    /// on every call just to find one server, which is per-frame work.
    fn resolve_server_start(&self, _server_id: &str, _context: &ServerStartContext) -> Option<Result<ResolvedServerStart, String>> {
        None
    }

    /// Whether this machine can run server `server_id` (a missing or too-old
    /// runtime, say), checked before its archive is downloaded. `Err` is a
    /// message for the user. Blocking: called off the UI thread.
    fn check_server_prerequisites(&self, _server_id: &str) -> Result<(), String> {
        Ok(())
    }

    /// The process of debug adapter `adapter_id` for the project at
    /// `project_root` ([`DebugAdapterStart::Process`]). `None`, the default, for
    /// an adapter this extension does not own; `Err` is a message for the user.
    fn debug_adapter_command(&self, _adapter_id: &str, _project_root: &Path) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// The DAP `attach` arguments, as unparsed JSON, for debug adapter
    /// `adapter_id`. `None` — the default — for an adapter this extension
    /// does not own.
    fn debug_attach_arguments(&self, _adapter_id: &str, _attach: &DebugAttach) -> Option<String> {
        None
    }

    /// A log point's `message`, whose `{expression}`s the adapter replaces by
    /// their values, as debug adapter `adapter_id` must be sent it for the rest
    /// to be printed as typed. `None` — the default — sends it unchanged.
    fn debug_log_message(&self, _adapter_id: &str, _message: &str) -> Option<String> {
        None
    }

    /// What to tell the language server that runs debug adapter `adapter_id`
    /// before the adapter is told to pause on the exceptions `chosen`, such as
    /// whose are to be passed over. `None`, the default, when there is nothing to
    /// tell.
    fn debug_exception_settings(&self, _adapter_id: &str, _chosen: &ExceptionChoice) -> Option<ServerCommand> {
        None
    }

    /// The arguments of the DAP request `setExceptionBreakpoints`, as unparsed
    /// JSON, that have debug adapter `adapter_id` pause on the exceptions
    /// `chosen`. `None`, the default, names the kinds alone, for an adapter that
    /// knows of the classes from elsewhere or not at all.
    fn debug_exception_arguments(&self, _adapter_id: &str, _chosen: &ExceptionChoice) -> Option<String> {
        None
    }

    /// The process that performs `task` for build tool `tool_id`, or `None`
    /// when this extension does not own that tool, or owns it but has no
    /// support for that particular task (coverage being the realistic case).
    ///
    /// Every build-tool method below is defaulted to "nothing", so an
    /// extension that contributes no build tool implements none of them.
    fn build_command(&self, _tool_id: &str, _project_root: &Path, _task: BuildTask) -> Option<CommandSpec> {
        None
    }

    /// The process that runs only the tests `filter` names for build tool
    /// `tool_id`: a class (`com.example.CalcTest`), or one test in it
    /// (`com.example.CalcTest#addIsBroken`). `None` when this extension does
    /// not own that tool or cannot narrow its test run.
    fn test_command(&self, _tool_id: &str, _project_root: &Path, _filter: &str) -> Option<CommandSpec> {
        None
    }

    /// The process that hands `arguments` to the program of build tool
    /// `tool_id`, as its command line takes them: Maven goals, Gradle tasks,
    /// `run <script>` of a package manager. `None` when this extension does not
    /// own that tool, or it runs no tasks.
    fn task_command(&self, _tool_id: &str, _project_root: &Path, _arguments: &[String]) -> Option<CommandSpec> {
        None
    }

    /// The process that launches the project's own program for `run`.
    /// `Some(Err(..))` when the tool owns this but could not assemble the
    /// launch (classpath resolution failed, no runnable module).
    fn run_command(&self, _tool_id: &str, _project_root: &Path, _run: &RunSpec) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// The process that runs `target` to be debugged. The program it starts
    /// must connect to `127.0.0.1:port` as soon as it starts, speak its
    /// debugger protocol there, and wait to be resumed; every such program
    /// connects on its own (a test run may start several, one after another).
    /// It dials out, rather than listening, so that no free port has to be
    /// guessed and its arrival is what says it is ready.
    ///
    /// `None` when this extension does not own that tool or cannot debug
    /// `target` with it; `Some(Err(..))` as for [`Extension::run_command`].
    fn debug_command(
        &self,
        _tool_id: &str,
        _project_root: &Path,
        _target: DebugTarget<'_>,
        _port: u16,
    ) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// Where `tool_id`'s own build drops compiled output under
    /// `project_root`. Not verified to exist — a project that has not been
    /// built yet simply has nothing there, which callers interpret
    /// themselves.
    fn classes_dir(&self, _tool_id: &str, _project_root: &Path) -> Option<PathBuf> {
        None
    }

    /// The project's full runtime path, compiled output included, most
    /// specific first.
    fn runtime_classpath(&self, _tool_id: &str, _project_root: &Path) -> Option<Result<Vec<PathBuf>, String>> {
        None
    }

    /// A tolerant classpath for metadata scanning — see
    /// [`BuildToolHandle::analysis_classpath`]. Defaults to nothing found
    /// rather than to `runtime_classpath`, since "strict resolution, errors
    /// surfaced" and "best effort, silence on failure" are genuinely
    /// different jobs and quietly conflating them would make a background
    /// scan able to fail a user-initiated Run.
    fn analysis_classpath(&self, _tool_id: &str, _project_root: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    /// The diagnostic `line` of `tool_id`'s own build output names, if any.
    /// Called once per output line as it arrives, so it must stay cheap and
    /// must never touch the filesystem.
    fn parse_build_output_line(&self, _tool_id: &str, _line: &str) -> Option<BuildProblem> {
        None
    }

    /// The coverage report the last coverage run wrote, read and resolved to
    /// real source files. `None` when the tool has no coverage support at
    /// all; `Err` when a report was expected but could not be read.
    fn coverage_results(&self, _tool_id: &str, _project_root: &Path) -> Option<Result<CoverageReport, String>> {
        None
    }

    /// Every test case the last test run reported. Empty rather than `None`
    /// — "the test task never ran" and "it ran and reported nothing" are
    /// both ordinary, and neither is an error worth a separate arm.
    fn test_results(&self, _tool_id: &str, _project_root: &Path) -> Vec<TestCase> {
        Vec::new()
    }

    /// The tests that a command of [`Extension::task_command`], run in `dir`
    /// from `since` on, reported. Empty — the default — when it ran none.
    fn task_tests(&self, _tool_id: &str, _dir: &Path, _since: SystemTime) -> Vec<TestCase> {
        Vec::new()
    }

    /// `command`, one of this extension's test runs, debugged or not, with
    /// `arguments` for the runtime the tests run in (JVM options), added to
    /// those the project gives it. `None` — the default — when the tool has no
    /// way to hand them over.
    fn with_test_runtime_arguments(
        &self,
        _tool_id: &str,
        _command: CommandSpec,
        _arguments: &[String],
    ) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// Whether `case` is one a test run narrowed to `filter` (the string
    /// [`Extension::test_command`] was given) covers. The report may hold
    /// more than the run did (Maven keeps the reports of earlier runs), so
    /// the tool that wrote it says which rows belong. Defaults to every case:
    /// a report that holds only what ran needs no narrowing.
    fn test_case_matches(&self, _tool_id: &str, _case: &TestCase, _filter: &str) -> bool {
        true
    }

    /// The filter for [`Extension::test_command`] that runs `failed` again,
    /// tests of the last run. It may cover more than those, where a report does
    /// not tell what a test is called in the source, but never fewer. `ran` is
    /// the filter of that run, `None` when it was of the whole project: it says
    /// which file the tests are in, where the report does not. `None` when the
    /// tool cannot narrow a run to them.
    fn failed_tests_filter(&self, _tool_id: &str, _project_root: &Path, _failed: &[&TestCase], _ran: Option<&str>) -> Option<String> {
        None
    }

    /// The files a new project of `spec`'s own kind needs, as `(path
    /// relative to the project root, contents)` pairs. Pure generation —
    /// writing them to disk is the core's job (`fg_core::write_scaffold`),
    /// which keeps "refuse to scaffold into a non-empty directory" one rule
    /// in one place rather than a promise every extension has to keep.
    ///
    /// `None` when this extension does not scaffold that build tool/language
    /// pair.
    fn scaffold_files(&self, _spec: &ScaffoldSpec) -> Option<Vec<(PathBuf, String)>> {
        None
    }

    /// Starter content for a file just created at `file_path` in
    /// `project_root`, which this extension's `language_id` claims — a class
    /// declaration and `package` line, say. `None` when it has nothing
    /// useful to put there, and the file starts empty.
    fn new_file_template(&self, _language_id: &str, _project_root: &Path, _file_path: &Path) -> Option<String> {
        None
    }

    /// Which runtime release `project_root` declares, read from whatever
    /// build files this extension understands. `None` means "nothing I
    /// recognize says", which is a normal answer and leaves the decision to
    /// whoever asked.
    fn project_release(&self, _project_root: &Path) -> Option<ProjectRelease> {
        None
    }

    /// The named group of sources `file` belongs to in a project that splits
    /// its code by platform or role (`commonMain`, `jvmTest`), as shown beside
    /// the file's language. `None` — the default — for a file this extension
    /// has no such notion for, including every file of an ordinary project.
    /// Reads the project's build files, so ask once per file opened, not per
    /// frame.
    fn source_set(&self, _project_root: &Path, _file: &Path) -> Option<String> {
        None
    }

    /// The extra jobs this extension offers for the project at `project_root`
    /// (a Gradle task per target). Empty — the default — when it recognizes
    /// nothing. Reads build files, so ask when a list is about to be shown,
    /// not per frame.
    fn project_tasks(&self, _project_root: &Path) -> Vec<ProjectTask> {
        Vec::new()
    }

    /// The task that runs the tests `file`'s source set covers (a platform's
    /// tests for a file of that platform, every target's for common code), if
    /// this extension has one. Reads build files, so ask on a command.
    fn file_task(&self, _project_root: &Path, _file: &Path) -> Option<ProjectTask> {
        None
    }

    /// The tests reported in `report_dirs`, the directories a [`ProjectTask`]
    /// of this extension named. Empty — the default — when there are none.
    fn task_test_results(&self, _report_dirs: &[PathBuf]) -> Vec<TaskTestResult> {
        Vec::new()
    }

    /// Problems in `file`, whose text is `source`, that need the project
    /// around it to see (an `expect` with no `actual`). Empty — the default —
    /// when there are none. Asked when a file opens, reloads or is saved, off
    /// the UI thread, never per keystroke: it may read many files.
    fn file_diagnostics(&self, _project_root: &Path, _file: &Path, _source: &str) -> Vec<FileDiagnostic> {
        Vec::new()
    }

    /// The declarations that stand for the one at `byte` in `file`, whose text
    /// is `source`: the `actual`s of an `expect`, or the `expect` of an
    /// `actual`. Empty — the default — when `byte` is not on such a
    /// declaration. Scans the project's sources, so it answers an explicit
    /// request (a command), never a frame.
    fn counterparts(&self, _project_root: &Path, _file: &Path, _source: &str, _byte: usize) -> Vec<Counterpart> {
        Vec::new()
    }

    /// Declarations the identifier at `byte` in `file` (whose text is `source`)
    /// may refer to, for a go-to-definition a language server could not
    /// answer: a server that misreads the project's layout resolves nothing
    /// for a call to a Kotlin Multiplatform `expect`, say. Empty — the default
    /// — when there are none. Reads the project's sources, so it answers an
    /// explicit request, never a frame.
    fn definitions(&self, _project_root: &Path, _file: &Path, _source: &str, _byte: usize) -> Vec<Counterpart> {
        Vec::new()
    }

    /// Changes to the project's own files that would make the error at `byte`
    /// in `file` (whose text is `source`) go away: adding the dependency an
    /// unresolved `import` comes from. Empty — the default — when there are
    /// none. Asked once each time the caret reaches a line with an error, so
    /// it may read a build file but must not run anything.
    fn project_fixes(
        &self,
        _language_id: &str,
        _project_root: &Path,
        _file: &Path,
        _source: &str,
        _byte: usize,
    ) -> Vec<ProjectFix> {
        Vec::new()
    }

    /// Changes to the project's own files that would make a failed build of
    /// `tool_id`'s succeed: the setting that keeps a code generator from
    /// running, say. `problems` are those its output named
    /// ([`Self::parse_build_output_line`]). Empty — the default — when there are
    /// none. Asked once when a build fails, so it may read a build file but must
    /// not run anything. [`Self::apply_project_fix`] applies them too, and then
    /// the project is built anew ([`BuildTask::Rebuild`]).
    fn failed_build_fixes(&self, _tool_id: &str, _project_root: &Path, _problems: &[BuildProblem]) -> Vec<ProjectFix> {
        Vec::new()
    }

    /// `text`, the current text of `fix.file`, with one of this extension's
    /// own `project_fixes` applied. `None` when it no longer applies, and for
    /// another extension's fix.
    fn apply_project_fix(&self, _fix: &ProjectFix, _text: &str) -> Option<String> {
        None
    }

    /// Whether a language server's diagnostic on `file` is wrong because the
    /// server does not understand the project's layout, and should be dropped.
    /// `code` and `message` are the server's own. False — the default — for
    /// everything, so a server's diagnostics are shown unless an extension
    /// knows better. Asked once per published diagnostic, so it must return
    /// without touching the disk for a `code` it has no opinion on.
    fn is_spurious_server_diagnostic(&self, _project_root: &Path, _file: &Path, _code: &str, _message: &str) -> bool {
        false
    }

    /// The 0-based lines of `source` that declare something with
    /// [`counterparts`](Self::counterparts) — where the gutter puts its marker.
    /// Empty — the default — when there are none. Reads the text alone, no
    /// project, because it is asked again after every edit; whether a
    /// declaration really has a counterpart is `counterparts`' question, asked
    /// when the marker is clicked.
    fn counterpart_lines(&self, _source: &str) -> Vec<usize> {
        Vec::new()
    }

    /// Every runnable entry point and test in `source`, whose parse `tree` the
    /// editor already built — in source order.
    ///
    /// Takes the tree rather than only the text on purpose: this is asked
    /// again on every edit to a file, and re-parsing it here would put a
    /// second full parse on the keystroke path. `file` is the file's path,
    /// which some toolchains need: a JVM top-level function compiles into a
    /// class named after the *file*, and a script is run by its path.
    fn run_targets(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _file: &Path,
    ) -> Vec<RunTarget> {
        Vec::new()
    }

    /// The test filter (in the notation of this extension's
    /// `BuildToolHandle::test_command`) that runs every test in `file`, whose
    /// markers this extension reported as `targets` — what a tab's "Run Tests
    /// in File" runs. `None` when the file has no tests, or when no one filter
    /// covers them all.
    fn file_test_filter(&self, _file: &Path, _targets: &[RunTarget]) -> Option<String> {
        None
    }

    /// Every HTTP route declared in `source`, whose parse `tree` the editor
    /// built, in source order. Asked only for the languages this extension
    /// listed in `Contributions::http_route_languages`.
    fn http_routes(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str) -> Vec<HttpRoute> {
        Vec::new()
    }

    /// The type whose body `byte` sits in, innermost first. `None` outside
    /// any type, and for every language this extension does not own.
    fn enclosing_type(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _byte: usize,
    ) -> Option<TypeDeclaration> {
        None
    }

    /// The simple name of the one type `type_name` (declared in `source`)
    /// extends or implements first — where "Override Method" and completion
    /// look for inherited members.
    fn supertype(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _type_name: &str) -> Option<String> {
        None
    }

    /// Every type `type_name` (declared in `source`) extends or implements, the
    /// one [`Self::supertype`] names first, and the one every type has in common
    /// last. None has steps. After them come, with [`MemberView::Outside`], the
    /// types it does not extend but has the methods of, by delegating to them.
    fn supertypes(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _type_name: &str) -> Vec<ReceiverType> {
        Vec::new()
    }

    /// The other languages whose types a `language_id` file uses like its own,
    /// so that a type may be declared in a project file of any of them.
    fn languages_read_by(&self, _language_id: &str) -> Vec<LanguageId> {
        Vec::new()
    }

    /// `type_name`'s own members as `view` sees them, in source order —
    /// only what the declaration in `source` itself declares, never
    /// inherited ones (the core walks to the supertype itself, through
    /// `supertype`).
    ///
    /// They are named and typed as a file of the language `reader` writes
    /// them: `language_id` itself, or one that reads its types
    /// ([`Self::languages_read_by`]).
    fn type_members(
        &self,
        _reader: &str,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _type_name: &str,
        _view: MemberView,
    ) -> Vec<TypeMember> {
        Vec::new()
    }

    /// What is written right before a `.` at `byte` resolves to: the type to
    /// list members of, and from which side. `receiver` is its last word,
    /// empty when it ends in something else, such as a call's `)`; the rest
    /// is read from `source` (`ReceiverType::steps`). `None` when it cannot
    /// be resolved syntactically, which closes completion quietly rather than
    /// guessing.
    fn receiver_type(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _byte: usize,
        _receiver: &str,
    ) -> Option<ReceiverType> {
        None
    }

    /// What the word that starts at `byte`, written alone, may be a member of,
    /// the nearest first: what `this` is in each function around it, and the
    /// type around. Empty where no value is written, and for every language this
    /// extension does not own.
    fn implicit_receivers(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Vec<ReceiverType> {
        Vec::new()
    }

    /// What `this` is at `byte` and around it, the nearest first, whatever is
    /// written there: the types whose [`Self::member_extensions`] can be used.
    fn receivers_around(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Vec<ReceiverType> {
        Vec::new()
    }

    /// What the call whose arguments start at `start`, right after their `(`,
    /// may be of, the likeliest first: the core shows the parameters of the
    /// first that has any method. Empty for anything that is no call.
    fn call_targets(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _start: usize) -> Vec<CallTarget> {
        Vec::new()
    }

    /// What the word or the operator that starts at `byte` may name of what
    /// extends a type ([`FreeMember::extends`]): each type with the name to look
    /// for, which is another one than the word where `http { }` stands for
    /// `http.invoke { }`, and `a + b` for `a.plus(b)`. Each list is of one name
    /// that is needed there, its targets the likeliest first: a `var` with `by`
    /// needs a `getValue` and a `setValue`. The core offers the imports of those
    /// the file does not have. Empty where nothing is called and for every
    /// language without such functions.
    fn extension_targets(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Vec<Vec<CallTarget>> {
        Vec::new()
    }

    /// A parameter as `language_id` writes it, `Long id` or `id: Long`. Either
    /// part may be empty when it is not known. `None` for a language that is
    /// not this extension's.
    fn parameter_text(&self, _language_id: &str, _type_text: &str, _name: &str) -> Option<String> {
        None
    }

    /// The type of the member `step` that `type_name`'s declaration in
    /// `source` has: a field's, what a method returns, or a type declared in
    /// it. The answer may have `steps` of its own, for a member whose type is
    /// that of the value it is given. `None` when it declares no such member
    /// itself (the core asks its supertypes next) or the file does not tell
    /// the type.
    ///
    /// `step` is written in a file of the language `reader`, as in
    /// [`Self::type_members`]; the answer is about `source`.
    fn member_type(
        &self,
        _reader: &str,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _type_name: &str,
        _step: &MemberStep,
    ) -> Option<ReceiverType> {
        None
    }

    /// Whether [`Self::member_type`] tells more once `step.given` has the types
    /// of the values it is called with, as for the generic `Reply.ok(order)`.
    /// They are not looked for otherwise.
    fn member_depends_on_arguments(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _type_name: &str,
        _step: &MemberStep,
    ) -> bool {
        false
    }

    /// The functions and properties `source`, the file at `path`, declares
    /// outside of any type, in source order. Called for every file of the
    /// languages in `Contributions::free_member_languages`, off the UI thread,
    /// and for the one being edited.
    fn free_members(&self, _language_id: &str, _path: &Path, _tree: &tree_sitter::Tree, _source: &str) -> Vec<FreeMember> {
        Vec::new()
    }

    /// Whether `source` may have any [`Self::free_members`], told without a
    /// parse: most files of a project have none.
    fn may_have_free_members(&self, _language_id: &str, _source: &str) -> bool {
        true
    }

    /// The types `source`, the file at `path`, declares outside of any other,
    /// each a [`FreeMember`] of the kind [`MemberKind::Type`] that extends none,
    /// with a `lambda` when a function may stand for a value of it. Then the
    /// methods that any file may call without a value of such a type, each with
    /// the type as its [`FreeMember::holder`].
    /// Called for every file of the languages in
    /// `Contributions::declared_type_languages`, off the UI thread, and without
    /// a tree: a project has thousands of files, and parsing one takes far
    /// longer than finding these. Those of any other language are read only
    /// where the user names the classes of exceptions to pause on.
    fn declared_types(&self, _language_id: &str, _path: &Path, _source: &str) -> Vec<FreeMember> {
        Vec::new()
    }

    /// The function that `member`, whose `lambda` is `told_by` a type that
    /// `source` declares outside of any other, is given last. `None` when that
    /// type is no function's.
    fn declared_lambda(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _member: &TypeMember) -> Option<TakenLambda> {
        None
    }

    /// What the word that starts at `byte` may name of what other files
    /// declare. `None` where it names nothing of theirs: in a comment or a
    /// string, after a `.`, or where it is the name of a new declaration.
    fn name_site(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Option<NameSite> {
        None
    }

    /// Where `source` names types that nothing in it declares, each by the first
    /// part of its name: `Map` of `Map.Entry`. Not those written in full, and
    /// none that is not sure to be a type.
    fn types_in_use(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str) -> Vec<TypeInUse> {
        Vec::new()
    }

    /// The function that `described`, the `detail` a language server gives with a
    /// completion, writes the signature of: `fun retry(times: Int, by: () -> Unit)`.
    /// `None` when it is no function's, and for every language whose functions
    /// go in alike whatever they take.
    fn described_function(&self, _language_id: &str, _described: &str) -> Option<TypeMember> {
        None
    }

    /// Whether a file in another language that names a type of `language_id`
    /// has the static members the type inherits too: `Sub.MAX` of Java's.
    fn hands_down_statics(&self, _language_id: &str) -> bool {
        false
    }

    /// The names by which `source` calls what it imports under another one,
    /// each after its own in full: Kotlin's `import shop.toDto as asDto`.
    fn import_aliases(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str) -> Vec<(String, String)> {
        Vec::new()
    }

    /// What `this` is in the function that starts at byte `at` of `source`, one
    /// that a [`StepKind::This`] names. `None` when it is what it is around it.
    fn this_in_function(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _at: usize) -> Option<ReceiverType> {
        None
    }

    /// The names for what the word that starts at `byte` declares, the
    /// likeliest first: `order` for a variable of the type `Order`. Empty when
    /// nothing tells of one, `None` where the word declares nothing.
    fn declared_names(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Option<Vec<String>> {
        None
    }

    /// How a new parameter of the type `type_name` may be written, the likeliest
    /// first: Kotlin's `order: Order`. Asked where [`NameSite::is_parameter`].
    fn parameter_of_type(&self, _language_id: &str, _type_name: &str) -> Vec<String> {
        Vec::new()
    }

    /// Which of `types`, a type and those it extends, `member` extends: the
    /// first of them. They are named as in `FreeMember::extends`, by either kind
    /// of name. `up_from` gives the same for a type in the arguments of one of
    /// `types`: a `List<Order>` is a `List<Entity>` too.
    fn extended_type(
        &self,
        _language_id: &str,
        _member: &FreeMember,
        _types: &[String],
        _up_from: &dyn Fn(&str) -> Vec<String>,
    ) -> Option<usize> {
        None
    }

    /// `member` as a list shows it for a value of `types`, as
    /// [`Self::extended_type`] has them: with what they tell in place of its type
    /// parameters. `None` when they tell nothing.
    fn extending_member(&self, _language_id: &str, _member: &FreeMember, _types: &[String]) -> Option<TypeMember> {
        None
    }

    /// The functions and properties that `type_name` of `source` declares for
    /// the values of another type, which only have them where `this` is a
    /// `type_name`: `unaryPlus` in Kotlin's `class Page { fun String.unaryPlus() }`.
    fn member_extensions(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _type_name: &str) -> Vec<FreeMember> {
        Vec::new()
    }

    /// The type of `member`, one of the [`Self::free_members`] or the
    /// [`Self::member_extensions`] of `source`, as
    /// [`Self::member_type`] tells it for `step`. `types` are those of what it
    /// is called on, as [`Self::extended_type`] has them, and none for a member
    /// that extends no type.
    fn free_member_type(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _member: &FreeMember,
        _step: &MemberStep,
        _types: &[String],
    ) -> Option<ReceiverType> {
        None
    }

    /// [`Self::member_depends_on_arguments`], for [`Self::free_member_type`].
    fn free_member_depends_on_arguments(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _member: &FreeMember,
        _step: &MemberStep,
    ) -> bool {
        false
    }

    /// The type of the value at `range` of `source`, one a member
    /// is called with ([`GivenValue`]), or of what it returns if it is a
    /// function. The answer may have `steps`, as that of
    /// [`Self::receiver_type`].
    fn argument_type(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _range: std::ops::Range<usize>,
    ) -> Option<ReceiverType> {
        None
    }

    /// The type `written` stands for in `source`, seen as `view`: an answer of
    /// [`TypeLibrary::member_type`], which names the library's types in full and
    /// the others as `source` does.
    fn written_type(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _written: &str,
        _view: MemberView,
    ) -> Option<ReceiverType> {
        None
    }

    /// The types of the libraries of the project at `project_root`: the
    /// language's own and those in `classpath`, what the project's build tool
    /// resolved (`analysis_classpath`), empty while that is not known. Called
    /// off the UI thread, as it opens every one of them, and only for the
    /// languages in `Contributions::type_library_languages`.
    fn type_library(&self, _project_root: &Path, _classpath: &[PathBuf]) -> Option<std::sync::Arc<dyn TypeLibrary>> {
        None
    }

    /// How a debugger with a frame paused at `paused_byte` gets to the variable
    /// `byte` is on, for the editor to show its value. `None` when `byte` is on no variable,
    /// or on one that frame does not have, such as another method's variable
    /// of the same name.
    fn debug_variable_path(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _byte: usize,
        _paused_byte: usize,
    ) -> Option<DebugVariablePath> {
        None
    }

    /// The type of `name` when that is how many elements a value has, which the
    /// debugger tells with the value and not as a field of it: `length` of an
    /// array. `kind` is the value's type as the debugger writes it, `elements`
    /// how many it says there are (none, too, where it does not say).
    fn debug_element_count(&self, _language_id: &str, _kind: &str, _elements: usize, _name: &str) -> Option<String> {
        None
    }

    /// The paths, with `/`, under which a debug adapter that does not read
    /// `language_id` (`DebugAdapterContribution::also_debugs`) looks in the
    /// source folders for the file at `path` when the program pauses in its
    /// code. The first is the file's own. Asked of every such file of a project
    /// when a session starts, off the UI thread.
    fn debug_source_names(&self, _language_id: &str, _path: &Path, _source: &str) -> Vec<String> {
        Vec::new()
    }

    /// What such an adapter is given in place of the file at `path` to set
    /// breakpoints in it: a file in the adapter's own language that has, on each
    /// line, code of the class that line is compiled into.
    fn debug_stand_in(&self, _language_id: &str, _path: &Path, _source: &str) -> Option<String> {
        None
    }

    /// What a variable the debugger calls `name`, in code in `language_id`, is
    /// shown as. Empty for one the compiler made up, which is not shown. `None`,
    /// the default, for `name` itself.
    fn debug_variable_name(&self, _language_id: &str, _name: &str) -> Option<String> {
        None
    }

    /// Whether this extension generates code (`generate_code`) for
    /// `language_id` — asked before anything is parsed, so the editor can
    /// say "not for this kind of file" rather than "nothing found".
    fn generates_code(&self, _language_id: &str) -> bool {
        false
    }

    /// Every type in `source` with at least one field code generation can
    /// use, in source order, nested types included.
    fn types_with_fields(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str) -> Vec<TypeFields> {
        Vec::new()
    }

    /// The source text `request` asks for, each line indented with
    /// `indent_unit` — one block, ready to insert before a type body's
    /// closing delimiter. `Some("")` when the request produces nothing (a
    /// setter-only request over read-only fields), `None` when this
    /// extension does not generate code for `language_id`.
    fn generate_code(&self, _language_id: &str, _request: CodeGeneration<'_>, _indent_unit: &str) -> Option<String> {
        None
    }

    /// The process that profiles `request.pid` with the installed `launcher` of
    /// profiler `profiler_id`, writing collapsed stacks to `request.output_path`.
    /// `None` when this extension does not own that profiler.
    fn profiler_command(&self, _profiler_id: &str, _launcher: &Path, _request: &ProfileRequest) -> Option<CommandSpec> {
        None
    }

    /// Runs analyzer `analyzer_id` — one of this extension's own
    /// `Contributions::analyzers` — and reads back what it found. Called off
    /// the UI thread: this spawns the tool and waits for it. `Err` is a
    /// message for the user, for a run that failed rather than one that found
    /// nothing.
    fn run_analyzer(&self, _analyzer_id: &str, _run: &AnalyzerRun) -> Result<Vec<AnalyzerFinding>, String> {
        Err("this extension does not run that analyzer".to_string())
    }

    /// Verifies that `home` holds an install of runtime `runtime_id` — one of
    /// this extension's own `Contributions::runtimes` — by running it. Called
    /// off the UI thread. `Err` is a message for the user.
    fn detect_runtime(&self, _runtime_id: &str, _home: &Path) -> Result<RuntimeInstall, String> {
        Err("this extension does not recognize that runtime".to_string())
    }

    /// Every install of runtime `runtime_id` on this machine. Blocking (it
    /// spawns a process per candidate), so called off the UI thread.
    fn discover_runtimes(&self, _runtime_id: &str) -> Vec<RuntimeInstall> {
        Vec::new()
    }

    /// What there is to choose for `setting_id`, a [`ProjectSettingKind::Path`]
    /// of this extension's own `Contributions::project_settings`, in the
    /// project at `project_root`: likeliest first, each value as it is stored.
    /// Asked on the UI thread when the dialog opens, so it may look at the
    /// file system but starts no process.
    fn project_setting_options(&self, _setting_id: &str, _project_root: &Path) -> Vec<ProjectSettingOption> {
        Vec::new()
    }

    /// The edits save action `action_id` (one of this extension's
    /// `Contributions::save_actions`) makes to a `language_id` file whose text
    /// is `source` and whose tree is `tree`, before it is written. Empty when
    /// there is nothing to change, and for actions this extension does not own.
    fn save_action_edits(
        &self,
        _action_id: &str,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
    ) -> Vec<SaveEdit> {
        Vec::new()
    }

    /// The program that formats `file`, a `language_id` file of the project at
    /// `project_root`, the way the project asks for (its Prettier, its Ruff):
    /// it is given the text, which may not be saved yet, on its standard input
    /// and writes the formatted one to its standard output. `None` when the
    /// project names none, so that the language server is asked instead, and
    /// for languages this extension knows no formatter of. `Err` is a message
    /// for the user: the project names one that is not installed, and another's
    /// style would not be its own. Asked on the UI thread, so it may look at
    /// the file system but starts no process.
    fn formatter(&self, _language_id: &str, _project_root: &Path, _file: &Path) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// What the project at `project_root` checks `file`, a `language_id` file of
    /// its own, with. `None` when it is not set up for a linter, when that one is
    /// not installed, and for languages this extension knows no linter of.
    /// Asked on the UI thread, like [`Extension::formatter`].
    fn linter(&self, _language_id: &str, _project_root: &Path, _file: &Path) -> Option<Linter> {
        None
    }

    /// Reads what `linter`, an answer of [`Extension::linter`], wrote about
    /// `source`. `Err` is a message for the user: it did not get to check the
    /// file (its configuration is wrong, say).
    fn lint_findings(&self, _linter: &Linter, _source: &str, _stdout: &str, _stderr: &str) -> Result<Vec<LintFinding>, String> {
        Ok(Vec::new())
    }

    /// A documentation-comment skeleton for the declaration `byte` sits in:
    /// the innermost type or method, with a line per parameter, return value
    /// and declared exception to fill in. `None` when `byte` is in no
    /// declaration, when that declaration is already documented, and for
    /// languages this extension does not own.
    fn doc_stub(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _byte: usize,
    ) -> Option<DocStub> {
        None
    }

    /// The path string the caret at `byte` is inside, when that string names
    /// another file (an import's specifier). `None` anywhere else, and for
    /// languages this extension does not own.
    fn module_path_site(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _byte: usize,
    ) -> Option<ModulePathSite> {
        None
    }

    /// How completion works at `byte`. `None` where the plain word rule
    /// fits, and for languages this extension does not own. Asked on a
    /// keystroke, so it must not read the whole file.
    fn completion_site(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _byte: usize,
    ) -> Option<CompletionSite> {
        None
    }

    /// The edit that closes a tag when a `>` or `/` was just typed before
    /// `byte`: `</div>` after `<div>`, `div>` after `</`. `None` when nothing
    /// is left open, and for languages this extension does not own.
    fn closing_tag(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _byte: usize,
    ) -> Option<TagClose> {
        None
    }

    /// The live templates this extension offers in `language_id` files.
    /// Empty for every language it does not own.
    fn snippets(&self, _language_id: &str) -> Vec<Snippet> {
        Vec::new()
    }

    /// The words reserved in `language_id`, offered by word completion.
    fn keywords(&self, _language_id: &str) -> Vec<String> {
        Vec::new()
    }

    /// The annotations offered after an `@` in a `language_id` file, each
    /// with the name it needs imported. Empty for every language this
    /// extension does not own, which is also how the editor knows not to open
    /// a completion popup at all.
    fn annotation_candidates(&self, _language_id: &str) -> Vec<ImportCandidate> {
        Vec::new()
    }

    /// Which of several `annotation_candidates` of one name the annotation
    /// typed in `source` is, told by how it is written. Its `@` is at the
    /// byte `at`, and what follows its name may not be typed yet. `None` when
    /// nothing tells, and then none is imported.
    fn annotation_meant(&self, _language_id: &str, _source: &str, _at: usize) -> Option<ImportCandidate> {
        None
    }

    /// The edit that makes `qualified_name` resolve in `source`, whose parse
    /// `tree` the editor built: an `import` at its alphabetical place among
    /// the file's own, or after the `package` line when it has none. `None`
    /// when it is already imported, and for languages this extension does not
    /// own.
    fn import_edit(
        &self,
        _language_id: &str,
        _tree: &tree_sitter::Tree,
        _source: &str,
        _qualified_name: &str,
    ) -> Option<ImportEdit> {
        None
    }

    /// Configuration keys this extension can offer for completion in
    /// `project_root`'s own configuration files. Called off the UI thread —
    /// resolving these may shell out to a build tool.
    ///
    /// `build_tool` is the tool the registry detected for the project, which
    /// may belong to another extension. Handed over rather than left for each
    /// extension to work out again from marker files, so that every answer
    /// agrees with the registry's own detection.
    fn config_properties(&self, _project_root: &Path, _build_tool: &BuildToolHandle) -> Vec<ConfigProperty> {
        Vec::new()
    }

    /// Where a failing `case` lives, for click-to-jump.
    fn test_failure_location(
        &self,
        _tool_id: &str,
        _project_root: &Path,
        _case: &TestCase,
    ) -> Option<TestFailureLocation> {
        None
    }
}

/// Everything a registry knows about one registered language, gathered
/// from however many extensions contributed parts of it.
#[derive(Debug)]
pub struct RegisteredLanguage {
    pub language: LanguageContribution,
    /// The language's id, leaked so it lasts the process.
    ///
    /// This is what lets a `Language` handle stay `Copy` while the set of
    /// languages is open — the same bargain grammars already make (a
    /// loaded grammar's library must outlive every tree parsed with it, so
    /// nothing registered is ever unregistered). Leaking here is bounded
    /// by the number of registered languages, not by anything a user does.
    pub static_id: &'static str,
    /// Which extension contributed the language itself — the one to name
    /// in an error, and eventually the one to disable.
    pub extension_id: String,
    pub grammar: Option<GrammarContribution>,
    /// Which extension contributed `grammar`. Not necessarily
    /// `extension_id`: one extension may supply the grammar for a language
    /// another declared, and a grammar that fails to load has to be blamed
    /// on the extension that shipped it.
    pub grammar_extension_id: Option<String>,
}

/// Lookup index from a file extension or filename to a language id.
#[derive(Debug, Default)]
pub(crate) struct LanguageIndex {
    by_extension: HashMap<String, LanguageId>,
    by_pattern: Vec<(FilenamePattern, LanguageId)>,
}

impl LanguageIndex {
    pub(crate) fn insert(&mut self, language: &LanguageContribution) {
        for ext in &language.file_extensions {
            self.by_extension.insert(ext.to_lowercase(), language.id.clone());
        }
        for pattern in &language.filename_patterns {
            self.by_pattern.push((pattern.clone(), language.id.clone()));
        }
    }

    pub(crate) fn by_extension(&self, ext: &str) -> Option<&LanguageId> {
        self.by_extension.get(&ext.to_lowercase())
    }

    pub(crate) fn by_filename(&self, filename: &str) -> Option<&LanguageId> {
        self.by_pattern
            .iter()
            .find(|(pattern, _)| pattern.matches(filename))
            .map(|(_, id)| id)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod lib_test;
