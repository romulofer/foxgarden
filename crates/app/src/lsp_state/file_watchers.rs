//! The files a server asked to hear about (`client/registerCapability` for
//! `workspace/didChangeWatchedFiles`). jdt.ls, for one, registers its
//! watchers (`**/*.java`, `**/pom.xml`, `**/*.gradle`, ...) only when the
//! client declares the dynamic registration, and without the events it goes
//! on compiling against what the files were before a `git pull` or a branch
//! switch. The app already watches every project folder (`app.rs`
//! `sync_watched_dirs`); `LspState::files_changed_on_disk` sends each server
//! the changes its watchers match.

use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

use super::uri_to_path;
use crate::glob::glob_regex;

const WATCH_CREATE: u8 = 1;
const WATCH_CHANGE: u8 = 2;
const WATCH_DELETE: u8 = 4;

/// One registration's watchers, under the id the server gave it.
#[derive(Default)]
pub(super) struct FileWatchers {
    registrations: Vec<(String, Vec<Watcher>)>,
}

struct Watcher {
    /// The glob, anchored at both ends, over a `/`-separated path.
    glob: Regex,
    /// A relative pattern's base folder: the glob is matched against the
    /// path below it.
    base: Option<PathBuf>,
    /// Which kinds of change (`WATCH_*` bits).
    kind: u8,
}

impl FileWatchers {
    /// `client/registerCapability`'s params: keeps every registration for
    /// `workspace/didChangeWatchedFiles`, ignores the rest.
    pub(super) fn register(&mut self, params: &Value) {
        let registrations = params.get("registrations").and_then(Value::as_array);
        for registration in registrations.into_iter().flatten() {
            if registration.get("method").and_then(Value::as_str) != Some("workspace/didChangeWatchedFiles") {
                continue;
            }
            let Some(id) = registration.get("id").and_then(Value::as_str) else {
                continue;
            };
            let watchers = registration
                .pointer("/registerOptions/watchers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Watcher::parse)
                .collect();
            self.registrations.retain(|(existing, _)| existing != id);
            self.registrations.push((id.to_string(), watchers));
        }
    }

    /// `client/unregisterCapability`'s params. The protocol spells the list
    /// `unregisterations`.
    pub(super) fn unregister(&mut self, params: &Value) {
        let unregistrations = params
            .get("unregisterations")
            .or_else(|| params.get("unregistrations"))
            .and_then(Value::as_array);
        for unregistration in unregistrations.into_iter().flatten() {
            if let Some(id) = unregistration.get("id").and_then(Value::as_str) {
                self.registrations.retain(|(existing, _)| existing != id);
            }
        }
    }

    /// Whether some watcher asks for a change of kind `typ` to `path`.
    pub(super) fn wants(&self, path: &Path, typ: lsp_types::FileChangeType) -> bool {
        let bit = match typ {
            lsp_types::FileChangeType::CREATED => WATCH_CREATE,
            lsp_types::FileChangeType::DELETED => WATCH_DELETE,
            _ => WATCH_CHANGE,
        };
        self.registrations
            .iter()
            .flat_map(|(_, watchers)| watchers)
            .any(|watcher| watcher.kind & bit != 0 && watcher.matches(path))
    }
}

impl Watcher {
    /// A `FileSystemWatcher`: `globPattern` is a glob, or a relative pattern
    /// (`{ baseUri, pattern }`, the base a URI or a workspace folder).
    fn parse(value: &Value) -> Option<Self> {
        let kind = value
            .get("kind")
            .and_then(Value::as_u64)
            .map_or(WATCH_CREATE | WATCH_CHANGE | WATCH_DELETE, |kind| kind as u8);
        let (pattern, base) = match value.get("globPattern")? {
            Value::String(pattern) => (pattern.as_str(), None),
            Value::Object(relative) => {
                let base = relative.get("baseUri")?;
                let base = base.as_str().or_else(|| base.get("uri").and_then(Value::as_str))?;
                let base = uri_to_path(&base.parse().ok()?)?;
                (relative.get("pattern")?.as_str()?, Some(base))
            }
            _ => return None,
        };
        Some(Self {
            glob: glob_regex(pattern)?,
            base,
            kind,
        })
    }

    fn matches(&self, path: &Path) -> bool {
        let path = match &self.base {
            Some(base) => match path.strip_prefix(base) {
                Ok(below) => below,
                Err(_) => return false,
            },
            None => path,
        };
        self.glob.is_match(&path.to_string_lossy().replace('\\', "/"))
    }
}

#[cfg(test)]
#[path = "file_watchers_test.rs"]
mod file_watchers_test;
