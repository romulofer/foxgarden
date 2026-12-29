//! One terminal panel session's real pty child process (`PLAN.md`'s
//! terminal-panel track, Phases 6-7 and 9) — kept index-aligned with `state.
//! terminal_tabs` on `FoxGardenApp`, the same "index-aligned side vec,
//! not on `EditorState`" shape `parsers` already uses for `open_tabs`.
//! Lives in `crates/app`, not `fg-core`: `crates/core` is unit-testable
//! headless with no process/thread dependency at all (`AGENTS.md`), which
//! a live child process and its background reader thread can't be. The
//! `vt100::Parser` this session feeds is pure data with
//! no I/O of its own, but lives here rather than on `fg-core`'s
//! `TerminalTab` anyway — every other piece of this session's runtime state
//! already sits in this app-side, index-aligned-with-`terminal_tabs` type
//! (the same "index-aligned side vec, not on `EditorState`" shape `parsers`
//! already uses for `open_tabs`), and splitting the parser onto `TerminalTab`
//! while the child/writer/thread stay here would mean two different places
//! own one session's state for no real benefit.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

/// The pty's (and `vt100::Parser`'s) starting size, matching a common
/// terminal-emulator default — immediately superseded by `terminal_widget::
/// show`'s own first-frame `resize` call to whatever the panel's actual
/// rect computes to, so this only matters for the
/// otherwise-blank instant between `spawn` returning and that first frame.
const DEFAULT_ROWS: u16 = 24;
const DEFAULT_COLS: u16 = 80;

/// How many scrolled-off lines `vt100::Parser` keeps beyond the visible
/// screen. This phase's widget only ever reads the *visible* `Screen`
/// (no scrollback UI yet), but the parser needs a nonzero
/// value up front since it can't be changed except via `set_scrollback`.
const SCROLLBACK_LINES: usize = 1000;

/// The command used to spawn the user's default shell:
/// `$SHELL` on Unix (falling back to `/bin/sh` if unset), `%COMSPEC%` on
/// Windows (falling back to `cmd.exe`). `crates/app/src/terminal.rs`'s own
/// external-terminal spawn never picks a shell itself — every candidate
/// there is a terminal *emulator* that starts its own default shell — so
/// there's no existing fallback to match; this is the first place in the
/// app that has to choose a shell directly.
fn shell_command() -> CommandBuilder {
    shell_command_of(std::env::var(if cfg!(windows) { "COMSPEC" } else { "SHELL" }).ok())
}

fn shell_command_of(shell: Option<String>) -> CommandBuilder {
    let fallback = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
    let mut command = CommandBuilder::new(shell.as_deref().unwrap_or(fallback));
    // The shell inherits this process's own environment, and a GUI app
    // started from a desktop launcher (rather than from a terminal) has no
    // `TERM` at all — which every curses/termcap consumer treats as "this
    // isn't a terminal": `tput: No value for $TERM and no -T specified`,
    // prompts printing their own escape codes as literal text, `vim`/`htop`
    // refusing to start. Observed directly in this panel with a real zsh.
    //
    // `xterm-256color` because that is what this panel actually emulates:
    // the output is parsed by `vt100`, whose supported sequence set is the
    // xterm one, and its cell attributes carry 256-colour indices.
    // `COLORTERM` alongside it is the de-facto way programs detect 24-bit
    // colour support, which `vt100` also parses.
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command
}

/// What the shell printed, as the cells of a screen (`PLAN.md` Phase 7). The
/// thread that reads the output parses it too: a program that prints without
/// end then costs no frame its time, and a session nobody looks at does not
/// pile its output up.
struct Output {
    parser: Mutex<vt100::Parser>,
    /// The UI waits for `parser`: the thread lets it go first, which a `Mutex`
    /// taken again at once would not.
    is_wanted: AtomicBool,
    /// A frame was asked for and has not come yet, so none is asked for again.
    /// None comes for a session that is not shown.
    is_frame_asked: AtomicBool,
}

