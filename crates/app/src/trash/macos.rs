//! The trash of macOS: a folder of the user's.

use std::io;
use std::path::Path;

pub(super) fn move_to_trash(path: &Path) -> io::Result<()> {
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let trash = directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().join(".Trash"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
    let name = super::free_name(name, |name| trash.join(name).symlink_metadata().is_err());
    std::fs::rename(path, trash.join(name))
}
