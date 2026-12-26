//! Downloads and installs the programs that extensions want for their own use, a
//! profiler or a debug adapter (`fg_extension::ArchivedTool`), into a per-user
//! cache directory, so that nobody has to find and install them by hand.
//!
//! Which release, its URL, its pinned SHA-256, how it is packed and where its
//! launcher sits inside are the extension's; this module downloads, verifies and
//! extracts that, mirroring `tool_manager`'s shape (pinned checksum,
//! `directories`-provided cache, `Receiver`-polled background thread).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use directories::ProjectDirs;
use fg_extension::{ArchiveInstall, ArchiveKind, ArchivedTool};

use crate::installed_copies::{Staging, delete_all, entries, family, is_version_of};
use crate::pinned_download::{download, sha256_hex, write_program};

/// Where a completed install landed: `launcher` is the path the extension that
/// starts it is handed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The tool's display name, for the "installed" message.
    pub name: String,
    pub version: String,
    pub launcher: PathBuf,
}

pub type InstallResult = Result<Installed, String>;

fn cache_dir(tool_id: &str) -> Option<PathBuf> {
    ProjectDirs::from("", "", "foxgarden")
        .map(|dirs| dirs.cache_dir().join(tool_id))
}

/// Every version of the tool in `dir`.
fn copies_in(dir: &Path, install: &ArchiveInstall) -> Vec<PathBuf> {
    entries(dir, true, |name| {
        name == install.dir_name || family(&install.dir_name).is_some_and(|family| is_version_of(name, family))
    })
}

/// Refuses `downloaded` unless it hashes to exactly the pinned SHA-256 — same
/// integrity rationale as `tool_manager`'s own `verify_download`: the archive
/// becomes code this app then executes,
/// so a substituted artifact is arbitrary code execution, made a loud refusable
/// failure here rather than a silent one.
fn verify_download(name: &str, install: &ArchiveInstall, downloaded: &[u8]) -> Result<(), String> {
    let actual = sha256_hex(downloaded);
    if actual != install.sha256 {
        return Err(format!(
            "{name}'s download doesn't match its expected checksum (expected {}, got {actual}) — refusing to install it",
            install.sha256
        ));
    }
    Ok(())
}

/// Extracts `downloaded` under `dir` and returns the launcher inside the
/// archive's own top-level directory — read back from the actual extracted
/// tree rather than trusted, so an upstream layout change fails loudly here (a
/// missing launcher) instead of silently pointing at a path that doesn't exist.
fn extract_and_locate(install: &ArchiveInstall, dir: &Path, downloaded: &[u8]) -> Result<PathBuf, String> {
    match install.archive {
        ArchiveKind::Zip => {
            let mut archive =
                zip::ZipArchive::new(std::io::Cursor::new(downloaded)).map_err(|e| format!("not a valid zip: {e}"))?;
            archive.extract(dir).map_err(|e| format!("failed to extract archive: {e}"))?;
        }
        ArchiveKind::TarGz => {
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(downloaded));
            archive.unpack(dir).map_err(|e| format!("failed to extract archive: {e}"))?;
        }
        ArchiveKind::Program => write_program(downloaded, &dir.join(&install.top_folder).join(&install.launcher))?,
    }

    let launcher = dir.join(&install.top_folder).join(&install.launcher);
    if !launcher.exists() {
        return Err(format!("expected the launcher at {} but it doesn't exist", launcher.display()));
    }
    Ok(launcher)
}

/// Puts what was `downloaded` in place in `dir` and deletes the versions
/// before it.
fn unpack(install: &ArchiveInstall, dir: &Path, downloaded: &[u8]) -> Result<PathBuf, String> {
    let staging = Staging::new(dir, &install.dir_name)?;
    extract_and_locate(install, &staging.path, downloaded)?;
    let placed = staging.place(&install.top_folder, dir, &install.dir_name)?;
    let mut older = copies_in(dir, install);
    older.retain(|copy| *copy != placed);
    // The new copy works all the same.
    let _ = delete_all(&older);
    Ok(placed.join(&install.launcher))
}

