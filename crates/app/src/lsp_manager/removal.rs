//! Deleting the servers that were installed: the copy the user no longer
//! wants, and the older versions an install leaves behind.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use fg_extension::ServerInstallHandle;

use super::{LspManagerState, cache_dir};

/// Folders of one server (or of those installed together) that are to go.
/// They are deleted once no server runs from them: a process would lose the
/// files it has yet to read, and Windows deletes none that is open.
pub(super) struct Removal {
    /// `ServerInstallHandle::folder_name`.
    folder_name: String,
    display_name: String,
    folders: Vec<PathBuf>,
    /// The thread deleting them, once it was started.
    deleting: Option<Receiver<Result<(), String>>>,
}

/// The folders in `servers_dir` that hold a version of the server installed as
/// `folder_name`. A version begins with a digit, which tells `lua-1.0` from a
/// `lua-extras-1.0`.
fn version_folders(servers_dir: &Path, folder_name: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(servers_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix(folder_name)?.strip_prefix('-'))
                .is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(|entry| entry.path())
        .collect()
}

fn delete_all(folders: &[PathBuf]) -> Result<(), String> {
    folders
        .iter()
        .try_for_each(|folder| std::fs::remove_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display())))
}

impl LspManagerState {
    /// Where the servers are installed. A test has none unless it gives one:
    /// nothing is deleted from the folder of whoever runs it.
    fn servers_dir(&self) -> Option<PathBuf> {
        self.servers_dir.clone().or_else(|| if cfg!(test) { None } else { cache_dir().ok() })
    }

    /// Every version of `server` that is installed.
    pub fn installed_folders(&self, server: &ServerInstallHandle) -> Vec<PathBuf> {
        self.servers_dir().map_or_else(Vec::new, |dir| version_folders(&dir, server.folder_name()))
    }

    /// The versions of `server` that are installed besides the one this
    /// FoxGarden installs.
    pub fn old_folders(&self, server: &ServerInstallHandle) -> Vec<PathBuf> {
        let current = format!("{}-{}", server.folder_name(), server.install.version);
        let mut folders = self.installed_folders(server);
        folders.retain(|folder| folder.file_name().is_none_or(|name| name != current.as_str()));
        folders
    }

    /// Has `folders` of `server` deleted, as soon as nothing runs from them
    /// (`poll_removals`).
    pub fn remove(&mut self, server: &ServerInstallHandle, folders: Vec<PathBuf>) {
        if folders.is_empty() {
            return;
        }
        self.removals.push(Removal {
            folder_name: server.folder_name().to_string(),
            display_name: server.display_name().to_string(),
            folders,
            deleting: None,
        });
    }

    /// Whether a copy of `server` is being deleted, or waits to be.
    pub fn removing(&self, server: &ServerInstallHandle) -> bool {
        self.removals.iter().any(|removal| removal.folder_name == server.folder_name())
    }

    /// Starts to delete what no server runs from any more and returns what could
    /// not be deleted: the server's name and why. Called once a frame.
    pub fn poll_removals(&mut self, is_in_use: impl Fn(&Path) -> bool) -> Vec<(String, String)> {
        let mut failed = Vec::new();
        self.removals.retain_mut(|removal| {
            let Some(deleting) = &removal.deleting else {
                if !removal.folders.iter().any(|folder| is_in_use(folder)) {
                    let (tx, rx) = channel();
                    let folders = removal.folders.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(delete_all(&folders));
                    });
                    removal.deleting = Some(rx);
                }
                return true;
            };
            match deleting.try_recv() {
                Ok(Ok(())) | Err(TryRecvError::Disconnected) => false,
                Ok(Err(error)) => {
                    failed.push((removal.display_name.clone(), error));
                    false
                }
                Err(TryRecvError::Empty) => true,
            }
        });
        failed
    }
}

#[cfg(test)]
#[path = "removal_test.rs"]
mod removal_test;
