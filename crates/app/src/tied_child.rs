//! Child processes that die with FoxGarden (`TECHNICAL_DEBT.md` #29).
//!
//! Every long-lived child (a language server, a build or run) is killed by a
//! `Drop`, and `quit_signal` makes SIGTERM/SIGINT/SIGHUP run those `Drop`s.
//! SIGKILL, a crash or a panic abort runs none, so those children used to be
//! orphaned: a kotlin-language-server left holding gigabytes. On Linux,
//! `spawn_tied` sets `PR_SET_PDEATHSIG` in the child, so the kernel kills it
//! when FoxGarden goes, however it goes.
//!
//! That signal fires when the *thread* that forked the child exits, not the
//! process, and servers are started from short-lived threads. So every tied
//! child is forked by one spawner thread that lives as long as the process.
//!
//! Terminal shells need none of this: each leads its own session on a pty
//! whose master only FoxGarden holds, so the kernel hangs it up when that
//! closes. Other platforms spawn plainly for now (a Windows Job Object with
//! `KILL_ON_JOB_CLOSE` is the equivalent there).

use std::io;
use std::process::{Child, Command};

/// Spawns `command` so that, on Linux, the child is killed when FoxGarden
/// exits for any reason. Elsewhere it is a plain `Command::spawn`.
pub fn spawn_tied(command: Command) -> io::Result<Child> {
    #[cfg(target_os = "linux")]
    {
        linux::spawn(command)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut command = command;
        command.spawn()
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::OnceLock;
    use std::sync::mpsc::{self, Sender};

    type Request = (Command, Sender<io::Result<Child>>);

    /// The spawner thread's inbox. The sender lives in this static forever,
    /// so the thread's loop never ends while the process runs; `None` if the
    /// thread could not be started.
    static SPAWNER: OnceLock<Option<Sender<Request>>> = OnceLock::new();

    pub fn spawn(mut command: Command) -> io::Result<Child> {
        let parent = std::process::id();
        // SAFETY: the hook runs between fork and exec, so it may only make
        // async-signal-safe calls: two raw syscalls, and errors built from
        // an errno, which allocate nothing.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong, 0, 0, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                // FoxGarden died before the signal was armed: it never will
                // fire, so do not start at all.
                if libc::getppid() as u32 != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }

        let Some(spawner) = SPAWNER.get_or_init(start_spawner) else {
            // Tied to whichever thread this is, which is still better than
            // not starting the child at all.
            return command.spawn();
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        spawner
            .send((command, reply_tx))
            .map_err(|_| io::Error::other("the child spawner thread is gone"))?;
        reply_rx
            .recv()
            .map_err(|_| io::Error::other("the child spawner thread is gone"))?
    }

    fn start_spawner() -> Option<Sender<Request>> {
        let (tx, rx) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("child-spawner".into())
            .spawn(move || {
                for (mut command, reply) in rx {
                    let _ = reply.send(command.spawn());
                }
            })
            .ok()?;
        Some(tx)
    }
}

#[cfg(test)]
#[path = "tied_child_test.rs"]
mod tied_child_test;
