//! `PLAN.md` Track 24 Phase 5: what a build tool is, as far as the core is
//! concerned.
//!
//! The core's Build/Run/Test/Coverage machinery used to branch on a closed
//! `BuildTool { Maven, Gradle }` enum and assemble `mvn`/`gradle` command
//! lines itself. None of that is a generic editor concern: *which* process
//! compiles a project, where it drops its class files, what its diagnostic
//! output looks like and where it writes its test report are all answers
//! only the toolchain's own extension has. What stays generic is the
//! shape of those answers, which is what this module describes.
//!
//! Every type here is deliberately a plain data description rather than a
//! live process: an extension says *what* to run, and the core owns
//! spawning, streaming, cancelling and reporting — the same split
//! [`crate::LanguageServerContribution`] already makes for language
//! servers.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::{CodeGeneration, Extension, LanguageId, MemberStep, MemberView, ReceiverType, TypeDeclaration, TypeFields, TypeMember};

/// A registered build tool's stable identifier — `"maven"`, `"gradle"`.
/// Lowercase by convention, and the key everything else matches on.
pub type BuildToolId = String;

/// A build tool an extension provides.
///
/// `marker_files` is what replaces the core's own hardcoded "`pom.xml` means
/// Maven, `build.gradle[.kts]` means Gradle" check. Detection is file
/// presence at the project root and nothing more, which is all the previous
/// hardcoded version did too — it is stated as data here so that a tool the
/// core has never heard of is detectable on the same terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildToolContribution {
    pub id: BuildToolId,
    /// How the tool is named in the UI — "Maven", "Gradle". Kept separate
    /// from `id` for the same reason [`crate::LanguageContribution`] keeps
    /// them separate: renaming what a user sees must never change the key
    /// another contribution matches on.
    pub display_name: String,
    /// Any one of these existing at the project root means this tool builds
    /// the project. Checked in order, first match wins.
    pub marker_files: Vec<String>,
}

/// Which of a build tool's own standard jobs the core is asking for.
///
/// Not every tool supports every task — coverage in particular is a plugin
/// concern that only some toolchains answer — so a `None` from
/// [`BuildToolHandle::command`] is a normal result the UI reports, not an
/// error state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildTask {
    /// Compile the project's own sources.
    Compile,
    /// The same from nothing, what earlier builds left thrown away.
    Rebuild,
    /// Run the project's tests, writing whatever report
    /// [`BuildToolHandle::test_results`] later reads back.
    Test,
    /// Run the tests with coverage instrumentation, writing whatever report
    /// [`BuildToolHandle::coverage_results`] later reads back.
    Coverage,
}

/// A process to run, described rather than spawned.
///
/// Deliberately not a `std::process::Command`: an extension loaded from
/// outside this binary (Phase B) cannot hand over a live `Command`, so the
/// seam has to be plain data from the start. [`CommandSpec::to_command`] is
/// the one place that conversion happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Working directory. Required rather than optional — every build
    /// invocation this replaces already set one, and inheriting the editor's
    /// own cwd is never the right answer for a build.
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.into(),
            env: Vec::new(),
        }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// The real, spawnable process. The core calls this; an extension never
    /// has to.
    pub fn to_command(&self) -> std::process::Command {
        let mut command = std::process::Command::new(&self.program);
        command.args(&self.args).current_dir(&self.cwd);
        for (key, value) in &self.env {
            command.env(key, value);
        }
        command
    }
}

/// What the core knows about launching a project's own program, with no
/// opinion about which runtime launches it.
///
/// This is `fg_core::RunConfig` with the editor-side bookkeeping (its name,
/// its on-disk form) left behind — the subset an extension needs to turn a
/// saved run configuration into a real process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunSpec {
    /// What to run, in whatever notation the toolchain uses — a fully
    /// qualified main class on the JVM, a binary name elsewhere.
    pub entry_point: String,
    /// Arguments for the *runtime*, not the program (JVM `-X…` flags and
    /// the like), as the user typed them; split with `vm_arguments`.
    pub vm_args: String,
    /// Arguments for the program itself; split with `program_arguments`.
    pub program_args: String,
    pub env: Vec<(String, String)>,
    /// `None` means the project root.
    pub working_dir: Option<PathBuf>,
}

impl RunSpec {
    /// `vm_args` split as a shell would (`crate::split_arguments`), so a
    /// quoted `-Dkey="a b"` stays one argument.
    pub fn vm_arguments(&self) -> Vec<String> {
        crate::split_arguments(&self.vm_args)
    }

    /// `program_args` split as a shell would (`crate::split_arguments`).
    pub fn program_arguments(&self) -> Vec<String> {
        crate::split_arguments(&self.program_args)
    }
}

/// How bad one build-output diagnostic is. A deliberately smaller vocabulary
/// than `fg_core::Severity` (which also carries LSP's information/hint
/// levels): a compiler either refused to compile something or warned about
/// it, and inventing a mapping for levels no build tool emits would be
/// guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemSeverity {
    Error,
    Warning,
}