/// Downloads, verifies, and extracts the pinned release into the cache
/// directory, returning where its launcher landed. Re-running for an
/// already-installed copy re-downloads and replaces it — simple, and cheap given
/// this only runs on explicit user action, never automatically.
fn install_sync(tool: &ArchivedTool, dir: Option<PathBuf>) -> InstallResult {
    let install = tool
        .install
        .as_ref()
        .ok_or_else(|| format!("{} has no build for this platform", tool.display_name))?;
    let dir = dir.ok_or_else(|| "couldn't determine a cache directory for this platform".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let downloaded = download(&install.download_url)?;
    verify_download(&tool.display_name, install, &downloaded)?;
    let launcher = unpack(install, &dir, &downloaded)?;

    Ok(Installed {
        name: tool.display_name.clone(),
        version: install.version.clone(),
        launcher,
    })
}

/// Background-install state — one in-flight install at a time, the same
/// `Receiver`-polled-from-`show` shape `tool_manager::ToolManagerState` and
/// every other long-running action in this app uses so a download (plus its
/// extraction) never blocks the UI thread.
#[derive(Default)]
pub struct ArchivedTools {
    install: Option<Receiver<InstallResult>>,
    /// The name of the tool that is being deleted, and the thread doing so.
    removal: Option<(String, Receiver<Result<(), String>>)>,
    /// The folder the tools' own folders are in, in a test. A test has none
    /// unless it gives one: nothing is deleted from that of whoever runs it, nor
    /// downloaded into it.
    pub dir_in_test: Option<PathBuf>,
}

impl ArchivedTools {
    pub fn installing(&self) -> bool {
        self.install.is_some()
    }

    pub fn removing(&self) -> bool {
        self.removal.is_some()
    }

    fn dir(&self, tool: &ArchivedTool) -> Option<PathBuf> {
        match &self.dir_in_test {
            Some(dir) => Some(dir.join(&tool.id)),
            None if cfg!(test) => None,
            None => cache_dir(&tool.id),
        }
    }

    /// Every version of `tool` that is installed.
    pub fn installed_copies(&self, tool: &ArchivedTool) -> Vec<PathBuf> {
        let install = tool.install.as_ref();
        install.zip(self.dir(tool)).map_or_else(Vec::new, |(install, dir)| copies_in(&dir, install))
    }

    /// The launcher of an already-extracted copy of the pinned release, if present
    /// — lets a caller skip the download when the tool's cached (an "install once,
    /// use many times" flow). `None` too when the tool has no build for
    /// this platform.
    pub fn installed_launcher(&self, tool: &ArchivedTool) -> Option<PathBuf> {
        let install = tool.install.as_ref()?;
        let launcher = self.dir(tool)?.join(&install.dir_name).join(&install.launcher);
        launcher.exists().then_some(launcher)
    }

    /// Deletes every version of `tool`, on a thread of its own.
    pub fn remove(&mut self, tool: &ArchivedTool) {
        let copies = self.installed_copies(tool);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(delete_all(&copies));
        });
        self.removal = Some((tool.display_name.clone(), rx));
    }

    /// The name of a tool that could not be deleted, and why. Called once a
    /// frame.
    pub fn poll_removal(&mut self) -> Option<(String, String)> {
        let (name, rx) = self.removal.as_ref()?;
        let failed = match rx.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(Err(error)) => Some((name.clone(), error)),
            Ok(Ok(())) | Err(TryRecvError::Disconnected) => None,
        };
        self.removal = None;
        failed
    }

    pub fn install(&mut self, tool: ArchivedTool) {
        let dir = self.dir(&tool);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(install_sync(&tool, dir));
        });
        self.install = Some(rx);
    }

    /// Returns the install result once its background thread finishes, and
    /// clears the slot — called once per frame.
    pub fn poll_install(&mut self) -> Option<InstallResult> {
        let rx = self.install.as_ref()?;
        match rx.try_recv() {
            Ok(result) => {
                self.install = None;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.install = None;
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "archived_tools_test.rs"]
mod archived_tools_test;
