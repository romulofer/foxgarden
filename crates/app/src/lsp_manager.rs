//! Installs and updates the language servers Settings > Language
//! Servers… configures (`PLAN.md` Track 20) into a per-user cache directory
//! — so none has to be found, downloaded and unpacked by hand before
//! FoxGarden can use it.
//!
//! Which servers there are, which release of each is pinned (URL and
//! SHA-256), how it is packed, where each launcher sits inside and what the
//! machine needs to run them is the contributing extension's
//! (`fg_extension::ServerInstall`). This module downloads, verifies and
//! extracts that into the cache (`pinned_download`, shared with the analyzer
//! and profiler installers), or has a package manager install the packages a
//! lock file of the extension's names (`InstallMethod::Packages`), and runs the
//! update check. Deleting what was installed is `removal.rs`'s.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use directories::ProjectDirs;
use fg_extension::{
    ArchiveKind, CommandSpec, CompanionFile, HostRuntime, InstallFile, InstallMethod, LatestVersionSource, ServerInstallHandle,
};

use crate::piped_program;
use crate::pinned_download::{fetch_verified, write_program};

mod removal;

use removal::Removal;

/// How long one command of a package manager may take: a slow connection
/// fetches tens of megabytes in it, one that hangs is given up.
const COMMAND_TIME_LIMIT: Duration = Duration::from_secs(15 * 60);

/// Where a completed install landed. `binary` is exactly what the matching
/// `LspSettings` binary field should be set to — a launcher script that
/// takes no arguments, which is what `lsp_state`'s own `LspSession::spawn`
/// call expects (jdt.ls' `bin/jdtls` wrapper defaults its `-data` workspace
/// directory from the process' working directory, which `lsp_state` already
/// sets to the project root).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The registered id of the server that was installed.
    pub server: String,
    pub version: String,
    pub binary: PathBuf,
    /// Whether the server is also found by its name (in the project, on
    /// `PATH`): then this copy is one of those it may start from, and not the
    /// path the settings name.
    pub is_found_by_name: bool,
}

/// Every server that came with the install, the one asked for among them.
pub type InstallResult = Result<Vec<Installed>, String>;
pub type LatestVersionResult = Result<String, String>;

/// One step of a running install, or its outcome. A single channel rather
/// than a separate progress channel per job: it keeps "the last thing that
/// happened" and "it finished" in one strictly-ordered stream, so a
/// completion can never be observed before the progress line that led to
/// it.
enum InstallEvent {
    Progress(String),
    Finished(InstallResult),
}

/// `pub(crate)` for `lsp_state`'s own real-server tests, which look here
/// for whatever this module last installed rather than hard-coding a
/// second copy of the same per-platform path.
pub(crate) fn cache_dir() -> Result<PathBuf, String> {
    ProjectDirs::from("", "", "foxgarden")
        .map(|dirs| dirs.cache_dir().join("lsp-servers"))
        .ok_or_else(|| "couldn't determine a cache directory for this platform".to_string())
}

/// The directory of servers that are installed together — one per
/// `ServerInstallHandle::folder_name` *per version*, so
/// installing an update never half-overwrites a working install: the new
/// version extracts somewhere else entirely, and the settings' binary path
/// only moves once it succeeds.
fn install_dir(folder_name: &str, version: &str) -> Result<PathBuf, String> {
    Ok(cache_dir()?.join(format!("{folder_name}-{version}")))
}

/// Marks `path` executable on Unix. Both launchers *should* already carry
/// the bit (Gradle's `distZip` stores Unix permissions; Maven's assembly
/// sets them), but an archive repacked anywhere along the way loses it
/// silently, and the failure that produces — `Permission denied` at spawn
/// time, several minutes after the install "succeeded" — is much harder to
/// read than just setting it here.
fn ensure_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path).map_err(|e| e.to_string())?.permissions();
        permissions.set_mode(permissions.mode() | 0o755);
        std::fs::set_permissions(path, permissions).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Extracts a `.zip` archive's bytes (Kotlin Language Server's own