/// One compiler diagnostic an extension recognized in a line of its tool's
/// own build output — enough to paint a clickable row and jump to it.
///
/// Only line/column, never a byte offset: the core converts once the target
/// file's buffer is actually open, the same deferred conversion it already
/// does for every other "jump there" producer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildProblem {
    pub path: PathBuf,
    /// 1-based.
    pub line: usize,
    /// 1-based; `1` when the tool's output names no real column.
    pub column: usize,
    pub severity: ProblemSeverity,
    pub message: String,
}

/// Whether one source line's instructions/branches were covered, as the
/// coverage tool classified them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverageStatus {
    Covered,
    Missed,
    Partial,
}

/// One covered line. `line` is 0-based — this codebase's own line space, so
/// the gutter painter can index rows directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineCoverage {
    pub line: usize,
    pub status: CoverageStatus,
}

/// Per-file coverage data: one real source file and the lines the coverage
/// tool reported for it.
pub type CoverageReport = Vec<(PathBuf, Vec<LineCoverage>)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestOutcome {
    Passed,
    Failed,
    Errored,
    Skipped,
}

/// One test the last test run reported.
///
/// `classname`/`name` are the tool's own notions of "which group" and
/// "which case"; the core only ever displays them and hands them back to
/// the extension to resolve a source location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCase {
    pub classname: String,
    pub name: String,
    pub outcome: TestOutcome,
    /// Failure message plus whatever trace the tool recorded — `Some`
    /// exactly when `outcome` is `Failed`/`Errored`.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TestSummary {
    pub total: usize,
    pub failed: usize,
    pub errored: usize,
    pub skipped: usize,
}

impl TestSummary {
    pub fn passed(&self) -> usize {
        self.total.saturating_sub(self.failed + self.errored + self.skipped)
    }

    pub fn all_passed(&self) -> bool {
        self.failed == 0 && self.errored == 0
    }
}

/// Counts outcomes. Generic arithmetic over whatever the extension reported,
/// which is why it stays on this side of the seam.
pub fn summarize(cases: &[TestCase]) -> TestSummary {
    let mut summary = TestSummary {
        total: cases.len(),
        ..Default::default()
    };
    for case in cases {
        match case.outcome {
            TestOutcome::Failed => summary.failed += 1,
            TestOutcome::Errored => summary.errored += 1,
            TestOutcome::Skipped => summary.skipped += 1,
            TestOutcome::Passed => {}
        }
    }
    summary
}

/// Where a failing test actually lives, as the owning extension resolved it
/// — a real file on disk plus the 1-based line its failure blames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestFailureLocation {
    pub path: PathBuf,
    pub line: usize,
}

/// One kind of project an extension can scaffold: a build tool and a
/// language, together, because a scaffold is written for the pair (a Maven
/// Kotlin project and a Gradle Kotlin one share neither their build file nor
/// their plugin configuration), and optionally a template, for a pair that
/// can start more than one way (a Gradle Kotlin project, or a multiplatform
/// one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldContribution {
    pub build_tool_id: BuildToolId,
    pub language_id: crate::LanguageId,
    /// Which of the pair's starting points this is. Empty for the pair's
    /// ordinary project, the one the wizard offers first.
    pub template_id: String,
    /// What the wizard calls the template. Empty for the ordinary one, which
    /// the wizard names itself.
    pub template_name: String,
    /// Runtime versions a wizard offers for this target, in the order they
    /// should be listed. Empty means the target has no version to pick.
    pub runtime_versions: Vec<u32>,
    /// A note the wizard shows while this target is selected ("no wrapper is
    /// generated"), in as many languages as the extension translated it into.
    /// Empty for no note.
    pub notes: Vec<LocalizedText>,
    /// What the wizard calls the runtime-version picker ("Java release"). Empty
    /// means the host's generic label.
    pub runtime_label: Vec<LocalizedText>,
}

impl ScaffoldContribution {
    /// The note in `language_tag` (`"pt-BR"`), or the first one when the
    /// extension has none in that language: an untranslated note beats none.
    pub fn note(&self, language_tag: &str) -> Option<&str> {
        LocalizedText::pick(&self.notes, language_tag)
    }

    /// The runtime-version picker's label in `language_tag`, chosen like
    /// [`Self::note`].
    pub fn runtime_label(&self, language_tag: &str) -> Option<&str> {
        LocalizedText::pick(&self.runtime_label, language_tag)
    }
}

/// Text an extension supplies for the interface, in one language. The host has
/// no way to translate an extension's words, so the extension brings its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedText {
    /// The language's tag, as `fg_i18n::Lang::tag` spells it: `"pt-BR"`, `"en-US"`.
    pub language_tag: String,
    pub text: String,
}

