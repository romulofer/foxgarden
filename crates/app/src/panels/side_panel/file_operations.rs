//! Creates, copies, pastes and deletes files and folders.

use std::path::{Component, Path, PathBuf};

use super::ClipboardOp;

/// True if `input`, parsed as a path, contains a component that could walk
/// the joined result outside its intended base directory — `..`, a root
/// (`/foo`), or (Windows) a drive prefix (`C:\foo`). A bare `Component::
/// Normal` segment (including several joined by `/`, e.g. "controllers/
/// UserController.java") is always safe; `.` is left alone too since it
/// resolves to the same directory it's already in.
pub(super) fn has_unsafe_path_component(input: &str) -> bool {
    Path::new(input)
        .components()
        .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
}

/// Creates `path` with `content`, creating any missing parent directories
/// first. Lets "New File" accept a nested relative name like
/// "controllers/UserController.java" and have it just work, rather than
/// failing because "controllers/" doesn't exist yet — `fs::write` alone
/// only ever creates the final file, never its parent directories.
pub(super) fn create_file_with_parents(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)
}

/// In tests nothing goes to the trash of whoever runs them: what is there is
/// deleted, and a name with `untrashable` in it stands for what the trash does
/// not take.
pub(super) fn move_to_trash(path: &Path) -> std::io::Result<()> {
    if !cfg!(test) {
        return crate::trash::move_to_trash(path);
    }
    match path.to_string_lossy().contains("untrashable") {
        true => Err(std::io::Error::other("no trash")),
        false => delete_path(path),
    }
}

/// Deletes `path` — a whole subtree via `remove_dir_all` if it's a
/// directory, otherwise a single `remove_file` — so the delete
/// confirmation dialog can treat file and directory nodes the same way.
pub(super) fn delete_path(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Whether pasting `source` into `target_dir` would paste it into itself or
/// one of its own descendants — copying/moving a directory into its own
/// subtree either can't mean anything sensible (pasting onto itself) or
/// would have `copy_recursive` walk into the very directory it's still
/// writing to (a descendant target), so both are rejected up front rather
/// than attempted. Compared after resolving symlinks, so a target reached
/// through a link into `source` is caught too; `source` itself is resolved
/// only up to its parent, since a link is pasted as a link.
pub(super) fn is_invalid_paste_target(source: &Path, target_dir: &Path) -> bool {
    let source = match (source.parent().and_then(|p| p.canonicalize().ok()), source.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => source.to_path_buf(),
    };
    let target_dir = target_dir.canonicalize().unwrap_or_else(|_| target_dir.to_path_buf());
    target_dir == source || target_dir.starts_with(&source)
}

/// Copies `source` to `dest`, recursing into every entry if `source` is a
/// directory — `std::fs::copy` alone only ever copies a single file. A
/// symlink is recreated as a link, never followed: following one that points
/// at an ancestor would recurse until the path got too long.
pub(super) fn copy_recursive(source: &Path, dest: &Path) -> std::io::Result<()> {
    let metadata = std::fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        copy_symlink(source, dest)
    } else if metadata.is_dir() {
        std::fs::create_dir_all(dest)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dest.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(source, dest).map(|_| ())
    }
}

#[cfg(unix)]
fn copy_symlink(source: &Path, dest: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(source)?, dest)
}

#[cfg(windows)]
fn copy_symlink(source: &Path, dest: &Path) -> std::io::Result<()> {
    let link_target = std::fs::read_link(source)?;
    if source.is_dir() {
        std::os::windows::fs::symlink_dir(link_target, dest)
    } else {
        std::os::windows::fs::symlink_file(link_target, dest)
    }
}

/// Pastes `source` into `target_dir`, returning the resulting path.
/// `ClipboardOp::Copy` always copies (recursively, for a directory);
/// `ClipboardOp::Cut` prefers a same-filesystem `std::fs::rename` (fast,
/// atomic) and falls back to copy-then-delete-original on any failure —
/// cross-device is the expected reason `rename` alone can't do it, but
/// `std::io::ErrorKind` doesn't reliably distinguish that across platforms,
/// so this just attempts `rename` first rather than pre-detecting it.
pub(super) fn paste_into(source: &Path, target_dir: &Path, op: ClipboardOp) -> std::io::Result<PathBuf> {
    let name = source
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "source has no file name"))?;
    let dest = target_dir.join(name);

    // Not `exists`, which says no to a link that leads nowhere.
    if dest.symlink_metadata().is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", dest.display()),
        ));
    }

    match op {
        ClipboardOp::Copy => copy_recursive(source, &dest)?,
        ClipboardOp::Cut => {
            if std::fs::rename(source, &dest).is_err() {
                copy_recursive(source, &dest)?;
                delete_path(source)?;
            }
        }
    }
    Ok(dest)
}
