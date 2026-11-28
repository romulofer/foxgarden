//! Launching a system terminal at a given directory. Platform-specific by
//! necessity — there's no cross-platform "open a terminal here" API — so
//! this is the one place in the app that branches on `target_os` at all.

use std::path::Path;
use std::process::Command;

/// Terminal binaries to try, in order, on any Unix that isn't macOS (which
/// has its own `Terminal.app`, reached through `open` instead) — there's no
/// single standard terminal emulator across Linux desktop environments, so
/// this tries the most common ones and takes whichever is actually
/// installed. `x-terminal-emulator` first: Debian/Ubuntu (and derivatives)
/// maintain it as an `update-alternatives` symlink to the user's configured
/// default, so it's the best single guess when present. `xterm` last:
/// virtually always available wherever X11 is (a transitive dependency of
/// a lot of tooling), so it's the most reliable final fallback, not the
/// best UX.
#[cfg(all(unix, not(target_os = "macos")))]
const LINUX_TERMINAL_CANDIDATES: &[&str] = &[
    "x-terminal-emulator",
    "gnome-terminal",
    "konsole",
    "xfce4-terminal",
    "alacritty",
    "kitty",
    "terminator",
    "tilix",
    "xterm",
];

/// The command(s) to try, in order, to open a terminal at `dir`. Building
/// this as data instead of spawning directly keeps "which candidates, with
/// which arguments" testable (via `Command::get_program`/`get_args`)
/// without actually launching a window.
fn candidates(dir: &Path) -> Vec<Command> {
    #[cfg(target_os = "windows")]
    {
        // `start` is a `cmd.exe` builtin, not its own executable, so it has
        // to run through `cmd /C`. The empty `""` right after `start` is
        // the window-title argument `start` expects first — without it,
        // `start` would treat `/D` (or a `dir` containing spaces) as the
        // title instead of a flag, per `start`'s own argument rules.
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", "/D"]).arg(dir).arg("cmd");
        vec![command]
    }
    #[cfg(target_os = "macos")]
    {
        // `open -a Terminal <dir>` launches (or focuses) Terminal.app with
        // a new window's working directory set to `dir` — the standard,
        // documented way to do this on macOS, no AppleScript needed.
        let mut command = Command::new("open");
        command.args(["-a", "Terminal"]).arg(dir);
        vec![command]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        LINUX_TERMINAL_CANDIDATES
            .iter()
            .map(|terminal| {
                let mut command = Command::new(terminal);
                // Every terminal emulator here starts its own default
                // shell inheriting *this* process's working directory
                // (none of them reset it themselves), so setting it on the
                // terminal binary itself is enough — no per-terminal
                // "--working-directory"-shaped flag needed, which is good,
                // because those flags aren't even spelled consistently
                // across this list.
                command.current_dir(dir);
                command
            })
            .collect()
    }
}

/// Opens a terminal window with its working directory set to `dir`.
/// Fire-and-forget: doesn't wait for the spawned process (a terminal
/// window is meant to outlive this call; a detached thread reaps it when it
/// exits, which launchers like `gnome-terminal` do at once, so it never
/// lingers as a zombie) and can't confirm a window
/// actually appeared — there's no cross-platform way to check that, only
/// that *something* was successfully spawned. Returns an error only once
/// every candidate has failed to even spawn (wrong binary name, not on
/// `PATH`, ...) — on Windows/macOS that's always exactly one candidate, on
/// other Unix it means none of `LINUX_TERMINAL_CANDIDATES` is installed.
pub fn open(dir: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for mut command in candidates(dir) {
        match command.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.expect("candidates() always returns at least one Command"))
}

#[cfg(test)]
#[path = "terminal_test.rs"]
mod terminal_test;