/// `server.zip`) into `dir`.
fn extract_zip(bytes: &[u8], dir: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a valid zip: {e}"))?;
    archive
        .extract(dir)
        .map_err(|e| format!("failed to extract archive: {e}"))
}

/// Extracts a gzipped tarball's bytes (jdt.ls' own milestone distribution)
/// into `dir`.
fn extract_tar_gz(bytes: &[u8], dir: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    archive
        .unpack(dir)
        .map_err(|e| format!("failed to extract archive: {e}"))
}

/// The bytes of `companion` out of its verified download: the download
/// itself, or the one entry of it the extension named.
fn companion_bytes(companion: &CompanionFile, downloaded: Vec<u8>) -> Result<Vec<u8>, String> {
    let Some(entry) = &companion.zip_entry else {
        return Ok(downloaded);
    };
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(downloaded)).map_err(|e| format!("not a valid zip: {e}"))?;
    let mut file = archive
        .by_name(entry)
        .map_err(|e| format!("{} has no {entry}: {e}", companion.download_url))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes).map_err(|e| format!("couldn't read {entry}: {e}"))?;
    Ok(bytes)
}

/// The install a server should run on: the first one of its host runtime the
/// extension discovers on this machine that satisfies the server's minimum
/// version, or `None` if there is none. Runs on a background thread
/// (`LspManagerState::detect_runtime_home`) — discovery spawns a process per
/// installed runtime, far too slow for the UI thread.
fn detect_runtime_home(host: &HostRuntime, runtimes: &[fg_extension::RuntimeHandle]) -> Option<PathBuf> {
    runtimes
        .iter()
        .filter(|runtime| runtime.id() == host.runtime_id)
        .flat_map(|runtime| runtime.discover())
        .find(|install| install.major_version >= host.minimum_major_version)
        .map(|install| install.home)
}

/// Writes `files` into `dir` and runs `commands` one after the other. The
/// first that fails ends it, with what it wrote about that.
fn install_packages(files: &[InstallFile], commands: &[CommandSpec], dir: &Path) -> Result<(), String> {
    for file in files {
        let path = dir.join(&file.name);
        std::fs::write(&path, &file.contents).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    }
    for command in commands {
        let output = piped_program::run(command, String::new(), COMMAND_TIME_LIMIT, &AtomicBool::new(false))?;
        if !output.status.success() {
            let (stderr, stdout) = (output.stderr_text(), output.stdout_text());
            let said = if stderr.trim().is_empty() { stdout } else { stderr };
            return Err(format!("{} ({}):\n{}", command.program.display(), output.status, said.trim()));
        }
    }
    Ok(())
}

/// Downloads a pinned archive, verifies and extracts it into `dir`, and
/// fetches its companion files beside it.
fn install_archive(
    server: &ServerInstallHandle,
    (download_url, sha256, kind): (&str, &str, ArchiveKind),
    companions: &[CompanionFile],
    dir: &Path,
    report: &dyn Fn(String),
) -> Result<(), String> {
    let archive = fetch_verified(server.display_name(), download_url, sha256)?;
    report(format!("Extracting {}…", server.display_name()));
    match kind {
        ArchiveKind::TarGz => extract_tar_gz(&archive, dir)?,
        ArchiveKind::Zip => extract_zip(&archive, dir)?,
        ArchiveKind::Program => write_program(&archive, &dir.join(server.install.launcher.iter().collect::<PathBuf>()))?,
    }

    for companion in companions {
        report(format!("Downloading {}…", companion.file_name));
        let downloaded = fetch_verified(&companion.file_name, &companion.download_url, &companion.sha256)?;
        let path = dir.join(&companion.file_name);
        std::fs::write(&path, companion_bytes(companion, downloaded)?)
            .map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    }
    Ok(())
}

