//! Tools > "Run <analyzer>" for every analyzer an extension contributes
//! (`PLAN.md` Track 5), plus their shared Settings > External Tools… dialog,
//! including installing/updating the tools themselves
//! (`crate::tool_manager`). Running a tool and reading its report is the
//! contributing extension's (`fg_extension::AnalyzerHandle::run`); this
//! module is the app-side wiring: persisted binary/config paths, each
//! analyzer's own background scan, and applying a completed scan's findings
//! to open documents.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use fg_core::{Diagnostic, EditorState, Severity};
use fg_extension::{AnalyzerFinding, AnalyzerHandle, AnalyzerRun, ProblemSeverity};

use crate::lsp_state::FileProblem;
use crate::tool_manager::{self, ToolManagerState};

mod settings;

pub use settings::show_settings;

/// One analyzer's Settings > External Tools entry: where its binary is,
/// what configuration to run it with, and which version (if any)
/// `tool_manager` last installed into its own cache directory — `""` means
/// "not installed via the in-app downloader," which is also the correct
/// default for someone who's pointed a binary field at an existing system
/// install instead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnalyzerSettings {
    pub binary: String,
    /// Required (not optional convenience) for an analyzer whose
    /// contribution declares a `config_label`: Checkstyle and PMD have no
    /// usable default of their own, so "Run" does nothing without it.
    pub config: String,
    pub installed_version: String,
}

/// Settings > External Tools — the binary/config paths for every analyzer,
/// keyed by analyzer id. Grouped into one struct, the same
/// "travels together through persistence as one unit" shape
/// `IndentSettings`/`ViewSettings` already use, rather than a growing list
/// of flat `menu_bar::show` parameters.
#[derive(Debug, Clone, Default)]
pub struct ExternalToolPaths {
    analyzers: HashMap<String, AnalyzerSettings>,
}

impl ExternalToolPaths {
    pub fn get(&self, analyzer_id: &str) -> Option<&AnalyzerSettings> {
        self.analyzers.get(analyzer_id)
    }

    pub fn get_mut(&mut self, analyzer_id: &str) -> &mut AnalyzerSettings {
        self.analyzers.entry(analyzer_id.to_string()).or_default()
    }

    /// Writes `installed`'s binary path (and default config, if the tool
    /// has one) into the matching entry, overwriting whatever was there —
    /// called after `tool_manager::ToolManagerState::install` completes.
    /// An explicit "Install"/"Reinstall" click is exactly the case where
    /// overwriting a hand-typed path is the right call: the user just
    /// asked this app to go get a fresh copy and use it.
    pub fn apply_installed(&mut self, installed: &tool_manager::Installed) {
        let entry = self.get_mut(&installed.analyzer_id);
        entry.binary = installed.binary.display().to_string();
        entry.config = installed.default_config.clone().unwrap_or_default();
        entry.installed_version = installed.version.clone();
    }

    /// Forgets the copy that was installed as one of `copies`, and the
    /// configuration it came with. A path of the user's own stays.
    pub fn forget_installed(&mut self, analyzer: &AnalyzerHandle, copies: &[PathBuf]) {
        let entry = self.get_mut(analyzer.id());
        entry.installed_version.clear();
        if !copies.iter().any(|copy| Path::new(&entry.binary).starts_with(copy)) {
            return;
        }
        entry.binary.clear();
        let came_with_it = analyzer.contribution.install.as_ref().and_then(|install| install.default_config.as_ref());
        if came_with_it == Some(&entry.config) || copies.iter().any(|copy| Path::new(&entry.config).starts_with(copy)) {
            entry.config.clear();
        }
    }

    /// Reads each of `analyzer_ids`' settings back out of `storage`, leaving
    /// the ones that were never saved at their defaults. The keys are
    /// `<id>_binary`, `<id>_config` and `<id>_installed_version`.
    pub fn restore(&mut self, storage: &dyn eframe::Storage, analyzer_ids: &[&str]) {
        for &id in analyzer_ids {
            let entry = self.get_mut(id);
            if let Some(binary) = storage.get_string(&storage_key(id, "binary")) {
                entry.binary = binary;
            }
            // Before analyzers were contributed by extensions, PMD's
            // configuration was stored as `pmd_ruleset`; read it when the
            // current key was never written so an upgrade keeps it.
            if let Some(config) = storage
                .get_string(&storage_key(id, "config"))
                .or_else(|| storage.get_string(&storage_key(id, "ruleset")))
            {
                entry.config = config;
            }
            if let Some(version) = storage.get_string(&storage_key(id, "installed_version")) {
                entry.installed_version = version;
            }
        }
    }

    /// Writes each of `analyzer_ids`' settings to `storage`; the inverse of
    /// [`Self::restore`].
    pub fn persist(&self, storage: &mut dyn eframe::Storage, analyzer_ids: &[&str]) {
        for &id in analyzer_ids {
            let settings = self.get(id).cloned().unwrap_or_default();
            storage.set_string(&storage_key(id, "binary"), settings.binary);
            storage.set_string(&storage_key(id, "config"), settings.config);
            storage.set_string(&storage_key(id, "installed_version"), settings.installed_version);
        }
    }
}

fn storage_key(analyzer_id: &str, field: &str) -> String {
    format!("{analyzer_id}_{field}")
}

