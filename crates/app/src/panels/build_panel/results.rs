//! What a finished run left behind: tests, coverage, problems it may be mended
//! of.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fg_core::{BuildProblem, BuildToolHandle, EditorState, LineCoverage, ProblemSeverity};

use super::{BuildRow, BuildState, Stage, has_failed};

/// One coverage run's own outcome: every source file JaCoCo reported data
/// for, paired with its per-line marks — or the error reading/parsing
/// `jacoco.xml` hit. Named alias purely to keep `BuildState`'s own field
/// and `take_coverage_result`'s signature legible (`clippy::
/// type_complexity` otherwise flags the inline nested-generic spelling).
pub(super) type CoverageResult = Result<Vec<(PathBuf, Vec<LineCoverage>)>, String>;

impl BuildState {
    /// Asks `tool` for its last test run's results and appends a pass/fail
    /// summary line plus one clickable row per
    /// failing/errored test to the log — reusing `BuildRow`'s own
    /// `BuildProblem` shape (`column: 1`, since a test failure's own
    /// "where" is a line, the same as Gradle's own column-less compiler
    /// errors already use) rather than growing a second, parallel
    /// click-to-jump row type just for this.
    pub(super) fn append_test_summary(&mut self, project_root: &Path, tool: &BuildToolHandle, filter: Option<&str>) {
        let mut cases = tool.test_results(project_root);
        if let Some(filter) = filter {
            cases.retain(|case| tool.test_case_matches(case, filter));
        }
        self.append_cases(project_root, tool, &cases, filter, true);
    }

    /// The same for the tests a task ran, if it did. Those that failed are
    /// offered to be run again only if the tool's own test run is where they
    /// are from, which knows no integration tests.
    pub(super) fn append_task_summary(&mut self, project_root: &Path, tool: &BuildToolHandle, dir: &Path, started: SystemTime) {
        let cases = tool.task_tests(dir, started);
        let mut failed = cases.iter().filter(|case| has_failed(case)).peekable();
        let can_run_again = failed.peek().is_some() && {
            let of_a_test_run = tool.test_results(project_root);
            failed.all(|case| of_a_test_run.contains(case))
        };
        self.append_cases(project_root, tool, &cases, None, can_run_again);
    }

    fn append_cases(
        &mut self,
        project_root: &Path,
        tool: &BuildToolHandle,
        cases: &[fg_core::TestCase],
        filter: Option<&str>,
        can_run_again: bool,
    ) {
        // A run that left no report (pytest prints its own summary) has
        // nothing to add to its output.
        if cases.is_empty() {
            return;
        }
        let failed: Vec<&fg_core::TestCase> = cases.iter().filter(|case| has_failed(case)).collect();
        if can_run_again && !failed.is_empty() {
            self.failed_tests = tool.failed_tests_filter(project_root, &failed, filter).map(|filter| (filter, failed.len()));
        }
        self.push_test_rows(cases, |case| {
            tool.test_failure_location(project_root, case).map(|at| (at.path, at.line))
        });
    }

    /// Appends the pass/fail summary line and one clickable row per failing
    /// case. `locate` says where a case's failure lives, when it is known.
    pub(super) fn push_test_rows(
        &mut self,
        cases: &[fg_core::TestCase],
        locate: impl Fn(&fg_core::TestCase) -> Option<(PathBuf, usize)>,
    ) {
        let summary = fg_core::summarize(cases);
        self.rows.push(BuildRow {
            text: String::new(),
            problem: None,
        });
        self.rows.push(BuildRow {
            text: format!(
                "Tests: {} total, {} passed, {} failed, {} errored, {} skipped",
                summary.total,
                summary.passed(),
                summary.failed,
                summary.errored,
                summary.skipped
            ),
            problem: None,
        });
        for case in cases.iter().filter(|case| has_failed(case)) {
            let label = if case.classname.is_empty() { case.name.clone() } else { format!("{}.{}", case.classname, case.name) };
            let problem = locate(case).map(|(path, line)| BuildProblem {
                path,
                line,
                column: 1,
                severity: ProblemSeverity::Error,
                message: label.clone(),
            });
            self.rows.push(BuildRow {
                text: format!("FAILED  {label}"),
                problem,
            });
        }
    }

    /// Asks `tool` for the coverage its last run recorded, already resolved
    /// to real files, and appends a one-line summary to the log either way — same "summarize the batch result into the log"
    /// pattern `append_test_summary` already established for `Stage::
    /// Test`.
    pub(super) fn finish_coverage(&mut self, project_root: &Path, tool: &BuildToolHandle) {
        let result = tool
            .coverage_results(project_root)
            .unwrap_or_else(|| Err(format!("{} reports no coverage data", tool.display_name)));
        self.rows.push(BuildRow {
            text: String::new(),
            problem: None,
        });
        match &result {
            Ok(files) => self.rows.push(BuildRow {
                text: format!("Coverage: {} source file(s) with data", files.len()),
                problem: None,
            }),
            Err(err) => self.rows.push(BuildRow {
                text: format!("Coverage report couldn't be read: {err}"),
                problem: None,
            }),
        }
        self.coverage_result = Some(result);
    }

    /// Takes in what the running task printed and starts what follows it (the
    /// program after its compile). Called every frame, by the app as well as by
    /// the panel: a run goes on while another tab of the dock is on screen.
    /// Asks the build tool what would make the build that failed succeed. Not
    /// for a program that ran and failed.
    pub(super) fn look_for_fixes(&mut self) {
        let is_build = matches!(
            self.stage,
            Some(Stage::Build | Stage::Task { .. } | Stage::RunCompiling { .. } | Stage::Test { .. } | Stage::TaskTests { .. } | Stage::Coverage { .. })
        );
        if let (true, Some(tool), Some(root)) = (is_build, &self.output_tool, &self.output_root) {
            let problems: Vec<BuildProblem> = self.rows.iter().filter_map(|row| row.problem.clone()).collect();
            self.fixes = tool.failed_build_fixes(root, &problems);
        }
    }
}

/// Applies a completed "Run with Coverage" run's per-file results to every
/// currently open tab, keyed by path — same wholesale-replace-including-
/// to-empty shape `static_analysis::apply_results` already established for
/// Checkstyle/PMD/SpotBugs. Only open tabs get results (the same
/// "this is the squiggle-pipeline's own existing scope" rule those three
/// already follow) — a file opened *after* this run simply has no marks
/// until the next "Run with Coverage."
pub fn apply_coverage_results(state: &mut EditorState, results: &[(PathBuf, Vec<LineCoverage>)]) {
    for doc in &mut state.open_tabs {
        doc.coverage_lines = results
            .iter()
            .find(|(path, _)| *path == doc.path)
            .map(|(_, lines)| lines.clone())
            .unwrap_or_default();
    }
}
