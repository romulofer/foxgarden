//! Downloads and installs the external static-analysis tools an extension
//! contributes (`fg_extension::AnalyzerInstall`) into a per-user cache
//! directory, so Settings > External Tools doesn't require the user to
//! have already found and installed them manually.
//!
//! What to download, which version, and what it must hash to are the
//! contributing extension's: a pinned version rather than whatever the
//! vendor calls "latest" (a newer major line can need a newer JDK than the
//! user has), and a checksum because the download becomes code this app then
//! runs. This module is the mechanism: fetch, verify, unpack, locate the
//! launcher, and do it off the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use directories::ProjectDirs;
use fg_extension::{AnalyzerInstall, AnalyzerPackaging, LatestRelease};

use crate::installed_copies::{Staging, delete_all, entries, family, is_version_of};
use crate::pinned_download::{download, sha256_hex};

/// Where a completed install landed: `binary` is what the analyzer's
/// binary-path setting should be set to (a bare jar, which the extension
/// launches itself, or a launcher script); `default_config` is the tool's
/// own bundled default configuration, when it ships one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub analyzer_id: String,
    pub version: String,
    pub binary: PathBuf,
    pub default_config: Option<String>,
}

pub type InstallResult = Result<Installed, String>;
pub type LatestVersionResult = Result<String, String>;

fn cache_dir() -> Result<PathBuf, String> {
    ProjectDirs::from("", "", "foxgarden")
        .map(|dirs| dirs.cache_dir().join("tools"))
        .ok_or_else(|| "couldn't determine a cache directory for this platform".to_string())
}

/// Refuses `downloaded` unless it hashes to exactly what the extension
/// pinned for `install`.
///
/// Pinning the version alone isn't integrity: a release asset on GitHub can
/// be deleted and re-uploaded under the same tag, and the download itself is
/// a plain HTTPS GET whose only guarantee is "someone with a valid
/// certificate for this host served me some bytes". Since these downloads
/// become *executable* code this app then runs, a swapped artifact is
/// arbitrary code execution on the user's machine. Comparing against a hash
/// shipped with the extension makes a substituted asset a loud, refusable
/// failure instead of a silent one.
fn verify_download(display_name: &str, install: &AnalyzerInstall, downloaded: &[u8]) -> Result<(), String> {
    let actual = sha256_hex(downloaded);
    if actual != install.sha256.to_ascii_lowercase() {
        return Err(format!(
            "{display_name}'s download doesn't match its expected checksum (expected {}, got {actual}) — refusing to \
             install it",
            install.sha256
        ));
    }
    Ok(())
}

/// Extracts `downloaded` (a zip's raw bytes) into the empty folder `dir`, then
/// finds the archive's versioned top-level directory and `launcher` inside it:
/// the directory's name and the launcher's path within it. Both are read back
/// from the extracted tree (via `dir_hint`) rather than string-building the
/// expected name, so an upstream archive-layout change fails loudly here (a
/// missing launcher) instead of silently pointing at the wrong path.
fn extract_zip_and_locate_launcher(
    display_name: &str,
    dir_hint: &str,
    launcher: &str,
    dir: &Path,
    downloaded: &[u8],
) -> Result<(String, PathBuf), String> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(downloaded)).map_err(|e| format!("not a valid zip: {e}"))?;
    archive
        .extract(dir)
        .map_err(|e| format!("failed to extract archive: {e}"))?;

    let folder = entries(dir, true, |name| name.contains(dir_hint))
        .pop()
        .ok_or_else(|| format!("couldn't find {display_name}'s extracted directory under {}", dir.display()))?;
    let script: PathBuf = launcher.split('/').collect();
    if !folder.join(&script).exists() {
        return Err(format!("expected launcher at {} but it doesn't exist", folder.join(&script).display()));
    }
    let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok((name, script))
}

/// Every copy of the tool in `dir`, of any version.
fn copies_in(dir: &Path, packaging: &AnalyzerPackaging) -> Vec<PathBuf> {
    match packaging {
        AnalyzerPackaging::File { name: pinned } => {
            let extension = |name: &str| Path::new(name).extension().map(ToOwned::to_owned);
            entries(dir, false, |name| {
                name == pinned
                    || family(pinned).is_some_and(|family| is_version_of(name, family))
                        && extension(name) == extension(pinned)
            })
        }
        AnalyzerPackaging::Zip { dir_hint, .. } if dir_hint.is_empty() => Vec::new(),
        AnalyzerPackaging::Zip { dir_hint, .. } => {
            entries(dir, true, |name| name.contains(dir_hint.as_str()) && !name.starts_with('.'))
        }
    }
}

/// Puts what was `downloaded` in place in `dir` and deletes the versions
/// before it. Returns where the program landed.
fn unpack(
    dir: &Path,
    analyzer_id: &str,
    display_name: &str,
    packaging: &AnalyzerPackaging,
    downloaded: &[u8],
) -> Result<PathBuf, String> {
    let staging = Staging::new(dir, analyzer_id)?;
    let (placed, binary) = match packaging {
        AnalyzerPackaging::File { name } => {
            std::fs::write(staging.path.join(name), downloaded).map_err(|e| e.to_string())?;
            let placed = staging.place(name, dir, name)?;
            (placed.clone(), placed)
        }
        AnalyzerPackaging::Zip { dir_hint, launcher } => {
            let (name, script) =
                extract_zip_and_locate_launcher(display_name, dir_hint, launcher, &staging.path, downloaded)?;
            let placed = staging.place(&name, dir, &name)?;
            (placed.clone(), placed.join(script))
        }
    };
    let mut older = copies_in(dir, packaging);
    older.retain(|copy| *copy != placed);
    // The new copy works all the same.
    let _ = delete_all(&older);
    Ok(binary)
}