/// What an analyzer found in the project at `project_root`.
#[derive(Debug)]
pub struct Scan {
    pub project_root: PathBuf,
    /// By the ranges of each file's text, for the open ones.
    pub diagnostics: Vec<(PathBuf, Diagnostic)>,
    /// The same by line and column, for the files no tab has open.
    pub problems: Vec<(PathBuf, FileProblem)>,
}

type ScanResult = Result<Scan, String>;

fn file_problem(finding: &AnalyzerFinding) -> (PathBuf, FileProblem) {
    let problem = FileProblem {
        line: finding.line.saturating_sub(1) as u32,
        column: finding.column.unwrap_or(1).saturating_sub(1) as u32,
        severity: match finding.severity {
            ProblemSeverity::Error => Severity::Error,
            ProblemSeverity::Warning => Severity::Warning,
        },
        message: finding.message.clone(),
    };
    (finding.file.clone(), problem)
}

/// Settings > External Tools… dialog open flag, plus every still-running
/// analyzer scan — see `run` and `poll`. One slot per analyzer (not one
/// shared "a scan is running" flag): each is a separate Tools-menu action
/// with its own outcome, so one running doesn't block another from starting.
#[derive(Default)]
pub struct StaticAnalysisState {
    settings_open: bool,
    /// The id of the analyzer or profiler the uninstall confirmation asks about.
    confirm_uninstall: Option<String>,
    scans: HashMap<String, Receiver<ScanResult>>,
    /// Backs the Settings > External Tools… dialog's own Install/Check for
    /// Updates buttons — a separate concern from the scans above
    /// (installing a tool vs. running it).
    pub tool_manager: ToolManagerState,
    /// The last "Check for Updates" result per analyzer, for the Settings
    /// dialog to display — session-only (not persisted, and not written
    /// back into `ExternalToolPaths`): this app never auto-installs
    /// whatever GitHub calls latest (an extension pins a verified version
    /// instead), so this is purely informational, re-fetched fresh every
    /// time the user asks.
    latest_versions: HashMap<String, tool_manager::LatestVersionResult>,
}

impl StaticAnalysisState {
    pub fn open_settings(&mut self) {
        self.settings_open = true;
    }

    /// True while `analyzer_id`'s scan is running — its Tools menu entry
    /// disables itself on this so a second click can't pile up a second
    /// concurrent scan.
    pub fn running(&self, analyzer_id: &str) -> bool {
        self.scans.contains_key(analyzer_id)
    }

    /// Kicks off `analyzer`'s run on a background thread. A real project's
    /// worth of source can take long enough to analyze that running it on
    /// the UI thread would freeze the whole app for that whole stretch — the
    /// same reasoning `HttpRoutesState::toggle` already documents for its
    /// own scan.
    pub fn run(&mut self, analyzer: AnalyzerHandle, run: AnalyzerRun) {
        let (tx, rx) = channel();
        let id = analyzer.id().to_string();
        std::thread::spawn(move || {
            let result = analyzer.run(&run).map(|findings| Scan {
                project_root: run.project_root,
                problems: findings.iter().map(file_problem).collect(),
                diagnostics: fg_core::analyzer_diagnostics(findings),
            });
            let _ = tx.send(result);
        });
        self.scans.insert(id, rx);
    }

    /// Drains every scan that finished since the last poll — called once
    /// per frame from `FoxGardenApp::ui`. A slot is cleared once it resolves
    /// (a value or a disconnected sender both mean "nothing left to wait
    /// for").
    pub fn poll(&mut self) -> Vec<(String, ScanResult)> {
        let mut done = Vec::new();
        self.scans.retain(|id, rx| match rx.try_recv() {
            Ok(result) => {
                done.push((id.clone(), result));
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        done
    }

    /// Records a completed "Check for Updates" result for the Settings
    /// dialog to read back via `latest_version` — called from
    /// `FoxGardenApp::ui`'s per-frame poll of `self.tool_manager`.
    pub fn record_latest_version(&mut self, analyzer_id: String, result: tool_manager::LatestVersionResult) {
        self.latest_versions.insert(analyzer_id, result);
    }

    fn latest_version(&self, analyzer_id: &str) -> Option<&tool_manager::LatestVersionResult> {
        self.latest_versions.get(analyzer_id)
    }
}

/// Applies a completed scan's findings for `analyzer_id` to every currently
/// open tab, keyed by path. Replaces that analyzer's findings wholesale
/// rather than merging into them — a fresh run's results always supersede
/// whatever the previous run left, including a document with no findings
/// this time correctly ending up with none rather than stale squiggles from
/// before. Only open tabs get findings applied — this is a tool's results
/// reaching the same squiggle pipeline as syntax errors already does, and
/// that pipeline only exists for open documents; the others' are listed by
/// the Problems tab (`Scan::problems`).
pub fn apply_results(state: &mut EditorState, analyzer_id: &str, results: &[(PathBuf, Diagnostic)]) {
    for doc in &mut state.open_tabs {
        let findings = results
            .iter()
            .filter(|(path, _)| *path == doc.path)
            .map(|(_, diag)| diag.clone())
            .collect();
        doc.analyzer_diagnostics.insert(analyzer_id.to_string(), findings);
    }
}

#[cfg(test)]
#[path = "static_analysis_test.rs"]
mod static_analysis_test;
