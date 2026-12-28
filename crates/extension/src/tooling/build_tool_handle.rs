//! A build tool together with the extension that knows it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::command::{BuildProblem, CommandSpec, RunSpec};
use super::tests::{CoverageReport, TestCase, TestFailureLocation};
use super::{BuildTask, ProjectFix, RunTask};
use crate::Extension;

/// What is known of the classpath of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundClasspath {
    pub entries: Vec<PathBuf>,
    /// Why some of it, or all, is missing.
    pub problem: Option<String>,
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

    /// The command lines of the tool that run the project, as it declares them
    /// itself: see [`Extension::run_tasks`].
    pub fn run_tasks(&self, project_root: &Path) -> Vec<RunTask> {
        self.extension.run_tasks(self.id, project_root)
    }

    /// The process that compiles only what `run` launches: see
    /// [`Extension::compile_program`].
    pub fn compile_program(&self, project_root: &Path, run: &RunSpec) -> Option<Result<CommandSpec, String>> {
        self.extension.compile_program(self.id, project_root, run)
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

    /// Whether what its tasks start can be debugged
    /// ([`crate::DebugTarget::Task`]).
    pub fn debugs_tasks(&self, project_root: &Path) -> bool {
        self.debug_command(project_root, crate::DebugTarget::Task(&[]), 1).is_some()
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
    /// dependencies: tolerant where [`Self::runtime_classpath`] is strict, one
    /// module that fails does not take the others with it.
    pub fn analysis_classpath(&self, project_root: &Path) -> FoundClasspath {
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
