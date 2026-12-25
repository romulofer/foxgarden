//! Files changed on the disk under open tabs: they are read on a thread, and
//! what they say is taken in by a later frame.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::EditorState;
use ropey::Rope;
use syntax::IncrementalParser;

use crate::app::files::reload_tab_from_disk;
use crate::file_watch::{self, ReconcileOutcome};
use crate::panels::git_diff::DiffState;

/// What the watcher told of since the last frame.
#[derive(Default)]
pub(super) struct FileEvents {
    /// A file or folder appeared or went away.
    pub(super) tree_changed: bool,
    /// Every file reported, open in a tab or not.
    pub(super) changed: file_watch::ChangedFiles,
}

/// What a file held; `None` for one that is gone or cannot be read.
type Read = (PathBuf, Option<String>);

/// The changed files that matter here: those open in a tab, and those whose
/// breakpoints are kept while they are closed. One thread at a time reads them,
/// so that what it brings is never older than what is already known.
#[derive(Default)]
pub(super) struct DiskChanges {
    /// Changed, and not being read yet.
    waiting: HashSet<PathBuf>,
    reading: Option<Receiver<Vec<Read>>>,
    /// What the tabs of the files being read had saved when that began.
    saved: BTreeMap<PathBuf, Rope>,
}

impl DiskChanges {
    /// Drains every filesystem event `rx` has queued since the last frame, and
    /// notes which of the files have to be read. Never blocks: a frame with no
    /// event costs one empty channel check.
    pub(super) fn observe(&mut self, rx: &Receiver<notify::Result<notify::Event>>, state: &EditorState) -> FileEvents {
        let mut events = FileEvents::default();
        while let Ok(event_result) = rx.try_recv() {
            let Ok(event) = event_result else { continue };
            if !matches!(
                event.kind,
                notify::EventKind::Modify(_) | notify::EventKind::Create(_) | notify::EventKind::Remove(_)
            ) {
                continue;
            }
            // A create or delete changes the *shape* of the tree, so the side
            // panel needs rebuilding — including for paths with no open tab,
            // which is the common case (a file appearing in a folder nobody
            // has opened yet). A plain content modification never does.
            if matches!(event.kind, notify::EventKind::Create(_) | notify::EventKind::Remove(_)) {
                events.tree_changed = true;
            }
            let created = matches!(event.kind, notify::EventKind::Create(_));
            for path in event.paths {
                *events.changed.entry(path).or_default() |= created;
            }
        }
        let matters = |path: &&PathBuf| state.find_tab(path).is_some() || state.closed_breakpoints.contains_key(*path);
        self.waiting.extend(events.changed.keys().filter(matters).cloned());
        events
    }

    /// The files whose change is known of and not yet taken in: nothing may be
    /// written over them without the user asking for it.
    pub(super) fn unread(&self) -> impl Iterator<Item = &PathBuf> {
        self.waiting.iter().chain(self.saved.keys())
    }

    /// Takes in what was read, reconciling each open tab with it
    /// (`file_watch::reconcile`), and has the files that changed since read.
    /// `wake` is called from the thread once they are.
    #[expect(clippy::too_many_arguments, reason = "the parts of the app's state a reload touches")]
    pub(super) fn follow(
        &mut self,
        state: &mut EditorState,
        parsers: &mut [Option<IncrementalParser>],
        external_conflicts: &mut HashSet<PathBuf>,
        externally_deleted: &mut HashSet<PathBuf>,
        diff: &mut DiffState,
        diff_root: Option<&Path>,
        wake: impl FnOnce() + Send + 'static,
    ) {
        let read = match self.reading.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(read)) => read,
            None | Some(Err(TryRecvError::Disconnected)) => Vec::new(),
        };
        self.reading = None;
        let saved = std::mem::take(&mut self.saved);
        for (path, disk_content) in read {
            let Some(index) = state.find_tab(&path) else {
                if let Some(text) = disk_content {
                    state.follow_closed_file(&path, &text);
                }
                continue;
            };
            let doc = &state.open_tabs[index];
            // Opened, saved or reloaded while the file was being read: what was
            // read may be older than that, and what comes of a save has an
            // event of its own.
            if !saved.get(&path).is_some_and(|before| before.is_instance(&doc.saved_buffer)) {
                continue;
            }
            match file_watch::reconcile(doc.is_dirty(), &doc.buffer.to_string(), disk_content.as_deref()) {
                ReconcileOutcome::Unchanged => {
                    external_conflicts.remove(&path);
                    externally_deleted.remove(&path);
                }
                ReconcileOutcome::ReloadTransparently => {
                    let text = disk_content.expect("Some per ReloadTransparently");
                    reload_tab_from_disk(state, parsers, index, &text, diff, diff_root.map(Path::to_path_buf));
                    external_conflicts.remove(&path);
                    externally_deleted.remove(&path);
                }
                ReconcileOutcome::Conflict => {
                    external_conflicts.insert(path);
                }
                ReconcileOutcome::Deleted => {
                    external_conflicts.remove(&path);
                    externally_deleted.insert(path);
                }
            }
        }
        if !self.waiting.is_empty() {
            self.read_waiting(state, wake);
        }
    }

    fn read_waiting(&mut self, state: &EditorState, wake: impl FnOnce() + Send + 'static) {
        let paths = std::mem::take(&mut self.waiting);
        let saved = |path: &PathBuf| Some((path.clone(), state.open_tabs[state.find_tab(path)?].saved_buffer.clone()));
        self.saved = paths.iter().filter_map(saved).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        self.reading = Some(rx);
        std::thread::spawn(move || {
            let read = paths.into_iter().map(|path| {
                let text = std::fs::read_to_string(&path).ok();
                (path, text)
            });
            let _ = tx.send(read.collect());
            wake();
        });
    }
}