/// Installs the server into `dir` the way its extension says.
fn install_pinned(server: &ServerInstallHandle, dir: &Path, report: &dyn Fn(String)) -> Result<(), String> {
    report("Checking prerequisites…".to_string());
    server.check_prerequisites()?;

    report(format!("Downloading {} {}…", server.display_name(), server.install.version));
    match &server.install.method {
        InstallMethod::Archive { download_url, sha256, kind, companions } => {
            install_archive(server, (download_url, sha256, *kind), companions, dir, report)
        }
        InstallMethod::Packages { files, .. } => install_packages(files, &server.install_commands(dir)?, dir),
    }
}

/// The path of the server's launcher in `dir`, once it is installed there.
fn launcher_in(server: &ServerInstallHandle, dir: &Path) -> Result<PathBuf, String> {
    let launcher = dir.join(server.install.launcher.iter().collect::<PathBuf>());
    if !launcher.exists() {
        return Err(format!(
            "{}'s install didn't contain the expected launcher at {}",
            server.display_name(),
            launcher.display()
        ));
    }
    ensure_executable(&launcher)?;
    Ok(launcher)
}

/// Installs one specific `version` of `server`, reporting each step through
/// `report`; `companions` are the servers that come with it. Runs entirely on a background thread (see
/// `LspManagerState::install`) so the download never blocks the UI thread.
/// Only the pinned version can be installed: it is the only one with a
/// checksum to verify against.
fn install_sync(
    server: &ServerInstallHandle,
    companions: &[ServerInstallHandle],
    version: &str,
    report: &dyn Fn(String),
) -> InstallResult {
    if version != server.install.version {
        return Err(format!(
            "only the version this FoxGarden build pins ({}) can be installed — {version} has no checksum to verify",
            server.install.version
        ));
    }

    install_into(&install_dir(server.folder_name(), version)?, server, companions, report)
}

/// `install_sync`, into the directory `dir`.
pub(crate) fn install_into(
    dir: &Path,
    server: &ServerInstallHandle,
    companions: &[ServerInstallHandle],
    report: &dyn Fn(String),
) -> InstallResult {
    let is_new = !dir.exists();
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    let result = install_pinned(server, dir, report).and_then(|()| {
        std::iter::once(server)
            .chain(companions)
            .map(|server| {
                Ok(Installed {
                    server: server.id().to_string(),
                    version: server.install.version.clone(),
                    binary: launcher_in(server, dir)?,
                    is_found_by_name: !server.server.binary_name.is_empty(),
                })
            })
            .collect()
    });
    // Half an install is of no use, and nothing would offer to remove it. One
    // that was there before may still work, so it stays.
    if result.is_err() && is_new {
        let _ = std::fs::remove_dir_all(dir);
    }
    result
}

/// Where `check_latest_sync` looks. A repository that cuts real GitHub
/// releases answers with the latest one; one that only tags has its newest
/// version come from the tag list; a package's registry names its newest.
fn latest_version_api_url(server: &ServerInstallHandle) -> String {
    let repo = &server.install.github_repo;
    match &server.install.latest_version_source {
        LatestVersionSource::Tags => format!("https://api.github.com/repos/{repo}/tags?per_page=10"),
        LatestVersionSource::Releases => format!("https://api.github.com/repos/{repo}/releases/latest"),
        LatestVersionSource::Npm(package) => format!("https://registry.npmjs.org/{package}/latest"),
        LatestVersionSource::PyPi(package) => format!("https://pypi.org/pypi/{package}/json"),
    }
}

/// Reads the server's newest published version off GitHub or the registry of
/// its package (see `latest_version_api_url`). Whatever the response's shape, the
/// returned string is a bare version, directly comparable against
/// `ServerInstall::version` and an `Installed::version`.
fn check_latest_sync(server: &ServerInstallHandle) -> LatestVersionResult {
    let mut response = ureq::get(latest_version_api_url(server))
        .header("User-Agent", "foxgarden")
        .call()
        .map_err(|e| format!("update check failed: {e}"))?;
    let body = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let tag = latest_tag_from_response(&json).ok_or_else(|| "the response had no usable version".to_string())?;
    Ok(tag)
}

