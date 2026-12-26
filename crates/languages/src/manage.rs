//! Installing and uninstalling extensions: copying a folder that holds an
//! `extension.toml` into the installed-extensions directory, and removing one
//! from it.
//!
//! Both act on disk only. The running registry was built at startup and
//! grammars live in a process-global store, so either change applies on the
//! next launch, like switching an extension off does.

use std::path::{Path, PathBuf};

use fg_extension::{Extension, ExtensionInfo};

use crate::installed::{InstalledExtension, MANIFEST_FILE};
use crate::InstalledEntry;

/// Why an install or uninstall did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManageError {
    /// The folder's manifest is missing or cannot be loaded; carries why.
    NotAnExtension(String),
    /// The manifest's id cannot name a folder: empty, starting with a dot, or
    /// holding anything but letters, digits, `-`, `_` and `.`.
    InvalidId(String),
    /// An extension with this id is already installed.
    AlreadyInstalled(String),
    /// The folder already sits inside the installed-extensions directory.
    InsideExtensionsDir,
    /// The folder holds a symbolic link, which could reach outside it once
    /// copied; carries the link's path.
    SymbolicLink(PathBuf),
    /// The directory to remove is not an installed extension.
    NotInstalled(PathBuf),
    /// Reading, copying or removing failed.
    Io(String),
}

impl std::fmt::Display for ManageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnExtension(why) => write!(f, "not an extension: {why}"),
            Self::InvalidId(id) => write!(f, "\"{id}\" cannot name an extension folder"),
            Self::AlreadyInstalled(id) => write!(f, "\"{id}\" is already installed"),
            Self::InsideExtensionsDir => write!(f, "the folder is already in the extensions directory"),
            Self::SymbolicLink(path) => write!(f, "{} is a symbolic link", path.display()),
            Self::NotInstalled(path) => write!(f, "{} is not an installed extension", path.display()),
            Self::Io(why) => f.write_str(why),
        }
    }
}

/// Copies the extension in `source` to `root/<its id>`, after checking that it
/// loads. The copy is made under a temporary name and renamed into place, so a
/// copy that fails halfway leaves nothing behind for the next launch to load.
pub fn install_from(source: &Path, root: &Path) -> Result<InstalledEntry, ManageError> {
    let extension = InstalledExtension::load(source).map_err(|error| ManageError::NotAnExtension(error.message))?;
    let id = extension.manifest().id;
    if !is_folder_name(&id) {
        return Err(ManageError::InvalidId(id));
    }
    let io = |error: std::io::Error| ManageError::Io(error.to_string());
    std::fs::create_dir_all(root).map_err(io)?;
    let (source_real, root_real) = (source.canonicalize().map_err(io)?, root.canonicalize().map_err(io)?);
    if source_real.starts_with(&root_real) {
        return Err(ManageError::InsideExtensionsDir);
    }
    let target = root.join(&id);
    if target.exists() {
        return Err(ManageError::AlreadyInstalled(id));
    }
    let staging = root.join(format!(".{id}.installing"));
    let _ = std::fs::remove_dir_all(&staging);
    let copied = copy_tree(source, &staging).and_then(|()| std::fs::rename(&staging, &target).map_err(io));
    if let Err(error) = copied {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok(InstalledEntry { dir: target, info: Ok(ExtensionInfo::of(&extension)) })
}

/// Removes the installed extension in `dir`, which must be a direct child of
/// `root` holding a manifest: never anything else, whatever path it is given.
pub fn uninstall(dir: &Path, root: &Path) -> Result<(), ManageError> {
    let io = |error: std::io::Error| ManageError::Io(error.to_string());
    let not_installed = || ManageError::NotInstalled(dir.to_path_buf());
    let (Ok(dir_real), Ok(root_real)) = (dir.canonicalize(), root.canonicalize()) else {
        return Err(not_installed());
    };
    if dir_real.parent() != Some(root_real.as_path()) || !dir_real.join(MANIFEST_FILE).is_file() {
        return Err(not_installed());
    }
    std::fs::remove_dir_all(&dir_real).map_err(io)
}

pub(crate) fn is_folder_name(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// An error where the folder `dir` holds a symbolic link, however deep.
pub(crate) fn refuse_links(dir: &Path) -> Result<(), ManageError> {
    let io = |error: std::io::Error| ManageError::Io(error.to_string());
    let mut left = vec![dir.to_path_buf()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).map_err(io)? {
            let entry = entry.map_err(io)?;
            let kind = entry.file_type().map_err(io)?;
            if kind.is_symlink() {
                return Err(ManageError::SymbolicLink(entry.path()));
            }
            left.extend(kind.is_dir().then(|| entry.path()));
        }
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), ManageError> {
    let io = |error: std::io::Error| ManageError::Io(error.to_string());
    std::fs::create_dir(to).map_err(io)?;
    for entry in std::fs::read_dir(from).map_err(io)? {
        let entry = entry.map_err(io)?;
        let kind = entry.file_type().map_err(io)?;
        let destination = to.join(entry.file_name());
        if kind.is_symlink() {
            return Err(ManageError::SymbolicLink(entry.path()));
        } else if kind.is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else {
            std::fs::copy(entry.path(), destination).map_err(io)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "manage_test.rs"]
mod manage_test;
