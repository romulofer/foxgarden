//! Programs an extension has the editor download and unpack for its own use: a
//! profiler, a debug adapter.

use crate::ArchiveKind;

/// A pinned, verifiable download, for the platform this build runs on. Like
/// [`crate::AnalyzerInstall`], `sha256` is required: what is downloaded becomes
/// code the editor starts, so a download that does not hash to it is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveInstall {
    pub version: String,
    pub download_url: String,
    /// Lowercase hex SHA-256 of exactly what `download_url` serves.
    pub sha256: String,
    pub archive: ArchiveKind,
    /// The archive's single top-level folder.
    pub top_folder: String,
    /// What that folder is called once installed: a name, a dash and the version,
    /// which tells the versions apart.
    pub dir_name: String,
    /// The program's path inside that folder (`bin/asprof`).
    pub launcher: String,
}

/// Such a program, for Settings > External Tools….
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedTool {
    pub id: String,
    pub display_name: String,
    /// `None` when there is no build for this platform: the editor then says so
    /// instead of offering a download.
    pub install: Option<ArchiveInstall>,
}
