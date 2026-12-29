//! What an extension is to the editor: one trait, with an answer for every
//! question it is not asked to have one for.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::debugging::{DebugAttach, DebugTarget, ExceptionChoice, ServerCommand};
use super::language_servers::{InstalledRuntime, ResolvedServerStart, ServerStartContext};
use super::{Contributions, ExtensionManifest, LanguageId};
use crate::emmet::Abbreviation;
use crate::{FoundClasspath, AttributeQuotes, FileComponents, MarkupNames};
use crate::analyzers::{AnalyzerFinding, AnalyzerRun};
use crate::capability::Capability;
use crate::code_model::{
    CallTarget, CodeGeneration, FreeMember, ImportSite, MemberStep, MemberView, NameSite, ReceiverType, StaticUse, TakenLambda,
    TypeDeclaration, TypeFields, TypeInUse, TypeMember, WrittenImport,
};
use crate::debug_path::{DebugHeldField, DebugVariablePath};
use crate::editing::{CompletionSite, ModulePathSite, ModulePathTargets, Snippet, TagClose};
use crate::imports::{DocStub, ImportCandidate, ImportEdit};
use crate::linters::{LintFinding, Linter};
use crate::profilers::ProfileRequest;
use crate::project_settings::ProjectSettingOption;
use crate::runtimes::RuntimeInstall;
use crate::editing::{CompletionQuestion, OfferedCompletion};
use crate::save_actions::SaveEdit;
use crate::tooling::{
    BuildProblem, BuildTask, BuildToolHandle, BuildToolId, CommandSpec, ConfigProperty, Counterpart, CoverageReport, FetchText,
    FileDiagnostic, HttpRoute, LibrarySearch, ProjectFix, ProjectRelease, ProjectTask, RunSpec, RunTarget, RunTask, ScaffoldSpec, TaskTestResult, TestCase,
    TestFailureLocation,
};
use crate::type_library::TypeLibrary;
use crate::type_rename::{TypeRename, TypeRenameError, TypeRenameRequest};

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

    /// Whether the user is not told that server `server_id` is missing: its
    /// files are common in projects of every kind, and most who open one do not
    /// miss it. Settings > Language Servers… offers it all the same.
    fn is_server_optional(&self, _server_id: &str) -> bool {
        false
    }

    /// The settings of server `server_id` for the project at `project_root`,
    /// sent to it once it has started (`workspace/didChangeConfiguration`) and
    /// whenever it asks (`workspace/configuration`), as a JSON object by section
    /// (`{"Lua": {"runtime": {"version": "LuaJIT"}}}`). Asked of every
    /// extension, not only of the one that has the server, and the answers are
    /// joined: a framework's extension tells its language's server what the
    /// framework needs. `None`, the default, has nothing to tell. Reads the
    /// project's files; the host asks every few seconds.
    fn server_settings(&self, _server_id: &str, _project_root: &Path) -> Option<String> {
        None
    }

    /// Whether this machine can run server `server_id` (a missing or too-old
    /// runtime, say), checked before its archive is downloaded. `Err` is a
    /// message for the user. Blocking: called off the UI thread.
    fn check_server_prerequisites(&self, _server_id: &str) -> Result<(), String> {
        Ok(())
    }

    /// The commands that install server `server_id` into `folder`, one after
    /// the other, for a server whose install is [`InstallMethod::Packages`];
    /// its files are in `folder` by then. `Err` is a message for the user.
    /// Called off the UI thread.
    fn server_install_commands(&self, _server_id: &str, _folder: &Path) -> Result<Vec<CommandSpec>, String> {
        Ok(Vec::new())
    }

    /// The process of debug adapter `adapter_id` for the project at
    /// `project_root` ([`DebugAdapterStart::Process`], or
    /// [`DebugAdapterStart::Server`], whose program is installed at `launcher`).
    /// `None`, the default, for an adapter this extension does not own; `Err` is a
    /// message for the user.
    fn debug_adapter_command(&self, _adapter_id: &str, _project_root: &Path, _launcher: Option<&Path>) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// Where debug adapter `adapter_id` listens, by the `answer` (JSON) to the
    /// command that starts it ([`DebugAdapterStart::LanguageServer`]), or by a line
    /// of its output ([`DebugAdapterStart::Server`]). `None`, the default, where
    /// the answer is the port's number and no more.
    fn debug_adapter_address(&self, _adapter_id: &str, _answer: &str) -> Option<crate::DebugAdapterAddress> {
        None
    }

    /// What the language server that runs debug adapter `adapter_id` calls the
    /// project `file` is in, by its `answer` (JSON) to the command for that
    /// ([`DebugAdapterStart::LanguageServer`]). `None`, the default, where it does
    /// not tell.
    fn debug_project_of(&self, _adapter_id: &str, _answer: &str, _file: &Path) -> Option<String> {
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

    /// What to tell that server for the adapter to list `static` fields among an
    /// object's and a frame's variables (`shown`), and to leave them out again.
    /// It is told so around a single question (`DebugVariableStart::Static`).
    /// `chosen` are the exceptions of [`Extension::debug_exception_settings`],
    /// where both are told at once. `None`, the default, when it cannot.
    fn debug_static_settings(&self, _adapter_id: &str, _chosen: &ExceptionChoice, _shown: bool) -> Option<ServerCommand> {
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

    /// The command lines of build tool `tool_id` that run the project at
    /// `project_root`, as its own files declare them. More than one where it is
    /// made of several programs, which a plain run does not choose between.
    /// Empty, the default, where what runs is found otherwise. Reads the file
    /// system, so ask on a command.
    fn run_tasks(&self, _tool_id: &str, _project_root: &Path) -> Vec<RunTask> {
        Vec::new()
    }

    /// The process that compiles only what `run` launches, for a tool without a
    /// [`BuildTask::Compile`] of the whole project: it comes before
    /// [`Extension::run_command`], which goes on only if it succeeds. `None`, the
    /// default, where the program runs as it is. The command is run at once.
    fn compile_program(&self, _tool_id: &str, _project_root: &Path, _run: &RunSpec) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// The process that launches the project's own program for `run`.
    /// `Some(Err(..))` when the tool owns this but could not assemble the
    /// launch (classpath resolution failed, no runnable module).
    fn run_command(&self, _tool_id: &str, _project_root: &Path, _run: &RunSpec) -> Option<Result<CommandSpec, String>> {
        None
    }

    /// The tool of this extension that runs `entry_point`, whichever tool the
    /// project at `project_root` is built with, and even if none is found there:
    /// a script or a game that needs no build file, in a folder of a project of
    /// another kind. `None`, the default, leaves it to the project's own tool,
    /// as for an entry point that only the build can start. Also asked with a
    /// test's entry point, where the project's tools have none of this
    /// extension's, and with a file's path: one that is named a tool can be run
    /// as it is, whether a run marker is in it or not.
    fn run_tool(&self, _project_root: &Path, _entry_point: &str) -> Option<BuildToolId> {
        None
    }

    /// What the project at `project_root` runs, told by the files at its top and
    /// without any of them being open. Empty, the default, where that takes
    /// reading the sources. Reads the file system, so ask on a command.
    fn project_entry_points(&self, _project_root: &Path) -> Vec<RunTarget> {
        Vec::new()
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
    /// rather than to `runtime_classpath`: a run needs all of it, a scan is
    /// served by what there is.
    fn analysis_classpath(&self, _tool_id: &str, _project_root: &Path) -> FoundClasspath {
        FoundClasspath::default()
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

    /// The tasks that `file`, one of a build's own, declares in its text
    /// `source`, each of [`crate::RunKind::Task`]: they get a ▶ as well. Asked
    /// again after each edit of any file, so tell by its name first, and read
    /// nothing but the text.
    fn task_targets(&self, _file: &Path, _source: &str) -> Vec<RunTarget> {
        Vec::new()
    }

    /// The task that a ▶ on `target` in `file` runs, where that is not left to
    /// the build tool: a task whose test reports only this extension can place, or
    /// a test the tool's own test run leaves out. `None`, the default, leaves it.
    /// Reads build files, so ask on a click.
    fn target_task(&self, _project_root: &Path, _file: &Path, _target: &RunTarget) -> Option<ProjectTask> {
        None
    }

    /// `command`, that of a [`ProjectTask`] of any extension, as the project's
    /// settings have it run, where it starts a tool of this extension. Unchanged
    /// by default.
    fn with_project_settings(&self, _project_root: &Path, command: CommandSpec) -> CommandSpec {
        command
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

    /// A search for the library of the name at `byte` in `file`, where the error
    /// is, when none of [`Self::project_fixes`] knows it. Asked like those. Needs
    /// [`Capability::DownloadFile`](crate::Capability::DownloadFile).
    fn library_search(
        &self,
        _language_id: &str,
        _project_root: &Path,
        _file: &Path,
        _source: &str,
        _byte: usize,
    ) -> Option<LibrarySearch> {
        None
    }

    /// Runs one of this extension's own searches, on a thread of its own, and
    /// says what would add each library found, the likeliest first. Whatever it
    /// reads from the network it gets with `fetch`.
    fn found_libraries(&self, _search: &LibrarySearch, _fetch: &FetchText) -> Result<Vec<ProjectFix>, String> {
        Ok(Vec::new())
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

    /// The components of a framework that the file at `path` declares, what they
    /// need, and the types it declares. Asked only for the languages in
    /// `Contributions::component_maps`.
    fn components(&self, _language_id: &str, _path: &Path, _tree: &tree_sitter::Tree, _source: &str) -> FileComponents {
        FileComponents::default()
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

    /// The parameter that `argument`, the source from the start of one in a call on,
    /// says it is for: `id` for `id = 1, ...`. `None` for one that goes by its
    /// place, and for every language in which all do.
    fn argument_name<'a>(&self, _language_id: &str, _argument: &'a str) -> Option<&'a str> {
        None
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

    /// The folders outside of the project at `project_root` with the sources of
    /// what its files in `language_id` import, for a language whose libraries are
    /// sources. Asked, off the UI thread, where the user names the classes of
    /// exceptions to pause on; `declared_types` then tells them.
    fn library_folders(&self, _language_id: &str, _project_root: &Path) -> Vec<PathBuf> {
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

    /// The path of the `import` that `byte` is in, up to there. `None` anywhere
    /// else. Asked on a keystroke.
    fn import_site(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Option<ImportSite> {
        None
    }

    /// Whether `error`, where the grammar found no way to read `source`, is valid
    /// code all the same: a known gap in the grammar. It is not marked then.
    fn is_misread(&self, _language_id: &str, _source: &str, _error: std::ops::Range<usize>) -> bool {
        false
    }

    /// Whether the build of the file at `path` makes the type `qualified_name`,
    /// which no source of the project declares: an annotation processor's. May look
    /// at files; not asked on the UI thread.
    fn is_made_by_the_build(&self, _language_id: &str, _path: &Path, _qualified_name: &str) -> bool {
        false
    }

    /// Where `source` names types that nothing in it declares, each by the first
    /// part of its name: `Map` of `Map.Entry`. Not those written in full, and
    /// none that is not sure to be a type.
    fn types_in_use(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str) -> Vec<TypeInUse> {
        Vec::new()
    }

    /// The imports of `source` in their order, those that are not finished left
    /// out, for the ones that name nothing to be marked.
    fn written_imports(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str) -> Vec<WrittenImport> {
        Vec::new()
    }

    /// What changes in the project when the type named at a place of one of its
    /// files gets another name. `None` where no type is named that the files
    /// given declare outside of others. Asked once the user gave the name, and not
    /// on the UI thread.
    fn rename_type(&self, _request: TypeRenameRequest) -> Option<Result<TypeRename, TypeRenameError>> {
        None
    }

    /// The names in `source` that can be no member of a value of some type around
    /// them, for those that are one to be marked. None that a variable declared
    /// near it may be meant by, or a member of a type without a name.
    fn uses_in_static_code(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str) -> Vec<StaticUse> {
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

    /// The field that has the value of a variable whose type, as the debugger
    /// writes it, is `kind`, where the compiler put the value into an object of
    /// its own: `element` of the `Ref$IntRef` that Kotlin shares a changing
    /// variable in. `None`, the default, for any other type.
    fn debug_held_field(&self, _language_id: &str, _kind: &str) -> Option<DebugHeldField> {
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

    /// The program of analyzer `analyzer_id` that the project itself has, for one
    /// the user has pointed at no other: the `tsc` in its `node_modules`.
    fn project_analyzer(&self, _analyzer_id: &str, _project_root: &Path) -> Option<PathBuf> {
        None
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

    /// Whether the lines of a block are told by their indentation in
    /// `language_id` (Python, YAML), so that none of them can be indented anew
    /// without the others.
    fn blocks_are_indented(&self, _language_id: &str) -> bool {
        false
    }

    /// What the project at `project_root` checks `file`, a `language_id` file of
    /// its own, with: every linter it is set up for that is installed. Asked on
    /// the UI thread, like [`Extension::formatter`].
    fn linters(&self, _language_id: &str, _project_root: &Path, _file: &Path) -> Vec<Linter> {
        Vec::new()
    }

    /// Whether a linter reads its configuration from `file`, by its name: once
    /// it changes, the files on screen are checked again.
    fn is_linter_config(&self, _file: &Path) -> bool {
        false
    }

    /// Reads what `linter`, one of [`Extension::linters`], wrote about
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

    /// What a module path in `file` may go on with, after `typed`: all of it up
    /// to its last `/`, that one included, and empty before the first. Of a
    /// relative one only the names count that are no file there, such as
    /// generated ones. Asked on a keystroke, so it reads only the few
    /// configuration files that tell. Every extension's answer counts, so one
    /// may add to the paths of a language it does not own.
    fn module_path_targets(&self, _language_id: &str, _file: &Path, _typed: &str) -> ModulePathTargets {
        ModulePathTargets::default()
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

    /// The names that fit at a `completion_site` of markup, for a file without
    /// a language server or beside what one knows.
    fn markup_names(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Option<MarkupNames> {
        None
    }

    /// The Emmet abbreviation that ends at `byte`, where markup may be written.
    fn abbreviation(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Option<Abbreviation> {
        None
    }

    /// What a completion item just accepted needs behind it, right before `byte`
    /// of `source`, that the item left out: the `: ` after a JSON key. The caret
    /// goes after it, and the popup opens again there.
    fn completion_tail(&self, _language_id: &str, _source: &str, _byte: usize) -> Option<&'static str> {
        None
    }

    /// Whether the `=` just typed before `byte` is that of a tag's attribute,
    /// which takes a value in quotes.
    fn attribute_quotes(&self, _language_id: &str, _tree: &tree_sitter::Tree, _source: &str, _byte: usize) -> Option<AttributeQuotes> {
        None
    }

    /// The live templates this extension offers in `language_id` files.
    /// Empty for every language it does not own.
    fn snippets(&self, _language_id: &str) -> Vec<Snippet> {
        Vec::new()
    }

    /// What fits where `question` asks, in a language of
    /// `Contributions::completion_languages`. Asked off the UI thread, once for each
    /// word begun, and not where a language server serves the file.
    fn completions(&self, _question: &CompletionQuestion) -> Result<Vec<OfferedCompletion>, String> {
        Ok(Vec::new())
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
