//! Moves files into the system's trash. Platform-specific like `open_folder.rs`.
//!
//! What cannot be moved there (another disk without a trash, a network folder)
//! is an error, and stays where it is.

use std::io;
use std::path::Path;

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "trash/freedesktop.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "trash/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "trash/windows.rs"]
mod system;

/// Moves `path`, a file, a folder or a link, to the trash.
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    system::move_to_trash(&std::path::absolute(path)?)
}

/// The first of `name`, `name 2`, ... that `is_free` says yes to.
#[cfg(unix)]
fn free_name(name: &std::ffi::OsStr, is_free: impl Fn(&std::ffi::OsStr) -> bool) -> std::ffi::OsString {
    let numbered = (2..).map(|number| {
        let mut numbered = name.to_os_string();
        numbered.push(format!(" {number}"));
        numbered
    });
    std::iter::once(name.to_os_string()).chain(numbered).find(|name| is_free(name)).expect("the numbers do not end")
}