/// The pure decode half of `check_latest_sync`, split out so the response
/// shapes are testable without a network call: a release with a `tag_name`,
/// npm's `version`, PyPI's `info.version`, or an array of tags. A tag array is scanned (not
/// just indexed at 0) for the first entry that looks like a version, since
/// a repo's tag list can legitimately lead with something else entirely.
fn latest_tag_from_response(json: &serde_json::Value) -> Option<String> {
    let raw = match json {
        serde_json::Value::Array(tags) => tags
            .iter()
            .filter_map(|tag| tag.get("name").and_then(serde_json::Value::as_str))
            .find(|name| name.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()))?,
        _ => json.get("tag_name").or_else(|| json.get("version")).or_else(|| json.pointer("/info/version"))?.as_str()?,
    };
    Some(raw.trim_start_matches('v').to_string())
}

/// One running install: the event stream its background thread writes to,
/// plus the most recent progress line off it, so the dialog can show what
/// a multi-minute build is actually doing instead of an unchanging
/// "Installing…".
struct InstallJob {
    rx: Receiver<InstallEvent>,
    status: String,
    /// The ids of the other servers that come with it.
    companions: Vec<String>,
}

/// Background install/update-check state — the same two-independent-slots-
/// per-item shape `tool_manager::ToolManagerState` already uses (an install
/// and a version check can be in flight at once, for either server), keyed
/// by server id.
#[derive(Default)]
pub struct LspManagerState {
    /// Keyed by the server the install was asked for.
    installs: HashMap<String, InstallJob>,
    checks: HashMap<String, Receiver<LatestVersionResult>>,
    /// Running scans for a server's host runtime (`detect_runtime_home`),
    /// keyed by server id — at most one per server.
    runtime_detections: HashMap<String, Receiver<Option<PathBuf>>>,
    /// The folders of servers that are being deleted, or are to be.
    removals: Vec<Removal>,
    /// The folder the servers to delete are looked for in, in place of the
    /// user's own (`cache_dir`): for tests.
    pub servers_dir: Option<PathBuf>,
}

impl LspManagerState {
    fn job(&self, server_id: &str) -> Option<&InstallJob> {
        self.installs
            .get(server_id)
            .or_else(|| self.installs.values().find(|job| job.companions.iter().any(|id| id == server_id)))
    }

    /// Whether `server_id` is being installed, by itself or with another.
    pub fn installing(&self, server_id: &str) -> bool {
        self.job(server_id).is_some()
    }

    /// Whether the running install was asked for on `server_id`, rather than on
    /// one that comes with it: each install has one such server.
    pub fn was_asked_for(&self, server_id: &str) -> bool {
        self.installs.contains_key(server_id)
    }

    pub fn checking(&self, server_id: &str) -> bool {
        self.checks.contains_key(server_id)
    }

    /// The latest progress line for a running install, for the dialog to
    /// display — `None` when nothing is running for `server`.
    pub fn status(&self, server_id: &str) -> Option<&str> {
        self.job(server_id).map(|job| job.status.as_str())
    }

    /// Whether any job is still running — the app's own update loop
    /// uses this to keep requesting repaints, since progress lands on a
    /// background thread with no input event to piggyback on.
    pub fn busy(&self) -> bool {
        !self.installs.is_empty() || !self.checks.is_empty() || !self.runtime_detections.is_empty() || !self.removals.is_empty()
    }

