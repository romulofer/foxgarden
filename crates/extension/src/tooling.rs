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

mod build_tool_handle;
mod command;
mod extension_handle;
mod scaffolds;
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::Extension;

pub use build_tool_handle::{BuildToolHandle, FoundClasspath};
pub use command::{BuildProblem, CommandSpec, ProblemSeverity, RunSpec};
pub use extension_handle::ExtensionHandle;
pub use scaffolds::{LocalizedText, ScaffoldContribution, ScaffoldSpec};
pub use tests::{
    CoverageReport, CoverageStatus, LineCoverage, TaskTestResult, TestCase, TestFailureLocation, TestOutcome,
    TestSummary, summarize,
};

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
    /// the project. Checked in order, first match wins. One that starts with a
    /// `*` stands for every name with that ending (`*.rockspec`), which takes
    /// listing the folder.
    pub marker_files: Vec<String>,
}

impl BuildToolContribution {
    /// Whether `project_root` holds one of the marker files.
    pub fn is_marked(&self, project_root: &Path) -> bool {
        self.marker_files.iter().any(|name| match name.strip_prefix('*') {
            None => project_root.join(name).is_file(),
            Some(ending) => std::fs::read_dir(project_root).is_ok_and(|entries| {
                entries
                    .flatten()
                    .any(|entry| entry.file_name().to_string_lossy().ends_with(ending) && entry.path().is_file())
            }),
        })
    }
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

/// What a [`RunTarget`] starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    /// A program's entry point, launched through the build tool's run.
    Main,
    /// A class or module of tests, run through the build tool's test task.
    Test,
    /// One test, run through the build tool's test task.
    SingleTest,
    /// A task that a build's own file declares, run by its name.
    Task,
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
    /// For a [`RunKind::Task`], what [`crate::Extension::task_command`] takes.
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
    /// Further files it rewrites, before `file`: the version catalog a build file
    /// takes the dependency from. `Extension::apply_project_fix` is asked for each,
    /// named as `file` then.
    pub also: Vec<PathBuf>,
    /// The qualified name the file with the problem has to import as well, for
    /// a name used there without an import (`Extension::import_edit` writes
    /// it). Such a fix is offered only when the language server has no import
    /// of that name to offer: when it has, the project does not lack anything.
    pub import: Option<String>,
}

/// A search outside of the project for the library a name comes from. Offered
/// after the [`ProjectFix`]es, and only run when the user picks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySearch {
    /// Says where the name is sent to.
    pub title: Vec<LocalizedText>,
    /// The name to look for, in full.
    pub name: String,
    /// The file that uses it.
    pub file: PathBuf,
}

/// Gets the text at an `https` address, for [`crate::Extension::found_libraries`].
pub type FetchText<'a> = dyn Fn(&str) -> Result<String, String> + Sync + 'a;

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

/// A command line of a build tool that runs the project, as the project's own
/// files declare it: `run dev` for a `package.json` with a `dev` script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunTask {
    /// What a run configuration of it is called.
    pub label: String,
    /// What follows the tool's name, as [`crate::Extension::task_command`]
    /// takes it once split.
    pub task: String,
    /// Where it runs, relative to the project; `None` at its root.
    pub dir: Option<PathBuf>,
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

    /// The tool's program that the project at `project_root` has.
    pub fn in_project(&self, project_root: &Path) -> Option<PathBuf> {
        self.extension.project_analyzer(&self.contribution.id, project_root)
    }

    /// Runs the tool and reads its report.
    pub fn run(&self, run: &crate::AnalyzerRun) -> Result<Vec<crate::AnalyzerFinding>, String> {
        self.extension.run_analyzer(&self.contribution.id, run)
    }
}
