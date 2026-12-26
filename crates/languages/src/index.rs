//! An index of extensions to install: a JSON file that somebody publishes, with
//! the address and the checksum of each extension's archive.
//!
//! ```json
//! { "extensions": [ {
//!     "id": "ini-lang", "name": "INI files", "version": "0.2.0",
//!     "description": "Highlights INI files.",
//!     "url": "https://example.org/ini-lang-0.2.0.zip",
//!     "sha256": "2cf2…"
//! } ] }
//! ```
//!
//! The archive holds the extension's folder, or what is in it. This only reads
//! the file and unpacks into place; downloading and checking are the caller's.

use std::path::{Path, PathBuf};

use fg_extension::{Extension, ExtensionInfo};
use serde::Deserialize;

use crate::InstalledEntry;
use crate::installed::{InstalledExtension, MANIFEST_FILE};
use crate::manage::{ManageError, is_folder_name, refuse_links};

/// An extension that an index offers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IndexedExtension {
    pub id: String,
    /// Its id, where the index gives none.
    #[serde(default)]
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub url: String,
    /// Of the archive, in hexadecimal digits.
    pub sha256: String,
}

impl IndexedExtension {
    /// Why it cannot be offered.
    fn problem(&self) -> Option<&'static str> {
        if !is_folder_name(&self.id) {
            Some("its id cannot name a folder")
        } else if self.version.is_empty() {
            Some("it has no version")
        } else if self.sha256.len() != 64 || !self.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Some("its sha256 is not one")
        } else {
            None
        }
    }

    /// Whether it is a later version than `installed`.
    pub fn is_newer_than(&self, installed: &str) -> bool {
        version_order(&self.version) > version_order(installed)
    }
}

/// The numbers of a version, and whether it is a release: `1.10.0-beta` comes
/// after `1.9` and before `1.10`.
fn version_order(version: &str) -> (Vec<u64>, bool) {
    let version = version.strip_prefix('v').unwrap_or(version);
    // What follows a `+` names a build, not a version.
    let version = version.split('+').next().unwrap_or_default();
    let (numbers, is_release) = version.split_once('-').map_or((version, true), |(numbers, _)| (numbers, false));
    let mut numbers: Vec<u64> = numbers.split('.').map(|number| number.parse().unwrap_or(0)).collect();
    while numbers.last() == Some(&0) {
        numbers.pop();
    }
    (numbers, is_release)
}

/// Reads an index: what it offers, and a line for each entry that is left out
/// because something is wrong with it. An error where it is no index at all.
pub fn read_index(text: &str) -> Result<(Vec<IndexedExtension>, Vec<String>), String> {
    #[derive(Deserialize)]
    struct Index {
        extensions: Vec<serde_json::Value>,
    }
    let index: Index = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut offered: Vec<IndexedExtension> = Vec::new();
    let mut problems = Vec::new();
    for (place, entry) in index.extensions.into_iter().enumerate() {
        let id = entry.get("id").and_then(|id| id.as_str()).map_or_else(|| format!("#{}", place + 1), str::to_string);
        let mut extension: IndexedExtension = match serde_json::from_value(entry) {
            Ok(extension) => extension,
            Err(error) => {
                problems.push(format!("{id}: {error}"));
                continue;
            }
        };
        if let Some(problem) = extension.problem() {
            problems.push(format!("{id}: {problem}"));
        } else if offered.iter().any(|other| other.id == id) {
            problems.push(format!("{id}: listed twice"));
        } else {
            if extension.name.is_empty() {
                extension.name = id;
            }
            offered.push(extension);
        }
    }
    Ok((offered, problems))
}

/// Puts `offered` into `root/<its id>`: `unpack` fills an empty folder with
/// what was downloaded, which must hold the very extension the index named.
/// `replaced` is the folder of the version installed so far, which stays as it
/// is unless the new one is in place.
pub fn install_indexed(
    offered: &IndexedExtension,
    root: &Path,
    replaced: Option<&Path>,
    unpack: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<InstalledEntry, ManageError> {
    let io = |error: std::io::Error| ManageError::Io(error.to_string());
    let id = &offered.id;
    if !is_folder_name(id) {
        return Err(ManageError::InvalidId(id.clone()));
    }
    if let Some(replaced) = replaced
        && (replaced.parent() != Some(root) || !replaced.join(MANIFEST_FILE).is_file())
    {
        return Err(ManageError::NotInstalled(replaced.to_path_buf()));
    }
    let target = root.join(id);
    if target.exists() && replaced != Some(target.as_path()) {
        return Err(ManageError::AlreadyInstalled(id.clone()));
    }
    std::fs::create_dir_all(root).map_err(io)?;
    // Names with a leading dot are passed over at startup.
    let (staging, aside) = (Cleared::new(root.join(format!(".{id}.installing"))), root.join(format!(".{id}.replaced")));
    std::fs::create_dir(&staging.0).map_err(io)?;
    unpack(&staging.0).map_err(ManageError::Io)?;
    refuse_links(&staging.0)?;

    let folder = extension_folder(&staging.0).map_err(io)?;
    let extension = InstalledExtension::load(&folder).map_err(|error| ManageError::NotAnExtension(error.message))?;
    let manifest = extension.manifest();
    if manifest.id != *id || manifest.version != offered.version {
        let is_what = format!("the index offers {id} {}, the archive holds {} {}", offered.version, manifest.id, manifest.version);
        return Err(ManageError::NotAnExtension(is_what));
    }
    let info = ExtensionInfo::of(&extension);

    let aside = Cleared::new(aside);
    if let Some(replaced) = replaced {
        std::fs::rename(replaced, &aside.0).map_err(io)?;
    }
    if let Err(error) = std::fs::rename(&folder, &target) {
        if let Some(replaced) = replaced {
            std::fs::rename(&aside.0, replaced).map_err(io)?;
        }
        return Err(io(error));
    }
    Ok(InstalledEntry { dir: target, info: Ok(info) })
}

/// Where the manifest is: `unpacked` itself, or the one folder in it.
fn extension_folder(unpacked: &Path) -> std::io::Result<PathBuf> {
    if unpacked.join(MANIFEST_FILE).is_file() {
        return Ok(unpacked.to_path_buf());
    }
    let entries = std::fs::read_dir(unpacked)?.collect::<std::io::Result<Vec<_>>>()?;
    let holding = entries.into_iter().map(|entry| entry.path()).find(|path| path.join(MANIFEST_FILE).is_file());
    // Without one, loading says what is missing.
    Ok(holding.unwrap_or_else(|| unpacked.to_path_buf()))
}

/// A folder of our own making that is not there before and after.
struct Cleared(PathBuf);

impl Cleared {
    fn new(path: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }
}

impl Drop for Cleared {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
#[path = "index_test.rs"]
mod index_test;
