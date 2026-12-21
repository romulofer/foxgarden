use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Per-project settings written once at scaffold time (`PLAN.md` Track 29
/// Phase 3), sibling of `run_config.rs`'s own `.foxgarden/run_configs.json`
/// convention — checked into the project like the code it describes, not
/// this app's own `eframe::Storage` (that's for settings that shouldn't
/// travel with the project, like the last-open project or the UI theme).
///
/// An *existing* project opened normally (not created through the wizard)
/// simply has none of this — `#[serde(default)]` plus `load_project_config`
/// returning the default on a missing file means "no `.foxgarden/
/// project.json` at all" and "one that says nothing in particular" are the
/// same case, and the extension's own release detection is exactly the fallback
/// that already handles it. Files written before the fields were renamed
/// (`java_release`, `jdk_home`) still read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    /// The runtime release the project was scaffolded for — redundant with
    /// what the project's own build file already states, kept here anyway as
    /// the wizard's own record of intent, independent of a build file a user
    /// could hand-edit later.
    #[serde(alias = "java_release")]
    pub runtime_release: Option<u32>,
    /// The specific runtime installation (from the machine-wide inventory) the
    /// wizard scaffolded this project against, if the user picked one rather
    /// than leaving it to auto-detection.
    #[serde(with = "runtime_home_as_string", alias = "jdk_home")]
    pub runtime_home: Option<PathBuf>,
    /// The folder language servers treat as the project, relative to the
    /// project root with `/` separators (`"services/billing"`); `None` is
    /// the project root itself. On a large multi-module project, scoping a
    /// server to one module is what keeps its indexing to that module
    /// (`TECHNICAL_DEBT.md` #30). Read it through `language_server_root`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language_server_root: Option<String>,
    /// One server's own root, by server id, in the same form as
    /// `language_server_root`, which it overrides for that server: a Kotlin
    /// backend and a TypeScript frontend each get their own module. Read it
    /// through `language_server_root_for`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub language_server_roots: BTreeMap<String, String>,
    /// Settings > Project Settings: the settings an extension declares for a
    /// project, by id. One left at its default has no entry. The extension
    /// reads them from the file itself, under this key.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
}

impl ProjectConfig {
    /// The folder language servers should be rooted at for the project at
    /// `project_root`: the saved `language_server_root` when it names an
    /// existing folder inside the project, the project root otherwise (a
    /// stale or hand-edited value never points a server outside it).
    pub fn language_server_root(&self, project_root: &Path) -> PathBuf {
        self.language_server_root
            .as_deref()
            .and_then(|relative| inside_project(project_root, relative))
            .unwrap_or_else(|| project_root.to_path_buf())
    }

    /// The folder the server `server_id` should be rooted at: its own entry
    /// in `language_server_roots` when that names an existing folder inside
    /// the project, `language_server_root` otherwise.
    pub fn language_server_root_for(&self, project_root: &Path, server_id: &str) -> PathBuf {
        self.language_server_roots
            .get(server_id)
            .and_then(|relative| inside_project(project_root, relative))
            .unwrap_or_else(|| self.language_server_root(project_root))
    }
}

/// `relative` joined onto `project_root`, if it is a plain relative path
/// (no `..`, no root, no drive) naming an existing directory.
fn inside_project(project_root: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = project_root.to_path_buf();
    for part in relative.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".") {
        let mut components = Path::new(part).components();
        match (components.next(), components.next()) {
            (Some(std::path::Component::Normal(name)), None) => path.push(name),
            _ => return None,
        }
    }
    (path != project_root && path.is_dir()).then_some(path)
}

/// `folder` as `ProjectConfig::language_server_root` stores it: relative to
/// `project_root`, `/`-separated. `None` when `folder` is the project root
/// itself or lies outside it.
pub fn relative_language_server_root(project_root: &Path, folder: &Path) -> Option<String> {
    let relative = folder.strip_prefix(project_root).ok()?;
    let parts: Vec<String> = relative
        .components()
        .map(|component| match component {
            std::path::Component::Normal(name) => name.to_str().map(str::to_owned),
            _ => None,
        })
        .collect::<Option<_>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Same "lossy but infallible" reasoning as `run_config.rs`'s own
/// `working_dir_as_string`: a non-UTF-8 `runtime_home` (real, if rare, on Unix)
/// should never turn one field into a hard failure that loses the rest of
/// the file.
mod runtime_home_as_string {
    use std::path::PathBuf;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(path: &Option<PathBuf>, serializer: S) -> Result<S::Ok, S::Error> {
        path.as_ref().map(|p| p.display().to_string()).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<PathBuf>, D::Error> {
        Ok(Option::<String>::deserialize(deserializer)?.map(PathBuf::from))
    }
}

fn project_config_path(project_root: &Path) -> PathBuf {
    project_root.join(".foxgarden").join("project.json")
}

/// Parses whatever `save_project_config` last wrote — or, forward-
/// compatibly, whatever a newer FoxGarden version wrote and this one
/// doesn't fully understand yet: an unrecognized key is ignored, and
/// `#[serde(default)]` means a missing field fills in from
/// `ProjectConfig::default()` rather than failing the whole parse.
/// Malformed JSON (or no file at all, via `load_project_config`) yields the
/// default config rather than an error — same "missing/corrupt persisted
/// state is never fatal" discipline every other file like this in this
/// codebase already follows.
pub fn parse_project_config(input: &str) -> ProjectConfig {
    serde_json::from_str(input).unwrap_or_default()
}

pub fn serialize_project_config(config: &ProjectConfig) -> String {
    serde_json::to_string_pretty(config).expect("ProjectConfig serialization is infallible")
}

/// The config saved for the project at `project_root` — `ProjectConfig::
/// default()`, not an error, if none was ever saved (the common case: only
/// a project created through the New Project wizard has one at all).
pub fn load_project_config(project_root: &Path) -> ProjectConfig {
    std::fs::read_to_string(project_config_path(project_root))
        .map(|s| parse_project_config(&s))
        .unwrap_or_default()
}

/// Inverse of `load_project_config`: writes `config` to `.foxgarden/
/// project.json` under `project_root`, creating the `.foxgarden` directory
/// first if it doesn't exist yet.
pub fn save_project_config(project_root: &Path, config: &ProjectConfig) -> std::io::Result<()> {
    let path = project_config_path(project_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::write_atomically(&path, serialize_project_config(config).as_bytes())
}

#[cfg(test)]
#[path = "project_config_test.rs"]
mod project_config_test;
