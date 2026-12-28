//! The copies of a downloaded program in one of the cache folders: telling its
//! versions apart from the other programs there, putting a new one in place and
//! deleting them.

use std::path::{Path, PathBuf};

/// Whether `name` is `family` in some version. A version begins with a digit,
/// which tells `lua-1.0` from a `lua-extras-1.0`.
pub fn is_version_of(name: &str, family: &str) -> bool {
    name.strip_prefix(family)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()))
}

/// `pmd-bin` of `pmd-bin-7.26.0`; `None` for a name without a version.
pub fn family(name: &str) -> Option<&str> {
    let version = name
        .match_indices('-')
        .find(|&(dash, _)| name[dash + 1..].starts_with(|c: char| c.is_ascii_digit()))?;
    Some(&name[..version.0])
}

/// The folders (or, with `folders` false, the files) in `dir` whose name
/// `belongs`. A link is neither.
pub fn entries(dir: &Path, folders: bool, belongs: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| if folders { kind.is_dir() } else { kind.is_file() }))
        .filter(|entry| entry.file_name().to_str().is_some_and(&belongs))
        .map(|entry| entry.path())
        .collect()
}

/// Deletes each file or folder of `paths`, up to the first that will not go.
pub fn delete_all(paths: &[PathBuf]) -> Result<(), String> {
    paths.iter().try_for_each(|path| {
        let deleted = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        deleted.map_err(|e| format!("{}: {e}", path.display()))
    })
}

/// A folder in `dir` for one install to unpack into, empty. It goes with the
/// value, so a failed install leaves nothing behind.
pub struct Staging {
    pub path: PathBuf,
}

impl Staging {
    pub fn new(dir: &Path, id: &str) -> Result<Self, String> {
        let path = dir.join(format!(".installing-{id}"));
        if path.exists() {
            delete_all(std::slice::from_ref(&path))?;
        }
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }

    /// Moves `name` out of here into `dir`, called `new_name` there, in the place
    /// of what is.
    pub fn place(&self, name: &str, dir: &Path, new_name: &str) -> Result<PathBuf, String> {
        let destination = dir.join(new_name);
        let failed = |e: std::io::Error| format!("{}: {e}", destination.display());
        // Aside, not away: it goes back where the new one does not get in. It is
        // deleted with this folder.
        let old = self.path.join(".replaced");
        let has_old = destination.exists();
        if has_old {
            std::fs::rename(&destination, &old).map_err(failed)?;
        }
        if let Err(error) = std::fs::rename(self.path.join(name), &destination) {
            if has_old {
                let _ = std::fs::rename(&old, &destination);
            }
            return Err(failed(error));
        }
        Ok(destination)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
#[path = "installed_copies_test.rs"]
mod installed_copies_test;
