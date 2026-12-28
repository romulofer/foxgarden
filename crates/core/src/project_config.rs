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
    /// One server's own roots, by server id, in the same form as
    /// `language_server_root`, which they override for that server: a Kotlin
    /// backend and a TypeScript frontend each get their own module. With
    /// several the server is started once for each. A single one is written as
    /// a plain string, as before there could be more. Read them through
    /// `language_server_roots_for`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty", with = "one_or_more_by_id")]
    pub language_server_roots: BTreeMap<String, Vec<String>>,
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

    /// The folders the server `server_id` should be rooted at, at least one:
    /// those of its own entry in `language_server_roots` that exist inside the
    /// project, `language_server_root` without any. None is within another: a
    /// file has one server.
    pub fn language_server_roots_for(&self, project_root: &Path, server_id: &str) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        for relative in self.language_server_roots.get(server_id).into_iter().flatten() {
            if let Some(root) = inside_project(project_root, relative)
                && !roots.iter().any(|other| other.starts_with(&root) || root.starts_with(other))
            {
                roots.push(root);
            }
        }
        if roots.is_empty() {
            roots.push(self.language_server_root(project_root));
        }
        roots
    }
}

/// A map whose values are lists, a list of one written as its only item.
mod one_or_more_by_id {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum OneOrMore {
        One(String),
        More(Vec<String>),
    }

    pub fn serialize<S: Serializer>(map: &BTreeMap<String, Vec<String>>, serializer: S) -> Result<S::Ok, S::Error> {
        let written: BTreeMap<&String, OneOrMore> = map
            .iter()
            .map(|(id, values)| match values.as_slice() {
                [only] => (id, OneOrMore::One(only.clone())),
                values => (id, OneOrMore::More(values.to_vec())),
            })
            .collect();
        written.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
        let read = BTreeMap::<String, OneOrMore>::deserialize(deserializer)?;
        Ok(read
            .into_iter()
            .map(|(id, value)| match value {
                OneOrMore::One(only) => (id, vec![only]),
                OneOrMore::More(values) => (id, values),
            })
            .collect())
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
/// default config rather than an error; `save_project_config` then leaves the
/// file alone.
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
/// first if it doesn't exist yet. A file there that cannot be read as a config
/// (a comma missing after an edit by hand) is an error, not written over: what
/// it says was never loaded, so it would be lost.
pub fn save_project_config(project_root: &Path, config: &ProjectConfig) -> std::io::Result<()> {
    let path = project_config_path(project_root);
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Err(err) = serde_json::from_str::<ProjectConfig>(&text)
    {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{}: {err}", path.display())));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::write_atomically(&path, serialize_project_config(config).as_bytes())
}

#[cfg(test)]
#[path = "project_config_test.rs"]
mod project_config_test;
