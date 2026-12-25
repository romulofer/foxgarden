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
//! A child's own children matter too: `mvn spring-boot:run` forks the
//! application's `java`, `npm run dev` a shell and then `vite`. Killing only
//! the direct child left those running, holding their port. So each tied
//! child starts a process tree that `TiedChild::kill_tree` ends as a whole:
//! on Unix the child leads its own process group, on Windows it is put in a
//! Job Object of its own. The job is created with `KILL_ON_JOB_CLOSE`, so on
//! Windows the whole tree also dies when FoxGarden does, however it goes. On
//! Unix `reaper` does that: a shell that waits for FoxGarden's end and then
//! kills the groups still there. It is all there is on macOS, which has no
//! `PR_SET_PDEATHSIG`; on Linux it ends what the children started.
//!
//! Terminal shells need none of this: each leads its own session on a pty
//! whose master only FoxGarden holds, so the kernel hangs it up when that
//! closes.

#[cfg(unix)]
mod reaper;

use std::io;
use std::ops::{Deref, DerefMut};
use std::process::{Child, Command, ExitStatus};

/// A child started by `spawn_tied`. It is used as a `Child`; `kill_tree`
/// ends the processes it started as well.
#[derive(Debug)]
pub struct TiedChild {
    child: Child,
    /// Whether `reaper` has the child's group on its list.
    #[cfg(unix)]
    is_listed: bool,
    /// The job holding the child's tree; `None` if the child could not be
    /// put in one, so only the child itself is killed.
    #[cfg(windows)]
    job: Option<windows::Job>,
}

impl TiedChild {
    /// As `Child::try_wait`. It takes the place of the one `Deref` leads to, to
    /// take a group that is gone off the reaper's list: once the child is
    /// waited for, its id may be another group's.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.unlist_if_gone();
        }
        Ok(status)
    }

    /// As `Child::wait`, for the reason `try_wait` is here.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = self.child.wait()?;
        self.unlist_if_gone();
        Ok(status)
    }

    #[cfg(unix)]
    fn unlist_if_gone(&mut self) {
        // SAFETY: signal 0 sends nothing, it only asks whether the group is there.
        if self.is_listed && unsafe { libc::kill(-(self.child.id() as libc::pid_t), 0) } != 0 {
            self.unlist();
        }
    }

    #[cfg(not(unix))]
    fn unlist_if_gone(&mut self) {}

    #[cfg(unix)]
    fn unlist(&mut self) {
        if std::mem::take(&mut self.is_listed) {
            reaper::forget(self.child.id());
        }
    }

    /// Kills the child and every process it started that is still in its
    /// tree (Unix: its process group; Windows: its job). A child that already
    /// exited is not an error: its tree may outlive it, and is still ended.
    pub fn kill_tree(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            // The group's id is the child's pid. That pid is not given to
            // another process while any member of the group is alive, so
            // this never reaches an unrelated process unless the whole group
            // is gone and the pid has been reused for a new group leader.
            let group = self.child.id() as libc::pid_t;
            // SAFETY: a plain syscall; a group that no longer exists gives
            // ESRCH, which is ignored.
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.terminate();
        }
        self.child.kill()
    }
}

#[cfg(unix)]
impl Drop for TiedChild {
    fn drop(&mut self) {
        self.unlist();
    }
}

impl Deref for TiedChild {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for TiedChild {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

/// Spawns `command` so that the child and what it starts are killed when
/// FoxGarden exits for any reason, and so that `TiedChild::kill_tree` ends them.
pub fn spawn_tied(mut command: Command) -> io::Result<TiedChild> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(target_os = "linux")]
    let child = linux::spawn(command)?;
    #[cfg(not(target_os = "linux"))]
    let child = command.spawn()?;

    #[cfg(windows)]
    {
        let job = windows::Job::holding(&child);
        Ok(TiedChild { child, job })
    }
    #[cfg(unix)]
    {
        reaper::list(child.id());
        Ok(TiedChild { child, is_listed: true })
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

#[cfg(windows)]
mod windows {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject,
    };

    /// An unnamed Job Object that kills its processes when its last handle
    /// closes: when this is dropped, or when FoxGarden exits.
    #[derive(Debug)]
    pub struct Job(HANDLE);

    // SAFETY: a job handle is a kernel object handle, usable from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        /// A job holding `child`, whose own children then join it as they
        /// start. A child that starts one before this assigns it leaves that
        /// one out; FoxGarden's children do not start any that early. `None`
        /// when the system refuses the job (the child then runs untied).
        pub fn holding(child: &Child) -> Option<Self> {
            // SAFETY: plain Win32 calls on a handle owned by `job` and the
            // child's process handle, which `child` keeps open.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let job = Job(handle);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if set == 0 || AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) == 0 {
                    return None;
                }
                Some(job)
            }
        }

        pub fn terminate(&self) {
            // SAFETY: `self.0` is a live job handle.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a live job handle, closed once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
#[path = "tied_child_test.rs"]
mod tied_child_test;
