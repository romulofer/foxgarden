//! Marks the files with errors and the folders that hold them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::lsp_state::ProjectProblems;

/// Every path the tree marks as having an error.
pub(super) struct ErrorMarks<'a> {
    pub(super) open: HashSet<PathBuf>,
    pub(super) closed: &'a HashSet<PathBuf>,
}

impl ErrorMarks<'_> {
    pub(super) fn contains(&self, path: &Path) -> bool {
        self.open.contains(path) || self.closed.contains(path)
    }
}

/// The files no tab has open that a language server found an error in, and
/// the folders above them. There may be thousands, so they are worked out
/// again only when the problems or the open tabs change.
#[derive(Default)]
pub(super) struct ClosedErrors {
    /// The problems' revision, the project and the tabs `paths` is for.
    seen: Option<(u64, PathBuf, Vec<PathBuf>)>,
    pub(super) paths: HashSet<PathBuf>,
}

impl ClosedErrors {
    pub(super) fn refresh(&mut self, problems: &ProjectProblems, open: &[fg_core::Document], root: &Path) {
        let current = self.seen.as_ref().is_some_and(|(revision, seen_root, tabs)| {
            *revision == problems.revision() && seen_root == root && tabs.iter().eq(open.iter().map(|doc| &doc.path))
        });
        if current {
            return;
        }
        self.seen = Some((
            problems.revision(),
            root.to_path_buf(),
            open.iter().map(|doc| doc.path.clone()).collect(),
        ));
        self.paths.clear();
        for (path, mut found) in problems.files() {
            if found.any(|problem| problem.severity == fg_core::Severity::Error) && !open.iter().any(|doc| doc.path == path) {
                mark_up_to(&mut self.paths, path, root);
            }
        }
    }
}

/// Adds `path` and every folder from it up to `root`; nothing for a path
/// outside it.
fn mark_up_to(paths: &mut HashSet<PathBuf>, path: &Path, root: &Path) {
    if !path.starts_with(root) {
        return;
    }
    for path in path.ancestors() {
        // Another file in the same folder already marked the rest.
        if !paths.insert(path.to_path_buf()) || path == root {
            break;
        }
    }
}

/// Each open file with an error-severity diagnostic (its own syntax errors,
/// an analyzer's or a language server's), and every folder from it up to
/// `root`. Built once per frame before the tree walk; it scans open documents, never
/// the project, and stops at a file's first error.
pub(crate) fn error_paths(open: &[fg_core::Document], root: &Path) -> HashSet<PathBuf> {
    let mut paths = HashSet::new();
    for doc in open {
        let has_error = doc
            .diagnostics
            .iter()
            .chain(doc.analyzer_diagnostics.values().flatten())
            .chain(doc.lsp_diagnostics.iter())
            .any(|diagnostic| diagnostic.severity == fg_core::Severity::Error);
        if has_error {
            mark_up_to(&mut paths, &doc.path, root);
        }
    }
    paths
}
