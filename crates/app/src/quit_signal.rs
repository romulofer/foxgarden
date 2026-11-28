//! Quitting cleanly on SIGTERM, SIGINT or SIGHUP (`TECHNICAL_DEBT.md` #29).
//!
//! Left at their default action, those signals end the process without
//! running a single destructor, so every language server, debug adapter and
//! terminal shell it started is orphaned. Caught here, the first one asks the
//! window to close the same way File > Exit does: `save`, `on_exit` and the
//! `Drop`s of `LspSession`/`PtySession` all run. A second one exits at once,
//! the way out if the UI thread is stuck.
//!
//! Installed from `main` only, so test processes keep the default Ctrl+C.
//! Windows has no such signals; there it never fires.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether a termination signal has arrived. The default one never fires.
#[derive(Default)]
pub struct QuitSignal {
    requested: Arc<AtomicBool>,
}

impl QuitSignal {
    /// Listens for the termination signals, waking `ctx` when one arrives
    /// (the UI may be idle with no repaint pending). Failing to install is
    /// not fatal: the editor then behaves as it did without this.
    pub fn install(ctx: egui::Context) -> Self {
        #[cfg(unix)]
        {
            use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
            match Self::listen(&[SIGTERM, SIGINT, SIGHUP], move || ctx.request_repaint()) {
                Ok(signal) => signal,
                Err(err) => {
                    eprintln!("foxgarden: termination signals not caught: {err}");
                    Self::default()
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = ctx;
            Self::default()
        }
    }

    #[cfg(unix)]
    fn listen(signals: &[i32], wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let mut signals = signal_hook::iterator::Signals::new(signals)?;
        let requested = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&requested);
        std::thread::Builder::new().name("quit-signal".into()).spawn(move || {
            for signal in signals.forever() {
                if flag.swap(true, Ordering::SeqCst) {
                    std::process::exit(128 + signal);
                }
                wake();
            }
        })?;
        Ok(Self { requested })
    }

    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
#[path = "quit_signal_test.rs"]
mod quit_signal_test;