/// Downloads and installs `install`'s pinned release into the cache
/// directory, returning where it landed. Re-running this for an
/// already-installed tool re-downloads and replaces it — simple, and
/// cheap enough given this only ever runs on explicit user action (an
/// "Install"/"Reinstall" button click), never automatically.
fn install_sync(analyzer_id: String, display_name: String, install: AnalyzerInstall) -> InstallResult {
    let dir = cache_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let downloaded = download(&install.download_url)?;
    verify_download(&display_name, &install, &downloaded)?;
    let binary = unpack(&dir, &analyzer_id, &display_name, &install.packaging, &downloaded)?;

    Ok(Installed {
        analyzer_id,
        version: install.version,
        binary,
        default_config: install.default_config,
    })
}

/// Fetches the tool's current `releases/latest` tag from the GitHub API —
/// separate from `install_sync`, which always installs the pinned version
/// regardless of what this returns. GitHub's API responds with plain JSON;
/// only the one `tag_name` field is read, via `serde_json::Value` rather
/// than a full typed response struct this code has no other use for.
fn check_latest_sync(latest: LatestRelease) -> LatestVersionResult {
    let mut response = ureq::get(&latest.api_url)
        .header("User-Agent", "foxgarden")
        .call()
        .map_err(|e| format!("update check failed: {e}"))?;
    let body = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "GitHub API response had no tag_name".to_string())?;
    // Strip the tool's own tag prefix so the returned string is a bare
    // version, comparable against the pinned version / an
    // `Installed::version` the same way for every tool.
    Ok(tag.strip_prefix(latest.tag_prefix.as_str()).unwrap_or(tag).to_string())
}

/// Background-install/update-check state — two independent slots per
/// analyzer (an install and a version-check can both be in flight, e.g.
/// checking PMD while installing Checkstyle), keyed by analyzer id.
#[derive(Default)]
pub struct ToolManagerState {
    installs: HashMap<String, Receiver<InstallResult>>,
    checks: HashMap<String, Receiver<LatestVersionResult>>,
    removals: HashMap<String, Receiver<Result<(), String>>>,
    /// Where the tools are installed, in a test. A test has none unless it
    /// gives one: nothing is deleted from the folder of whoever runs it.
    pub tools_dir: Option<PathBuf>,
}

impl ToolManagerState {
    pub fn installing(&self, analyzer_id: &str) -> bool {
        self.installs.contains_key(analyzer_id)
    }

    pub fn checking(&self, analyzer_id: &str) -> bool {
        self.checks.contains_key(analyzer_id)
    }

    pub fn removing(&self, analyzer_id: &str) -> bool {
        self.removals.contains_key(analyzer_id)
    }

    /// Whether a thread of any of them is at work, whose end no input tells.
    pub fn busy(&self) -> bool {
        !self.installs.is_empty() || !self.checks.is_empty() || !self.removals.is_empty()
    }

    /// Every version of the tool that is installed.
    pub fn installed_copies(&self, install: &AnalyzerInstall) -> Vec<PathBuf> {
        let dir = self.tools_dir.clone().or_else(|| if cfg!(test) { None } else { cache_dir().ok() });
        dir.map_or_else(Vec::new, |dir| copies_in(&dir, &install.packaging))
    }

    /// Deletes `copies` of the tool, on a thread of its own.
    pub fn remove(&mut self, analyzer_id: &str, copies: Vec<PathBuf>) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(delete_all(&copies));
        });
        self.removals.insert(analyzer_id.to_string(), rx);
    }

    /// Kicks off the install on a background thread — downloading PMD's
    /// ~70MB archive on the UI thread would freeze the whole app for however
    /// long that takes, the same "background thread + channel, polled from
    /// `show`" shape every other long-running action in this app already
    /// uses.
    pub fn install(&mut self, analyzer_id: &str, display_name: &str, install: AnalyzerInstall) {
        let (tx, rx) = channel();
        let (id, name) = (analyzer_id.to_string(), display_name.to_string());
        std::thread::spawn(move || {
            let _ = tx.send(install_sync(id, name, install));
        });
        self.installs.insert(analyzer_id.to_string(), rx);
    }

    pub fn check_latest(&mut self, analyzer_id: &str, latest: LatestRelease) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(check_latest_sync(latest));
        });
        self.checks.insert(analyzer_id.to_string(), rx);
    }

    /// Drains every install/check that's finished since the last poll —
    /// called once per frame from `FoxGardenApp::ui`. Returns at most one
    /// result per analyzer per call, not just the first one found, so two
    /// tools installing at once don't have one's result delayed behind the
    /// other's.
    ///
    /// Each result is paired with the analyzer id it belongs to — an `Ok`
    /// names its own via `Installed::analyzer_id`, but an `Err` is a bare
    /// message, so without this the caller could only report "install
    /// failed" with no way to say *which* of several concurrently-installing
    /// tools it was.
    pub fn poll_installs(&mut self) -> Vec<(String, InstallResult)> {
        poll_all(&mut self.installs)
    }

    pub fn poll_removals(&mut self) -> Vec<(String, Result<(), String>)> {
        poll_all(&mut self.removals)
    }

    pub fn poll_checks(&mut self) -> Vec<(String, LatestVersionResult)> {
        poll_all(&mut self.checks)
    }
}

fn poll_all<T>(slots: &mut HashMap<String, Receiver<T>>) -> Vec<(String, T)> {
    let mut done = Vec::new();
    slots.retain(|id, rx| match rx.try_recv() {
        Ok(result) => {
            done.push((id.clone(), result));
            false
        }
        Err(TryRecvError::Empty) => true,
        Err(TryRecvError::Disconnected) => false,
    });
    done
}

#[cfg(test)]
#[path = "tool_manager_test.rs"]
mod tool_manager_test;