impl LocalizedText {
    /// The text in `language_tag`, else the first one, else none.
    pub fn pick<'a>(texts: &'a [LocalizedText], language_tag: &str) -> Option<&'a str> {
        texts
            .iter()
            .find(|t| t.language_tag == language_tag)
            .or_else(|| texts.first())
            .map(|t| t.text.as_str())
    }

    pub fn new(language_tag: &str, text: &str) -> Self {
        Self { language_tag: language_tag.to_string(), text: text.to_string() }
    }
}

/// What a new project is being asked for. Deliberately not Maven's
/// vocabulary: `namespace`/`name` are what every toolchain has some form of
/// (a group id and an artifact id on the JVM), and the extension maps them
/// onto its own build file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScaffoldSpec {
    pub build_tool_id: BuildToolId,
    pub language_id: crate::LanguageId,
    /// The [`ScaffoldContribution::template_id`] asked for; empty for the
    /// pair's ordinary project.
    pub template_id: String,
    /// Reverse-DNS-ish grouping — `com.example`. May be empty.
    pub namespace: String,
    pub name: String,
    /// The runtime release the project should target, when its target
    /// offers a choice.
    pub runtime_version: Option<u32>,
}

/// What a [`RunTarget`] starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    /// A program's entry point, launched through the build tool's run.
    Main,
    /// A class or module of tests, run through the build tool's test task.
    Test,
    /// One test, run through the build tool's test task.
    SingleTest,
}

/// One runnable thing an extension found in a file — what puts the ▶ in the
/// gutter beside a `main`, a test class or a single test.
///
/// Found syntactically, from the tree the editor already parsed, rather than
/// asked of a language server: a run marker has to be there the instant a
/// file opens, before any server has initialized and in a file that belongs
/// to no project at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunTarget {
    /// 0-based line the declaration starts on — where the marker goes.
    pub line: usize,
    /// Whether the marker launches a program or runs tests.
    pub kind: RunKind,
    /// What a launch actually runs, in the toolchain's own notation — the
    /// same string a [`RunSpec::entry_point`] carries. For a
    /// [`RunKind::Test`] or [`RunKind::SingleTest`], the filter
    /// [`BuildToolHandle::test_command`] takes, in the toolchain's own notation.
    pub entry_point: String,
    /// The short name to show the user; a tooltip reading `Run Main` beats
    /// one repeating `com.example.deep.package.Main`.
    pub label: String,
}

/// Another declaration that stands for the one under the caret: an `actual`
/// for an `expect`, or the `expect` an `actual` fulfils. A jump target, and
/// the row a picker shows when there are several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counterpart {
    pub path: PathBuf,
    /// Byte offset of the declaration's name, where a jump lands the caret.
    pub byte_offset: usize,
    /// What tells this one from its siblings: the source set it sits in
    /// (`jvmMain`), say.
    pub label: String,
}

/// A change to one of the project's own files (its build file, say) that would
/// put right a problem reported in another: a dependency an `import` needs.
/// Offered beside the language server's quick fixes. Also an import alone, of
/// a name the server knows no import for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFix {
    /// Tells the extension's fixes apart; only the extension reads it.
    pub id: String,
    pub title: Vec<LocalizedText>,
    /// The file `Extension::apply_project_fix` rewrites. `None` when the
    /// project lacks nothing and `import` is all there is to do.
    pub file: Option<PathBuf>,
    /// The qualified name the file with the problem has to import as well, for
    /// a name used there without an import (`Extension::import_edit` writes
    /// it). Such a fix is offered only when the language server has no import
    /// of that name to offer: when it has, the project does not lack anything.
    pub import: Option<String>,
}

/// A named job an extension offers for the open project beyond the build
/// tool's standard compile, test and run: one Gradle task per Kotlin
/// Multiplatform target, say. Plain data like [`CommandSpec`], so the editor
/// can run it without knowing what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectTask {
    /// What the command palette lists it as.
    pub label: String,
    pub command: CommandSpec,
    /// Directories the task leaves JUnit-style test reports in. Empty for a
    /// task that runs no tests; otherwise the build panel summarizes what the
    /// extension reads from them ([`ProjectTaskHandle::test_results`]) when the
    /// task ends.
    pub report_dirs: Vec<PathBuf>,
}

/// One test a [`ProjectTask`] reported, with where its failure lives when the
/// extension can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskTestResult {
    pub case: TestCase,
    pub at: Option<TestFailureLocation>,
}

/// A [`ProjectTask`] together with the extension that listed it, which is
/// the one that can read its reports. Owns an `Arc` to the extension so the
/// build panel can keep it for as long as the task runs.
#[derive(Clone)]
pub struct ProjectTaskHandle {
    pub task: ProjectTask,
    extension: Arc<dyn Extension>,
}

impl ProjectTaskHandle {
    pub(crate) fn new(task: ProjectTask, extension: Arc<dyn Extension>) -> Self {
        Self { task, extension }
    }