impl Output {
    fn new() -> Self {
        Self {
            parser: Mutex::new(vt100::Parser::new(DEFAULT_ROWS, DEFAULT_COLS, SCROLLBACK_LINES)),
            is_wanted: AtomicBool::new(false),
            is_frame_asked: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, vt100::Parser> {
        self.parser.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn take_in(&self, chunk: &[u8], ask_frame: impl FnOnce()) {
        while self.is_wanted.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        self.lock().process(chunk);
        if !self.is_frame_asked.swap(true, Ordering::AcqRel) {
            ask_frame();
        }
    }

    /// For the frame being painted.
    fn show(&self) -> MutexGuard<'_, vt100::Parser> {
        self.is_frame_asked.store(false, Ordering::Release);
        self.is_wanted.store(true, Ordering::Release);
        let parser = self.lock();
        self.is_wanted.store(false, Ordering::Release);
        parser
    }
}

/// A running shell session: the child process, its pty, and the threads that
/// read what it prints and write what is typed.
pub struct PtySession {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    /// Kept only for `resize` — the reader/writer
    /// halves below are independent handles cloned/taken from it up front,
    /// so this field's sole remaining job is `MasterPty::resize`'s own
    /// `&self` call telling the kernel (and thus the child) the window
    /// changed size.
    master: Box<dyn portable_pty::MasterPty + Send>,
    /// To the thread that writes to the shell. A program that does not read
    /// what is typed fills the pty, and a write then waits for it.
    input: Sender<Vec<u8>>,
    output: Arc<Output>,
}

impl PtySession {
    /// Spawns the default shell in a real pty, `cwd` if given (the open
    /// project's root, when there is one). The background reader thread
    /// calls `request_repaint` on `ctx` whenever new output arrives, since
    /// unlike the user's own typing, a long-running command's output has no
    /// other event to trigger a repaint on.
    pub fn spawn(cwd: Option<&Path>, ctx: egui::Context) -> std::io::Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: DEFAULT_ROWS,
                cols: DEFAULT_COLS,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(std::io::Error::other)?;

        let mut cmd = shell_command();
        if let Some(cwd) = cwd {
            cmd.cwd(cwd);
        }
        let mut child = pair.slave.spawn_command(cmd).map_err(std::io::Error::other)?;
        // The slave end is only needed to spawn the child.
        drop(pair.slave);

        // The shell is already running: failing to get its pipes must not
        // leave it orphaned.
        let pipes = pair
            .master
            .try_clone_reader()
            .and_then(|reader| pair.master.take_writer().map(|writer| (reader, writer)));
        let (mut reader, mut writer) = match pipes {
            Ok(pipes) => pipes,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::other(err));
            }
        };

        let output = Arc::new(Output::new());
        let read = Arc::downgrade(&output);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            // Until the shell has ended or the session is closed.
            while let Ok(count @ 1..) = reader.read(&mut chunk) {
                let Some(output) = read.upgrade() else { return };
                output.take_in(&chunk[..count], || ctx.request_repaint());
            }
            // The panel is to say that it is over.
            ctx.request_repaint();
        });
        let (input, typed) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for bytes in typed {
                if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
                    return;
                }
            }
        });

        Ok(Self {
            child,
            master: pair.master,
            input,
            output,
        })
    }

    /// Tells the kernel (and thus the shell, via `SIGWINCH`) and the
    /// `vt100::Parser` that the session is now `rows`x`cols` — called whenever `terminal_widget::show`'s
    /// own per-frame size computation disagrees with the parser's current
    /// size. A no-op if they already match (the caller checks first, but
    /// this only ever runs on an actual change regardless). The pty
    /// `resize` and the parser `set_size` can't drift relative to each
    /// other — the shell needs to see the same size actually being
    /// rendered — so both always happen together, never one without the
    /// other.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        self.output.show().set_size(rows, cols);
    }

    /// What the shell printed, for the frame being painted. The thread that
    /// reads its output waits while this is held.
    pub fn screen(&self) -> MutexGuard<'_, vt100::Parser> {
        self.output.show()
    }

    /// Sends `bytes` to the shell: what was typed, already as the bytes a
    /// terminal sends (`widgets::terminal_input`). Never waits for it.
    pub fn write(&self, bytes: &[u8]) {
        let _ = self.input.send(bytes.to_vec());
    }

    /// Sends `text` as pasted: marked so, where the program has asked for that
    /// (a shell then waits for Enter instead of running each line).
    pub fn paste(&self, text: &str) {
        let is_marked = self.screen().screen().bracketed_paste();
        self.write(&pasted(text, is_marked));
    }

    /// Whether the shell waits for something it started: that has the terminal
    /// then. Not known on Windows, whose consoles do not tell.
    pub fn is_running_a_program(&self) -> bool {
        #[cfg(unix)]
        {
            let shell = self.child.process_id().and_then(|id| i32::try_from(id).ok());
            self.master.process_group_leader().zip(shell).is_some_and(|(in_front, shell)| in_front != shell)
        }
        #[cfg(not(unix))]
        false
    }

    /// How the shell ended, once it has.
    pub fn ended(&mut self) -> Option<portable_pty::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }
}

/// The bytes a terminal sends for `text` pasted. A line ends as Enter ends it,
/// and the text cannot say itself that the paste is over.
fn pasted(text: &str, is_marked: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if !is_marked {
        return text.into_bytes();
    }
    let mut text = text;
    while text.contains("\x1b[201~") {
        text = text.replace("\x1b[201~", "");
    }
    format!("\x1b[200~{text}\x1b[201~").into_bytes()
}

impl Drop for PtySession {
    /// Closing a session kills its real child process — no "still running,
    /// are you sure" confirmation (a terminal has no
    /// "unsaved" concept the way a dirty file tab does). `wait()` reaps it,
    /// or it stays a zombie until the app exits.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
#[path = "pty_session_test.rs"]
mod pty_session_test;
