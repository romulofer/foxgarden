//! Installing a language server: which pinned release to download, how it
//! is packed and where its launcher ends up. The extension owns the pin (it
//! is the only thing that knows the server exists); the app owns
//! downloading, verifying and extracting it into its cache and the settings
//! that point at the result, the same split as analyzers and profilers.

use std::sync::Arc;

use crate::{Extension, LanguageServerContribution};

/// How a downloaded archive is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    TarGz,
}

/// Where "what is the newest upstream version?" is answered. Both shapes are
/// GitHub's, because that is where servers publish; a repository that cuts
/// real releases uses `Releases`, one that only tags uses `Tags`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatestVersionSource {
    Releases,
    Tags,
}

/// A pinned, verifiable release of a server FoxGarden can install.
///
/// Like [`crate::AnalyzerInstall`], `sha256` is required: the download
/// becomes code the editor runs, and a release asset can be replaced under
/// the same tag, so a download that does not hash to it is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInstall {
    /// The one version pinned — the only one that can be installed.
    pub version: String,
    pub download_url: String,
    /// Lowercase hex SHA-256 of exactly what `download_url` serves.
    pub sha256: String,
    pub archive: ArchiveKind,
    /// The launcher's path inside the extracted archive, one component per
    /// entry (so no separator is baked in).
    pub launcher: Vec<String>,
    /// Further pinned files the server needs beside it (a plugin bundle),
    /// fetched into the same install directory.
    pub companions: Vec<CompanionFile>,
    /// `owner/name` on GitHub, for the update check and the install tooltip.
    pub github_repo: String,
    pub latest_version_source: LatestVersionSource,
    /// What installing costs and what the server needs to run, for the dialog.
    pub note: String,
}

/// One extra file of a [`ServerInstall`], saved as `file_name` at the top of
/// the server's install directory, where the extension looks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionFile {
    pub download_url: String,
    /// Lowercase hex SHA-256 of exactly what `download_url` serves.
    pub sha256: String,
    /// When the download is a zip that carries the file, the entry's path
    /// inside it; `None` when the download is the file itself.
    pub zip_entry: Option<String>,
    pub file_name: String,
}

/// A server with an installer, together with the extension that pins it.
/// Owns an `Arc` like [`crate::RuntimeHandle`], so an install can
/// run on a background thread that cannot borrow the registry.
#[derive(Clone)]
pub struct ServerInstallHandle {
    pub server: LanguageServerContribution,
    pub install: ServerInstall,
    extension: Arc<dyn Extension>,
}

impl std::fmt::Debug for ServerInstallHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerInstallHandle")
            .field("id", &self.server.id)
            .finish_non_exhaustive()
    }
}

impl ServerInstallHandle {
    pub(crate) fn new(server: LanguageServerContribution, install: ServerInstall, extension: Arc<dyn Extension>) -> Self {
        Self { server, install, extension }
    }

    pub fn id(&self) -> &str {
        &self.server.id
    }

    pub fn display_name(&self) -> &str {
        &self.server.display_name
    }

    /// Whether the machine can run the server, checked before installing so
    /// a missing runtime surfaces in one sentence. Blocking (it may run a
    /// process): call it off the UI thread.
    pub fn check_prerequisites(&self) -> Result<(), String> {
        self.extension.check_server_prerequisites(&self.server.id)
    }
}
