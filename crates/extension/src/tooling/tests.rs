//! Tests: those found in a file, their results and their coverage.

use std::path::PathBuf;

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

/// One test a [`ProjectTask`] reported, with where its failure lives when the
/// extension can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskTestResult {
    pub case: TestCase,
    pub at: Option<TestFailureLocation>,
}