    /// The tests the task's last run reported. Empty when it left no reports.
    pub fn test_results(&self) -> Vec<TaskTestResult> {
        self.extension.task_test_results(&self.task.report_dirs)
    }
}

/// A problem an extension found in one file from the project around it, which
/// no parse of the file alone shows: an `expect` nothing fulfils, say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiagnostic {
    /// Byte range in the file's text the squiggle covers.
    pub range: std::ops::Range<usize>,
    pub severity: ProblemSeverity,
    pub message: String,
}

/// One HTTP route an extension found declared in a file — a row in the
/// route map, and where picking it jumps to.
///
/// Named for what it is rather than for any one framework: Spring's
/// `@GetMapping`, a Rails `get`, an Express `app.get` and an Axum
/// `.route(…, get(…))` all declare the same thing, and the map that lists
/// them has no reason to know which one it is looking at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRoute {
    /// `"GET"`, `"POST"`, … — or `"ANY"` for a route that matches every
    /// method.
    pub method: String,
    /// The full path as the framework resolves it, prefixes included
    /// (`"/api/users/{id}"`). Never empty: a route with no path anywhere is
    /// `"/"`.
    pub path: String,
    /// What groups the handler — a controller class, a router module.
    pub owner: String,
    /// The function that handles the route.
    pub handler: String,
    /// Byte offset of the handler's name, which is where a jump lands the
    /// caret.
    pub handler_byte: usize,
}

/// Which language-runtime release a project targets, plus where that was
/// read from — so the answer can be explained in the UI rather than only
/// applied. The JVM's `maven.compiler.release` is the motivating case, but
/// nothing here is JVM-specific: a project declaring the runtime version it
/// is written against is a general idea, and the editor only ever displays
/// this or passes it to the language server that asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRelease {
    /// The major version, normalized (the JVM's legacy `1.8` reads as `8`).
    pub major: u32,
    /// The file it came from, relative to the project root.
    pub file: String,
    /// The specific setting inside that file, e.g. `maven.compiler.release`.
    pub setting: String,
}

/// One configuration key an extension knows a project can set, for
/// completion in a configuration file. Spring's `spring-configuration-
/// metadata.json` is what this is modelled on; the shape (a dotted key, an
/// optional type, documentation and a default) is what any framework's
/// settings catalogue looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigProperty {
    pub name: String,
    pub type_name: Option<String>,
    pub description: Option<String>,
    /// Display-ready rather than typed: nothing downstream distinguishes a
    /// numeric default from a string one, it only shows it.
    pub default_value: Option<String>,
}

/// One extension, reachable without naming a particular build tool — for the
/// project-wide questions (what release does this project target, which
/// configuration keys does it have) that are not a build tool's own.
///
/// Clonable and `Send` for the same reason [`BuildToolHandle`] is: these
/// answers come from scans that belong on a background thread, which cannot
/// borrow the registry.
#[derive(Clone)]
pub struct ExtensionHandle {
    pub id: Arc<str>,
    extension: Arc<dyn Extension>,
}

impl std::fmt::Debug for ExtensionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtensionHandle").field("id", &self.id).finish_non_exhaustive()
    }
}

impl ExtensionHandle {
    pub(crate) fn new(id: Arc<str>, extension: Arc<dyn Extension>) -> Self {
        Self { id, extension }
    }

    /// The release this project declares, or `None` when this extension
    /// recognizes nothing about the project.
    pub fn project_release(&self, project_root: &Path) -> Option<ProjectRelease> {
        self.extension.project_release(project_root)
    }

    /// The source set `file` belongs to, if this extension has one for it.
    pub fn source_set(&self, project_root: &Path, file: &Path) -> Option<String> {
        self.extension.source_set(project_root, file)
    }

    /// The problems this extension finds in `file`, whose text is `source`.
    pub fn file_diagnostics(&self, project_root: &Path, file: &Path, source: &str) -> Vec<FileDiagnostic> {
        self.extension.file_diagnostics(project_root, file, source)
    }

    /// The declarations that stand for the one at `byte` in `file`.
    pub fn counterparts(&self, project_root: &Path, file: &Path, source: &str, byte: usize) -> Vec<Counterpart> {
        self.extension.counterparts(project_root, file, source, byte)
    }

    /// Declarations the identifier at `byte` in `file` may refer to.
    pub fn definitions(&self, project_root: &Path, file: &Path, source: &str, byte: usize) -> Vec<Counterpart> {
        self.extension.definitions(project_root, file, source, byte)
    }

    /// Project files to change for the error at `byte` in `file` to go away.
    pub fn project_fixes(&self, language_id: &str, project_root: &Path, file: &Path, source: &str, byte: usize) -> Vec<ProjectFix> {
        self.extension.project_fixes(language_id, project_root, file, source, byte)
    }

    /// `text`, the current text of `fix.file`, with `fix` applied.
    pub fn apply_project_fix(&self, fix: &ProjectFix, text: &str) -> Option<String> {
        self.extension.apply_project_fix(fix, text)
    }

