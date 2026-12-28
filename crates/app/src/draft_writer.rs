//! Writes the drafts of unsaved tabs (`fg_core::write_draft`) on a thread of its
//! own: each is flushed to the disk, which may take longer than a frame.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use fg_core::TextBuffer;

/// One thread does all, in the order asked for, so that no draft is written
/// after it was discarded.
#[derive(Default)]
pub struct DraftWriter {
    thread: Option<(Sender<Job>, JoinHandle<()>)>,
    written: Vec<Written>,
}

struct Job {
    root: PathBuf,
    path: PathBuf,
    /// `None` discards the draft.
    text: Option<ropey::Rope>,
}

/// A draft there is on the disk.
struct Written {
    root: PathBuf,
    path: PathBuf,
    /// The buffer it has the text of; `None` where that is not known.
    revision: Option<u64>,
}

impl DraftWriter {
    /// Writes `buffer` as `path`'s draft, unless the one there has that text.
    pub fn write(&mut self, root: &Path, path: &Path, buffer: &TextBuffer) {
        let revision = Some(buffer.revision());
        match self.written.iter_mut().find(|written| written.path == path) {
            Some(written) if written.revision == revision => return,
            Some(written) => written.revision = revision,
            None => self.written.push(Written { root: root.to_path_buf(), path: path.to_path_buf(), revision }),
        }
        self.send(Job { root: root.to_path_buf(), path: path.to_path_buf(), text: Some(buffer.rope().clone()) });
    }

    /// A draft of an earlier session, which its tab has taken over.
    pub fn restored(&mut self, root: PathBuf, path: PathBuf) {
        self.written.push(Written { root, path, revision: None });
    }

    /// Discards the drafts of the files that are not `unsaved` any more.
    pub fn keep_only(&mut self, unsaved: impl Fn(&Path) -> bool) {
        let settled: Vec<Written> = self.written.extract_if(.., |written| !unsaved(&written.path)).collect();
        for Written { root, path, .. } in settled {
            self.send(Job { root, path, text: None });
        }
    }

    /// Waits until all that was asked for is done.
    pub fn finish(&mut self) {
        if let Some((jobs, thread)) = self.thread.take() {
            drop(jobs);
            let _ = thread.join();
        }
    }

    fn send(&mut self, job: Job) {
        let (jobs, _) = self.thread.get_or_insert_with(|| {
            let (jobs, asked) = channel::<Job>();
            // Best effort: the buffer is untouched whatever comes of it.
            let thread = std::thread::spawn(move || {
                for Job { root, path, text } in asked {
                    let _ = match text {
                        Some(text) => fg_core::write_draft(&root, &path, &text.to_string()),
                        None => fg_core::discard_draft(&root, &path),
                    };
                }
            });
            (jobs, thread)
        });
        let _ = jobs.send(job);
    }
}

impl Drop for DraftWriter {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
#[path = "draft_writer_test.rs"]
mod draft_writer_test;
