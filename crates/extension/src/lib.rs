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

mod analyzers;
mod arguments;
mod capability;
mod code_model;
mod components;
mod debug_path;
mod debugging;
mod editing;
pub mod emmet;
mod extension;
pub mod html_names;
mod imports;
mod info;
mod json_comments;
mod language_servers;
mod languages;
mod linters;
mod markup;
mod name_match;
mod archived_tools;
mod profilers;
mod project_settings;
mod real_path;
mod registry;
mod runtimes;
mod save_actions;
mod scripts;
mod servers;
mod tooling;
mod tree_walk;
mod type_library;
mod type_rename;

pub use analyzers::{
    AnalyzerContribution, AnalyzerFinding, AnalyzerInput, AnalyzerInstall, AnalyzerPackaging, AnalyzerRun, LatestRelease,
};
pub use arguments::split_arguments;
pub use real_path::real_path;
pub use components::{
    Component, ComponentMap, ComponentMapContribution, ComponentNeed, DeclaredType, FileComponents, NamedType,
};
pub use capability::{Capability, required as required_capabilities};
pub use code_model::{
    CallTarget, CodeGeneration, FreeMember, GivenValue, ImportKind, ImportSite, Importable, ImportableKind, LambdaParameter, MemberKind, MemberStep, MemberView, NameSite, ReceiverType, StaticUse, StepKind, TakenLambda, TypeDeclaration, TypeFields, TypeInUse, TypeMember,
    Visibility, WrittenImport, split_name,
};
pub use debug_path::{DebugHeldField, DebugVariablePath, DebugVariableStart, DebugVariableStep};
pub use editing::{AttributeQuotes, CompletionQuestion, CompletionSite, MarkupName, MarkupNames, ModulePathFolder, ModulePathName, ModulePathSite, ModulePathTargets, OfferedCompletion, OfferedKind, Snippet, TagClose};
pub use imports::{DocStub, ImportCandidate, ImportEdit};
pub use info::ExtensionInfo;
pub use json_comments::strip_json_comments;
pub use linters::{LintFinding, LintFix, Linter, LinterHandle};
pub use markup::{TagBraces, TagKinds, TagPart, TagPartKind, abbreviation_at, end_typed, entity_names, entity_start, is_in_tag, names_of_part, tag_part_at};
pub use name_match::{NameMatch, match_name, may_skip_letters};
pub use profilers::{ProfileEvent, ProfileRequest, ProfilerContribution, ProfilerHandle};
pub use archived_tools::{ArchiveInstall, ArchivedTool};
pub use project_settings::{
    PROJECT_CONFIG_FILE, PROJECT_SETTINGS_KEY, ProjectSettingContribution, ProjectSettingKind, ProjectSettingOption,
};
pub use registry::{RegisterError, Registry};
pub use runtimes::{RuntimeContribution, RuntimeHandle, RuntimeInstall};
pub use save_actions::{SaveActionContribution, SaveEdit, apply_save_edits};
pub use scripts::{ScriptInterpreters, interpreter_of_file, script_interpreter};
pub use servers::{ArchiveKind, CompanionFile, InstallFile, InstallMethod, LatestVersionSource, ServerInstall, ServerInstallHandle};
pub use tree_walk::{Walk, walk_tree};
pub use type_library::TypeLibrary;
pub use type_rename::{FileEdits, KeptVariable, ProjectSource, RenamedVariables, TypeRename, TypeRenameError, TypeRenameRequest};
pub use tooling::{
    AnalyzerHandle, BuildProblem, BuildTask, BuildToolContribution, BuildToolHandle, BuildToolId, CommandSpec, ConfigProperty,
    CoverageReport, Counterpart, ExtensionHandle, FetchText, FileDiagnostic, FoundClasspath, HttpRoute, LibrarySearch, ProjectFix, ProjectTask, ProjectTaskHandle, RunTask, TaskTestResult, ProjectRelease, LocalizedText, RunKind, RunTarget, ScaffoldContribution, ScaffoldSpec,
    CoverageStatus, LineCoverage, ProblemSeverity, RunSpec, TestCase, TestFailureLocation, TestOutcome, TestSummary,
    summarize,
};

pub use debugging::{
    DebugAdapterAddress, DebugAdapterContribution, DebugAdapterStart, DebugAttach, DebugTarget, ExceptionChoice, ExceptionFilter,
    ServerCommand,
};
pub use extension::Extension;
pub use language_servers::{
    HostRuntime, InstalledRuntime, LanguageServerContribution, ResolvedServerStart, ServerStartContext,
    VirtualDocuments,
};
pub(crate) use languages::LanguageIndex;
pub use languages::{
    CommentTokens, FileIcon, FilenamePattern, GrammarContribution, GrammarSource, InjectionContribution,
    LanguageContribution, NodeKinds, RegisteredLanguage,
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
    /// What tells the language of a file whose name does not: its `#!` line.
    pub script_interpreters: Vec<ScriptInterpreters>,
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
    /// The languages this extension finds a framework's components in
    /// (`Extension::components`), and what they are called.
    pub component_maps: Vec<ComponentMapContribution>,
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
    /// Languages in whose files `Extension::completions` has words of its own to
    /// offer, where no language server does.
    pub completion_languages: Vec<LanguageId>,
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

#[cfg(test)]
#[path = "lib_test.rs"]
mod lib_test;