    /// Whether a language server's diagnostic is known to be wrong for `file`.
    pub fn is_spurious_server_diagnostic(&self, project_root: &Path, file: &Path, code: &str, message: &str) -> bool {
        self.extension.is_spurious_server_diagnostic(project_root, file, code, message)
    }

    /// The lines of `source` that declare something with counterparts.
    pub fn counterpart_lines(&self, source: &str) -> Vec<usize> {
        self.extension.counterpart_lines(source)
    }

    /// Every runnable entry point in an already-parsed file.
    pub fn run_targets(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        file: &Path,
    ) -> Vec<RunTarget> {
        self.extension.run_targets(language_id, tree, source, file)
    }

    /// The filter that runs every test in `file`, whose markers are `targets`.
    pub fn file_test_filter(&self, file: &Path, targets: &[RunTarget]) -> Option<String> {
        self.extension.file_test_filter(file, targets)
    }

    /// Every HTTP route declared in an already-parsed file.
    pub fn http_routes(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<HttpRoute> {
        self.extension.http_routes(language_id, tree, source)
    }

    /// The type whose body `byte` sits in.
    pub fn enclosing_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<TypeDeclaration> {
        self.extension.enclosing_type(language_id, tree, source, byte)
    }

    /// How a debugger paused at `paused_byte` gets to the variable `byte` is on.
    pub fn debug_variable_path(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
        paused_byte: usize,
    ) -> Option<crate::DebugVariablePath> {
        self.extension.debug_variable_path(language_id, tree, source, byte, paused_byte)
    }

    /// The type of `name` when that is how many elements a value of type `kind`
    /// has.
    pub fn debug_element_count(&self, language_id: &str, kind: &str, elements: usize, name: &str) -> Option<String> {
        self.extension.debug_element_count(language_id, kind, elements, name)
    }

    /// The paths under which a debug adapter that does not read `language_id`
    /// looks for the file at `path`, its own first.
    pub fn debug_source_names(&self, language_id: &str, path: &Path, source: &str) -> Vec<String> {
        self.extension.debug_source_names(language_id, path, source)
    }

    /// What such an adapter is given in place of the file at `path`.
    pub fn debug_stand_in(&self, language_id: &str, path: &Path, source: &str) -> Option<String> {
        self.extension.debug_stand_in(language_id, path, source)
    }

    /// What the debugger's variable `name` is shown as, empty for not at all.
    pub fn debug_variable_name(&self, language_id: &str, name: &str) -> Option<String> {
        self.extension.debug_variable_name(language_id, name)
    }

    /// The one type `type_name` extends or implements first.
    pub fn supertype(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, type_name: &str) -> Option<String> {
        self.extension.supertype(language_id, tree, source, type_name)
    }

    /// Every type `type_name` extends or implements.
    pub fn supertypes(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, type_name: &str) -> Vec<ReceiverType> {
        self.extension.supertypes(language_id, tree, source, type_name)
    }

    /// The type of the value at `range`, given to a call.
    pub fn argument_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        range: std::ops::Range<usize>,
    ) -> Option<ReceiverType> {
        self.extension.argument_type(language_id, tree, source, range)
    }

