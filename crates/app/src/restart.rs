//! Restarting the editor, for changes that only apply at startup (switching
//! an extension on or off, installing or removing one).
//!
//! The window closes through the normal path, so the session and settings are
//! saved and every child's `Drop` runs, and `main` starts the same executable
//! again once `eframe::run_native` has returned. Starting it earlier would let
//! the new process read `app.ron` before the old one finished writing it.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Closes the window and has `main` start the editor again afterwards.
pub fn request(ctx: &egui::Context) {
    REQUESTED.store(true, Ordering::SeqCst);
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// The window stays open after all: closed later, it does not start again.
pub fn forget() {
    REQUESTED.store(false, Ordering::SeqCst);
}

/// Called by `main` after the event loop ends. A failure is printed: the
/// window is already gone, so there is nowhere else to say it.
pub fn relaunch_if_requested() {
    if !REQUESTED.load(Ordering::SeqCst) {
        return;
    }
    let started = std::env::current_exe().and_then(|exe| command(exe, std::env::args_os().skip(1).collect()).spawn());
    if let Err(error) = started {
        eprintln!("FoxGarden could not restart itself: {error}");
    }
}

/// The process that starts `exe` again with the same arguments. On Linux,
/// `current_exe` of a binary replaced on disk while it ran (an update copied
/// over it) reads `<path> (deleted)`; the new file is at `<path>`.
fn command(exe: PathBuf, args: Vec<OsString>) -> Command {
    let exe = match exe.to_str().and_then(|path| path.strip_suffix(" (deleted)")) {
        Some(path) => PathBuf::from(path),
        None => exe,
    };
    let mut command = Command::new(exe);
    command.args(args);
    command
}

#[cfg(test)]
#[path = "restart_test.rs"]
mod restart_test;
