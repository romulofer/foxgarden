//! The trash of Linux's desktops, by the specification of freedesktop.org: the
//! file goes to `files/`, and a note of where it was to `info/`.

use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use super::free_name;

pub(super) fn move_to_trash(path: &Path) -> io::Result<()> {
    let home = directories::BaseDirs::new()
        .map(|dirs| dirs.data_dir().join("Trash"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
    match move_into(&home, path, path) {
        // A file does not move to another disk: each has a trash of its own.
        Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
            let top = top_of_disk(path)?;
            // SAFETY: `getuid` takes nothing and cannot fail.
            let user = unsafe { libc::getuid() };
            move_into(&top.join(format!(".Trash-{user}")), path, path.strip_prefix(&top).unwrap_or(path))
        }
        result => result,
    }
}

/// The folder the disk with `path` is mounted at.
fn top_of_disk(path: &Path) -> io::Result<PathBuf> {
    let disk = path.symlink_metadata()?.dev();
    let on_it = path.ancestors().skip(1).take_while(|dir| dir.metadata().is_ok_and(|found| found.dev() == disk));
    on_it.last().map(Path::to_path_buf).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no folder of that disk"))
}

/// Moves `path` into `trash`; `noted` is what the note says of where it was.
fn move_into(trash: &Path, path: &Path, noted: &Path) -> io::Result<()> {
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let (files, infos) = (trash.join("files"), trash.join("info"));
    for dir in [&files, &infos] {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let note_of = |name: &OsStr| {
        let mut note = name.to_os_string();
        note.push(".trashinfo");
        infos.join(note)
    };
    let (note, target) = loop {
        let name: OsString = free_name(name, |name| {
            files.join(name).symlink_metadata().is_err() && note_of(name).symlink_metadata().is_err()
        });
        // The note claims the name: another program may be after the same one.
        match OpenOptions::new().write(true).create_new(true).open(note_of(&name)) {
            Ok(mut note) => {
                write!(note, "[Trash Info]\nPath={}\nDeletionDate={}\n", escaped(noted), now())?;
                break (note_of(&name), files.join(&name));
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    };
    std::fs::rename(path, target).inspect_err(|_| {
        let _ = std::fs::remove_file(&note);
    })
}

/// As in a URL, slashes left as they are.
fn escaped(path: &Path) -> String {
    let mut escaped = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("%{byte:02X}"));
        }
    }
    escaped
}

/// `2025-01-31T09:05:00`, by the clock on the wall.
fn now() -> String {
    // SAFETY: `time` and `localtime_r` write only to what they are given, and
    // `tm` is valid when zeroed.
    let now = unsafe {
        let seconds = libc::time(std::ptr::null_mut());
        let mut now: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut now);
        now
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        now.tm_year + 1900,
        now.tm_mon + 1,
        now.tm_mday,
        now.tm_hour,
        now.tm_min,
        now.tm_sec
    )
}

#[cfg(test)]
#[path = "freedesktop_test.rs"]
mod freedesktop_test;
