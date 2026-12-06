//! Showing a folder in the system's file manager. Platform-specific like
//! `terminal.rs`: each OS has its own opener.

use std::path::Path;
use std::process::Command;

/// Opens `dir` in the file manager. The opener is waited for on its own
/// thread, so it is reaped without holding up the frame that asked.
pub fn open(dir: &Path) -> std::io::Result<()> {
    let mut child = command(dir).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn command(dir: &Path) -> Command {
    let opener = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(opener);
    command.arg(dir);
    command
}

#[cfg(test)]
#[path = "open_folder_test.rs"]
mod open_folder_test;
