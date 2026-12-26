//! What the language servers say about files no tab has open. A document
//! keeps its own diagnostics as byte ranges into its buffer; a closed file has
//! no buffer, so its problems stay at the position the server gave, for the
//! project tree to mark and the Problems tab to list.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fg_core::Severity;

/// One problem in a file as it is on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProblem {
    /// 0-based.
    pub line: u32,
    /// In UTF-16 units, as every position a server sends.
    pub column: u32,
    pub severity: Severity,
    pub message: String,
}

/// Every file's problems, by the server that reported them. What is said of an
/// open file is kept too: when its tab closes, not every server says it again.
/// Whoever reads this leaves the open files out.
#[derive(Default)]
pub struct ProjectProblems {
    files: BTreeMap<PathBuf, Vec<(String, Vec<FileProblem>)>>,
    revision: u64,
}

impl ProjectProblems {
    /// Changes whenever the problems do, for what is derived from them to be
    /// kept between frames.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The files with a problem, in path order.
    pub fn files(&self) -> impl Iterator<Item = (&Path, impl Iterator<Item = &FileProblem> + Clone)> {
        self.files
            .iter()
            .map(|(path, servers)| (path.as_path(), servers.iter().flat_map(|(_, problems)| problems)))
    }

    /// Takes `problems` as all `server` has to say about `path`. A server
    /// importing a project repeats itself for every file, so saying the same
    /// again is no change.
    pub(crate) fn set(&mut self, server: &str, path: PathBuf, mut problems: Vec<FileProblem>) {
        problems.sort_by_key(|problem| (problem.line, problem.column));
        let known = self
            .files
            .get(&path)
            .and_then(|servers| servers.iter().find(|(id, _)| id == server))
            .map_or(&[][..], |(_, problems)| problems);
        if known == problems {
            return;
        }
        self.revision += 1;
        let servers = self.files.entry(path.clone()).or_default();
        servers.retain(|(id, _)| id != server);
        if !problems.is_empty() {
            servers.push((server.to_string(), problems));
        }
        if servers.is_empty() {
            self.files.remove(&path);
        }
    }

    /// Drops everything `server` said: its session is over.
    pub(super) fn forget_server(&mut self, server: &str) {
        self.retain(|_, id| id != server);
    }

    /// The same for each one that `is_it`.
    pub(super) fn forget_servers(&mut self, is_it: impl Fn(&str) -> bool) {
        self.retain(|_, id| !is_it(id));
    }

    /// Drops what `server` said about `path`, or about the files in it.
    pub(super) fn forget_path(&mut self, server: &str, path: &Path) {
        self.retain(|file, id| id != server || !file.starts_with(path));
    }

    fn retain(&mut self, keep: impl Fn(&Path, &str) -> bool) {
        let mut changed = false;
        self.files.retain(|path, servers| {
            let before = servers.len();
            servers.retain(|(id, _)| keep(path, id));
            changed |= servers.len() != before;
            !servers.is_empty()
        });
        if changed {
            self.revision += 1;
        }
    }
}

#[cfg(test)]
#[path = "project_problems_test.rs"]
mod project_problems_test;