    /// Starts scanning this machine for an install `server` can run on, on a
    /// background thread — the dialog fires this when it opens with an empty
    /// runtime home, so the field arrives already filled in rather than
    /// leaving the user to go find a path by hand. A scan already in flight
    /// for `server_id` is left alone.
    pub fn detect_runtime_home(
        &mut self,
        server_id: &str,
        host: HostRuntime,
        runtimes: Vec<fg_extension::RuntimeHandle>,
    ) {
        if self.runtime_detections.contains_key(server_id) {
            return;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(detect_runtime_home(&host, &runtimes));
        });
        self.runtime_detections.insert(server_id.to_string(), rx);
    }

    pub fn detecting_runtime_home(&self, server_id: &str) -> bool {
        self.runtime_detections.contains_key(server_id)
    }

    /// Whether any runtime scan is running, for the status bar.
    pub fn detecting_any_runtime_home(&self) -> bool {
        !self.runtime_detections.is_empty()
    }

    /// The finished scans' answers, once each: `(server id, Some(home))` when
    /// a qualifying install was found, `(server id, None)` when the machine
    /// has none. Called once a frame alongside the other polls.
    pub fn poll_runtime_detections(&mut self) -> Vec<(String, Option<PathBuf>)> {
        let mut finished = Vec::new();
        self.runtime_detections.retain(|server_id, detection| match detection.try_recv() {
            Ok(found) => {
                finished.push((server_id.clone(), found));
                false
            }
            Err(TryRecvError::Empty) => true,
            // The scanning thread died without answering — nothing left to
            // wait for, and no install to report either.
            Err(TryRecvError::Disconnected) => {
                finished.push((server_id.clone(), None));
                false
            }
        });
        finished
    }

    /// Starts installing `version` of `server`, and `companions` with it (those
    /// of the same `folder_name`), on a background thread.
    /// A second click while one is already running is ignored rather than
    /// starting a competing job over the same directory.
    pub fn install(&mut self, server: ServerInstallHandle, companions: Vec<ServerInstallHandle>, version: String) {
        if self.installing(server.id()) || self.removing(&server) {
            return;
        }
        let (tx, rx) = channel();
        let status = format!("Starting {} install…", server.display_name());
        let id = server.id().to_string();
        let companion_ids = companions.iter().map(|server| server.id().to_string()).collect();
        std::thread::spawn(move || {
            let report_tx = tx.clone();
            let report = move |message: String| {
                let _ = report_tx.send(InstallEvent::Progress(message));
            };
            let result = install_sync(&server, &companions, &version, &report);
            let _ = tx.send(InstallEvent::Finished(result));
        });
        self.installs.insert(id, InstallJob { rx, status, companions: companion_ids });
    }

    pub fn check_latest(&mut self, server: ServerInstallHandle) {
        if self.checking(server.id()) {
            return;
        }
        let (tx, rx) = channel();
        let id = server.id().to_string();
        std::thread::spawn(move || {
            let _ = tx.send(check_latest_sync(&server));
        });
        self.checks.insert(id, rx);
    }

    /// Drains every install's event stream: progress lines update that
    /// job's status in place, and a finished job is removed and its result
    /// returned. Called once a frame.
    pub fn poll_installs(&mut self) -> Vec<(String, InstallResult)> {
        let mut done = Vec::new();
        self.installs.retain(|server, job| {
            loop {
                match job.rx.try_recv() {
                    Ok(InstallEvent::Progress(message)) => job.status = message,
                    Ok(InstallEvent::Finished(result)) => {
                        done.push((server.clone(), result));
                        return false;
                    }
                    Err(TryRecvError::Empty) => return true,
                    // The worker thread died without sending a result —
                    // there's nothing left to wait for, and no outcome to
                    // report either.
                    Err(TryRecvError::Disconnected) => return false,
                }
            }
        });
        done
    }

    pub fn poll_checks(&mut self) -> Vec<(String, LatestVersionResult)> {
        let mut done = Vec::new();
        self.checks.retain(|server, rx| match rx.try_recv() {
            Ok(result) => {
                done.push((server.clone(), result));
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        done
    }
}

#[cfg(test)]
#[path = "lsp_manager_test.rs"]
mod lsp_manager_test;
