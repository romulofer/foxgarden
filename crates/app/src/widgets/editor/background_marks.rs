//! Looks at a file on a thread once it was left alone for a moment, for the marks
//! that are too much work for a frame.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use fg_core::{Diagnostic, OfferedFix};

/// How long a file is left alone before it is looked at.
const PAUSE: Duration = Duration::from_millis(600);

/// The buffer's revision, where what else counts is in memory, and whether that is
/// all there is.
pub(super) type Stamp = (u64, usize, usize, bool);

#[derive(Debug, Default)]
pub(super) struct Found {
    pub marks: Vec<Diagnostic>,
    pub fixes: Vec<OfferedFix>,
}

struct Looked {
    stamp: Stamp,
    /// When the file last had another one.
    since: Instant,
    looking: Option<Receiver<Found>>,
    is_done: bool,
}

/// By the file's path: two may be on screen.
#[derive(Default)]
pub(super) struct BackgroundMarks {
    files: HashMap<PathBuf, Looked>,
}

impl BackgroundMarks {
    /// Called for a file on screen, once a frame. `prepare` gives what the thread
    /// does, and is called only for a `stamp` not looked at yet. What that found
    /// is given once.
    pub fn update<L>(&mut self, ctx: &egui::Context, path: &Path, stamp: Stamp, prepare: impl FnOnce() -> L) -> Option<Found>
    where
        L: FnOnce() -> Found + Send + 'static,
    {
        if self.files.get(path).is_none_or(|looked| looked.stamp != stamp) {
            self.files.insert(path.to_path_buf(), Looked { stamp, since: Instant::now(), looking: None, is_done: false });
        }
        let looked = self.files.get_mut(path).filter(|looked| !looked.is_done)?;
        let Some(looking) = &looked.looking else {
            let left = PAUSE.saturating_sub(looked.since.elapsed());
            if left > Duration::ZERO {
                ctx.request_repaint_after(left);
                return None;
            }
            let (tx, rx) = channel();
            let (look, ctx) = (prepare(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(look());
                ctx.request_repaint();
            });
            looked.looking = Some(rx);
            return None;
        };
        let found = match looking.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Found::default(),
        };
        (looked.looking, looked.is_done) = (None, true);
        Some(found)
    }

    pub fn forget(&mut self, path: &Path) {
        if !self.files.is_empty() {
            self.files.remove(path);
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    #[cfg(test)]
    pub fn is_done(&self, path: &Path) -> bool {
        self.files.get(path).is_some_and(|looked| looked.is_done)
    }
}
