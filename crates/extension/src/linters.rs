//! The program a project checks its files with (its ESLint, its Ruff), run on
//! one file at a time by the editor itself. Unlike an analyzer
//! ([`crate::AnalyzerContribution`]), which the user sets up and starts over a
//! whole project, it is found in the project and says how to mend what it finds.

use std::ops::Range;
use std::sync::Arc;

use crate::{CommandSpec, Extension, ProblemSeverity, SaveEdit};

/// What checks a file: it is given the text, which may not be saved yet, on its
/// standard input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linter {
    /// What it is called: `"ESLint"`.
    pub name: String,
    pub command: CommandSpec,
    /// It reads the file itself instead, and so finds only what is saved.
    pub reads_saved_file: bool,
    /// Writes the text it is given with all mended that it mends by itself, for
    /// a linter whose report does not tell which of its fixes those are
    /// ([`LintFix::is_automatic`]).
    pub fix_all: Option<CommandSpec>,
}

/// A problem a linter found. Ranges are in bytes of the text it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintFinding {
    /// Empty for a problem at a point.
    pub range: Range<usize>,
    pub severity: ProblemSeverity,
    pub message: String,
    /// The rule it breaks: `"no-unused-vars"`, `"F401"`.
    pub rule: Option<String>,
    /// The code does not parse, which the editor may have told already.
    pub is_syntax: bool,
    /// What makes it go away, each on its own.
    pub fixes: Vec<LintFix>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintFix {
    /// In the linter's words, where it says what the fix does.
    pub title: Option<String>,
    /// To the text the linter was given.
    pub edits: Vec<SaveEdit>,
    /// The linter would do it by itself when asked to fix the file. The others
    /// may change what the code does.
    pub is_automatic: bool,
}

/// A [`Linter`] together with the extension that reads what it writes, for the
/// thread that waits for it.
#[derive(Clone)]
pub struct LinterHandle {
    pub linter: Linter,
    extension: Arc<dyn Extension>,
}

impl std::fmt::Debug for LinterHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinterHandle").field("linter", &self.linter).finish_non_exhaustive()
    }
}

impl LinterHandle {
    pub(crate) fn new(linter: Linter, extension: Arc<dyn Extension>) -> Self {
        Self { linter, extension }
    }

    /// What the linter found in `source`, by what it wrote.
    pub fn findings(&self, source: &str, stdout: &str, stderr: &str) -> Result<Vec<LintFinding>, String> {
        self.extension.lint_findings(&self.linter, source, stdout, stderr)
    }
}