    /// What the word that starts at `byte`, written alone, may be a member of.
    pub fn implicit_receivers(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Vec<ReceiverType> {
        self.extension.implicit_receivers(language_id, tree, source, byte)
    }

    pub fn receivers_around(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Vec<ReceiverType> {
        self.extension.receivers_around(language_id, tree, source, byte)
    }

    pub fn member_extensions(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, type_name: &str) -> Vec<crate::FreeMember> {
        self.extension.member_extensions(language_id, tree, source, type_name)
    }

    /// What the call whose arguments start at `start` may be of.
    pub fn call_targets(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, start: usize) -> Vec<crate::CallTarget> {
        self.extension.call_targets(language_id, tree, source, start)
    }

    /// What the word or operator that starts at `byte` may name of what extends
    /// a type.
    pub fn extension_targets(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, byte: usize) -> Vec<Vec<crate::CallTarget>> {
        self.extension.extension_targets(language_id, tree, source, byte)
    }

    /// A parameter as `language_id` writes it.
    pub fn parameter_text(&self, language_id: &str, type_text: &str, name: &str) -> Option<String> {
        self.extension.parameter_text(language_id, type_text, name)
    }

    /// The type `written` stands for in `source`.
    pub fn written_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        written: &str,
        view: MemberView,
    ) -> Option<ReceiverType> {
        self.extension.written_type(language_id, tree, source, written, view)
    }

    /// The types of the project's libraries.
    pub fn type_library(&self, project_root: &Path, classpath: &[PathBuf]) -> Option<Arc<dyn crate::TypeLibrary>> {
        self.extension.type_library(project_root, classpath)
    }

    /// The other languages whose types a `language_id` file uses.
    pub fn languages_read_by(&self, language_id: &str) -> Vec<LanguageId> {
        self.extension.languages_read_by(language_id)
    }

    /// `type_name`'s own members as `view` sees them, as `reader` writes them.
    pub fn free_members(
        &self,
        language_id: &str,
        path: &Path,
        tree: &tree_sitter::Tree,
        source: &str,
    ) -> Vec<crate::FreeMember> {
        self.extension.free_members(language_id, path, tree, source)
    }

    pub fn may_have_free_members(&self, language_id: &str, source: &str) -> bool {
        self.extension.may_have_free_members(language_id, source)
    }

    pub fn declared_types(&self, language_id: &str, path: &Path, source: &str) -> Vec<crate::FreeMember> {
        self.extension.declared_types(language_id, path, source)
    }

    pub fn types_in_use(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<crate::TypeInUse> {
        self.extension.types_in_use(language_id, tree, source)
    }

    pub fn name_site(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::NameSite> {
        self.extension.name_site(language_id, tree, source, byte)
    }

    pub fn described_function(&self, language_id: &str, described: &str) -> Option<TypeMember> {
        self.extension.described_function(language_id, described)
    }

    pub fn hands_down_statics(&self, language_id: &str) -> bool {
        self.extension.hands_down_statics(language_id)
    }

    pub fn import_aliases(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<(String, String)> {
        self.extension.import_aliases(language_id, tree, source)
    }

    pub fn declared_lambda(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        member: &crate::TypeMember,
    ) -> Option<crate::TakenLambda> {
        self.extension.declared_lambda(language_id, tree, source, member)
    }

    pub fn this_in_function(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str, at: usize) -> Option<ReceiverType> {
        self.extension.this_in_function(language_id, tree, source, at)
    }

    pub fn declared_names(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<Vec<String>> {
        self.extension.declared_names(language_id, tree, source, byte)
    }

    pub fn parameter_of_type(&self, language_id: &str, type_name: &str) -> Vec<String> {
        self.extension.parameter_of_type(language_id, type_name)
    }

    pub fn extended_type(
        &self,
        language_id: &str,
        member: &crate::FreeMember,
        types: &[String],
        up_from: &dyn Fn(&str) -> Vec<String>,
    ) -> Option<usize> {
        self.extension.extended_type(language_id, member, types, up_from)
    }

    pub fn extending_member(&self, language_id: &str, member: &crate::FreeMember, types: &[String]) -> Option<TypeMember> {
        self.extension.extending_member(language_id, member, types)
    }

    pub fn free_member_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        member: &crate::FreeMember,
        step: &MemberStep,
        types: &[String],
    ) -> Option<crate::ReceiverType> {
        self.extension.free_member_type(language_id, tree, source, member, step, types)
    }

    pub fn free_member_depends_on_arguments(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        member: &crate::FreeMember,
        step: &MemberStep,
    ) -> bool {
        self.extension.free_member_depends_on_arguments(language_id, tree, source, member, step)
    }

    pub fn type_members(
        &self,
        reader: &str,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        type_name: &str,
        view: MemberView,
    ) -> Vec<TypeMember> {
        self.extension.type_members(reader, language_id, tree, source, type_name, view)
    }

    /// What is written before a `.` resolves to.
    pub fn receiver_type(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
        receiver: &str,
    ) -> Option<ReceiverType> {
        self.extension.receiver_type(language_id, tree, source, byte, receiver)
    }

    /// The type of the member `step`, as `reader` writes it, that `type_name`
    /// declares in `source`.
    pub fn member_type(
        &self,
        reader: &str,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        type_name: &str,
        step: &MemberStep,
    ) -> Option<ReceiverType> {
        self.extension.member_type(reader, language_id, tree, source, type_name, step)
    }

    /// Whether `member_type` tells more once the types of the values given to
    /// `step` are known.
    pub fn member_depends_on_arguments(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        type_name: &str,
        step: &MemberStep,
    ) -> bool {
        self.extension.member_depends_on_arguments(language_id, tree, source, type_name, step)
    }

    /// Whether this extension generates code for `language_id`.
    pub fn generates_code(&self, language_id: &str) -> bool {
        self.extension.generates_code(language_id)
    }

    /// Every type with fields code generation can use.
    pub fn types_with_fields(&self, language_id: &str, tree: &tree_sitter::Tree, source: &str) -> Vec<TypeFields> {
        self.extension.types_with_fields(language_id, tree, source)
    }

    /// The source text `request` asks for.
    pub fn generate_code(&self, language_id: &str, request: CodeGeneration<'_>, indent_unit: &str) -> Option<String> {
        self.extension.generate_code(language_id, request, indent_unit)
    }

    /// The annotations offered after an `@` in a `language_id` file.
    pub fn annotation_candidates(&self, language_id: &str) -> Vec<crate::ImportCandidate> {
        self.extension.annotation_candidates(language_id)
    }

    /// Which of several candidates of one name the annotation whose `@` is at
    /// `at` is.
    pub fn annotation_meant(&self, language_id: &str, source: &str, at: usize) -> Option<crate::ImportCandidate> {
        self.extension.annotation_meant(language_id, source, at)
    }

    /// The edit that makes `qualified_name` resolve in `source`.
    pub fn import_edit(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        qualified_name: &str,
    ) -> Option<crate::ImportEdit> {
        self.extension.import_edit(language_id, tree, source, qualified_name)
    }

    /// The edits save action `action_id` makes before a `language_id` file is
    /// written.
    pub fn save_action_edits(
        &self,
        action_id: &str,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
    ) -> Vec<crate::SaveEdit> {
        self.extension.save_action_edits(action_id, language_id, tree, source)
    }

    /// The live templates offered in `language_id` files.
    pub fn snippets(&self, language_id: &str) -> Vec<crate::Snippet> {
        self.extension.snippets(language_id)
    }

    /// The words reserved in `language_id`.
    pub fn keywords(&self, language_id: &str) -> Vec<String> {
        self.extension.keywords(language_id)
    }

    /// A documentation-comment skeleton for the declaration at `byte`.
    pub fn doc_stub(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::DocStub> {
        self.extension.doc_stub(language_id, tree, source, byte)
    }

    /// The file-naming path string the caret at `byte` is inside.
    pub fn module_path_site(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::ModulePathSite> {
        self.extension.module_path_site(language_id, tree, source, byte)
    }

    /// How completion works at `byte`, where the plain word rule does not fit.
    pub fn completion_site(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::CompletionSite> {
        self.extension.completion_site(language_id, tree, source, byte)
    }

    /// What closes the tag the caret at `byte` just left open.
    pub fn closing_tag(
        &self,
        language_id: &str,
        tree: &tree_sitter::Tree,
        source: &str,
        byte: usize,
    ) -> Option<crate::TagClose> {
        self.extension.closing_tag(language_id, tree, source, byte)
    }

    /// Every configuration key this extension can offer for `project_root`.
    /// Resolving these can be slow (it may resolve a classpath), so callers
    /// run it off the UI thread.
    pub fn config_properties(&self, project_root: &Path, build_tool: &BuildToolHandle) -> Vec<ConfigProperty> {
        self.extension.config_properties(project_root, build_tool)
    }
}

/// A detected build tool, bundled with the extension that owns it.
///
/// This is what the core passes around in place of the `BuildTool` enum it
/// used to match on. Holding an `Arc` to the owning extension rather than a
/// borrow of the registry is what lets a long-running job keep working
/// through it — a build streams output for minutes and a `&Registry`
/// borrowed across that would conflict with every other frame's mutable
/// access to editor state.
#[derive(Clone)]
pub struct BuildToolHandle {
    /// The tool's id, leaked so it lasts the process — the same bargain
    /// [`crate::RegisteredLanguage::static_id`] makes, and for the same
    /// reason: nothing registered is ever unregistered.
    pub id: &'static str,
    pub display_name: String,
    extension: Arc<dyn Extension>,
}

impl std::fmt::Debug for BuildToolHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildToolHandle")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .finish_non_exhaustive()
    }
}

impl PartialEq for BuildToolHandle {
    /// Identity is the tool id — two handles to the same registered tool are
    /// the same tool, whichever lookup produced them.
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl BuildToolHandle {
    pub(crate) fn new(id: &'static str, display_name: String, extension: Arc<dyn Extension>) -> Self {
        Self {
            id,
            display_name,
            extension,
        }
    }

    /// The process for one of the tool's standard tasks, or `None` when this
    /// tool does not support that task at all.
    pub fn command(&self, project_root: &Path, task: BuildTask) -> Option<CommandSpec> {
        self.extension.build_command(self.id, project_root, task)
    }

    /// The process that runs only the tests `filter` names (a [`RunKind::Test`]
    /// target's entry point). `None` when the tool cannot narrow a test run.
    pub fn test_command(&self, project_root: &Path, filter: &str) -> Option<CommandSpec> {
        self.extension.test_command(self.id, project_root, filter)
    }

    /// The process that hands `arguments` to the tool's own program (`clean
    /// verify`). `None` when the tool runs no tasks.
    pub fn task_command(&self, project_root: &Path, arguments: &[String]) -> Option<CommandSpec> {
        self.extension.task_command(self.id, project_root, arguments)
    }

    /// The process that launches the project's own program. `None` when the
    /// tool does not know how to run anything; `Err` when it does but
    /// something (classpath resolution, a missing root module) failed.
    pub fn run_command(&self, project_root: &Path, run: &RunSpec) -> Option<Result<CommandSpec, String>> {
        self.extension.run_command(self.id, project_root, run)
    }

    /// The process that runs `target` waiting for a debugger on
    /// `127.0.0.1:port` — see [`Extension::debug_command`].
    pub fn debug_command(
        &self,
        project_root: &Path,
        target: crate::DebugTarget<'_>,
        port: u16,
    ) -> Option<Result<CommandSpec, String>> {
        self.extension.debug_command(self.id, project_root, target, port)
    }

    /// Where a successful build leaves its compiled output — needed by
    /// anything that analyses compiled artifacts rather than sources.
    pub fn classes_dir(&self, project_root: &Path) -> Option<PathBuf> {
        self.extension.classes_dir(self.id, project_root)
    }

    /// Everything the project needs on its runtime path, most specific
    /// first, compiled output included. `Err` on a real resolution failure.
    pub fn runtime_classpath(&self, project_root: &Path) -> Option<Result<Vec<PathBuf>, String>> {
        self.extension.runtime_classpath(self.id, project_root)
    }

    /// A best-effort classpath for reading metadata out of the project's
    /// dependencies — tolerant where [`Self::runtime_classpath`] is strict,
    /// because a background scan nobody asked for must never surface an
    /// error.
    pub fn analysis_classpath(&self, project_root: &Path) -> Vec<PathBuf> {
        self.extension.analysis_classpath(self.id, project_root)
    }

    /// The problem one line of this tool's output names, if any.
    pub fn parse_output_line(&self, line: &str) -> Option<BuildProblem> {
        self.extension.parse_build_output_line(self.id, line)
    }

    /// What would make a build that failed with `problems` succeed
    /// ([`Extension::failed_build_fixes`]).
    pub fn failed_build_fixes(&self, project_root: &Path, problems: &[BuildProblem]) -> Vec<ProjectFix> {
        self.extension.failed_build_fixes(self.id, project_root, problems)
    }

    /// The coverage data the last coverage run left on disk. `None` when the
    /// tool has no coverage support.
    pub fn coverage_results(&self, project_root: &Path) -> Option<Result<CoverageReport, String>> {
        self.extension.coverage_results(self.id, project_root)
    }

    /// Every test the last test run reported. Empty (not an error) when no
    /// report exists — a test task that never ran is an ordinary state.
    pub fn test_results(&self, project_root: &Path) -> Vec<TestCase> {
        self.extension.test_results(self.id, project_root)
    }

    /// The tests a task run in `dir` from `since` on reported (see
    /// [`Extension::task_tests`]).
    pub fn task_tests(&self, dir: &Path, since: SystemTime) -> Vec<TestCase> {
        self.extension.task_tests(self.id, dir, since)
    }

    /// `command`, a test run of this tool, with `arguments` for the tests'
    /// runtime (see [`Extension::with_test_runtime_arguments`]).
    pub fn with_test_runtime_arguments(&self, command: CommandSpec, arguments: &[String]) -> Option<Result<CommandSpec, String>> {
        self.extension.with_test_runtime_arguments(self.id, command, arguments)
    }

    /// Whether `case` belongs to a run narrowed to `filter`.
    pub fn test_case_matches(&self, case: &TestCase, filter: &str) -> bool {
        self.extension.test_case_matches(self.id, case, filter)
    }

    /// The filter that runs `failed` again (see [`Extension::failed_tests_filter`]).
    pub fn failed_tests_filter(&self, project_root: &Path, failed: &[&TestCase], ran: Option<&str>) -> Option<String> {
        self.extension.failed_tests_filter(self.id, project_root, failed, ran)
    }

    /// Where `case` lives, for click-to-jump. `None` is normal: a generated
    /// or nonstandard-layout test simply shows without a jump target.
    pub fn test_failure_location(&self, project_root: &Path, case: &TestCase) -> Option<TestFailureLocation> {
        self.extension.test_failure_location(self.id, project_root, case)
    }
}

/// A registered analyzer together with the extension that runs it — the
/// analyzer counterpart of [`BuildToolHandle`], and for the same reason: a
/// run lasts as long as the tool takes, so the background thread owns an
/// `Arc` to the extension rather than borrowing the registry.
#[derive(Clone)]
pub struct AnalyzerHandle {
    pub contribution: crate::AnalyzerContribution,
    extension: Arc<dyn Extension>,
}

impl std::fmt::Debug for AnalyzerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalyzerHandle")
            .field("id", &self.contribution.id)
            .finish_non_exhaustive()
    }
}

impl AnalyzerHandle {
    pub(crate) fn new(contribution: crate::AnalyzerContribution, extension: Arc<dyn Extension>) -> Self {
        Self { contribution, extension }
    }

    pub fn id(&self) -> &str {
        &self.contribution.id
    }

    pub fn display_name(&self) -> &str {
        &self.contribution.display_name
    }

    /// Runs the tool and reads its report.
    pub fn run(&self, run: &crate::AnalyzerRun) -> Result<Vec<crate::AnalyzerFinding>, String> {
        self.extension.run_analyzer(&self.contribution.id, run)
    }
}
