use std::collections::BTreeMap;
use std::collections::HashSet;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use fg_extension::Registry;
use ropey::Rope;

use crate::blame::BlameLine;
use fg_extension::LineCoverage;
use crate::diagnostic::Diagnostic;
use crate::diff::DiffHunk;
use crate::language::Language;

#[derive(Debug)]
pub enum OpenDocumentError {
    Io(PathBuf, std::io::Error),
    Binary(PathBuf),
}

impl fmt::Display for OpenDocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenDocumentError::Io(path, e) => write!(f, "{}: {e}", path.display()),
            OpenDocumentError::Binary(path) => write!(f, "not a text file: {}", path.display()),
        }
    }
}

impl std::error::Error for OpenDocumentError {}

pub struct Document {
    pub path: PathBuf,
    /// The live text. A `TextBuffer` rather than a bare `Rope` so every
    /// per-frame cache in the editor can key on `buffer.revision()` — an
    /// integer compare — instead of hashing the whole document to find out
    /// whether anything changed since last frame.
    pub buffer: crate::TextBuffer,
    pub saved_buffer: Rope,
    /// What the file's lines end with; the buffer's end with `\n` alone.
    pub line_ending: crate::LineEnding,
    /// `None` for files whose extension isn't a recognized language (or has
    /// none at all) — the file still opens and edits like any other, it
    /// just gets no syntax highlighting, diagnostics, or (in the future)
    /// completion.
    pub language: Option<Language>,
    pub diagnostics: Vec<Diagnostic>,
    /// Findings from externally-run analyzers (`fg_core::analyzer_diagnostics`),
    /// keyed by analyzer id and painted alongside `diagnostics` rather than
    /// merged into it. Kept separate — from `diagnostics` *and* per analyzer
    /// — because each has its own lifecycle: `diagnostics` is recomputed
    /// wholesale on every reparse (open/edit/save), while an analyzer's
    /// findings are a whole-project batch result that only changes when the
    /// user re-runs that analyzer specifically, and would otherwise be
    /// silently wiped out by the next keystroke's reparse (or by another
    /// analyzer's run) if they all shared one field.
    pub analyzer_diagnostics: BTreeMap<String, Vec<Diagnostic>>,
    /// What the project's linter offers for the problems it found, which are
    /// among `analyzer_diagnostics`. Moved along with the text; one whose text
    /// is edited goes.
    pub lint_fixes: Vec<OfferedFix>,
    /// What makes a wrong import right, moved along with the text as
    /// `lint_fixes` are.
    pub import_fixes: Vec<OfferedFix>,
    /// The project has a linter for this file, so there may be fixes.
    pub is_linted: bool,
    /// Semantic diagnostics published by the opt-in language server. Kept
    /// separate from syntax and batch-tool findings because each source has
    /// its own replacement/staleness lifecycle.
    pub lsp_diagnostics: Vec<Diagnostic>,
    /// LSP's per-document monotonically increasing text version.
    pub lsp_version: i32,
    /// Set only by a real buffer mutation; the app consumes it to send a
    /// `didChange` without rescanning full document contents every frame.
    pub lsp_sync_pending: bool,
    /// The file on disk was brought in line with the buffer (a save, a
    /// reload); the app consumes it to send a `didSave`.
    pub lsp_save_pending: bool,
    /// The user asked for the file to be formatted, or saved it with
    /// `SaveOptions::format_on_save` on; the app starts the formatter.
    pub format_request: Option<FormatRequest>,
    /// By linter, what mends all it can of the file (`fg_extension::Linter::fix_all`).
    pub lint_fixers: Vec<(String, fg_extension::CommandSpec)>,
    /// Per-line added/removed/modified marks from an externally-run `git
    /// diff` (`fg_core::git_diff_hunks`, `PLAN.md` Track 9 Phase 1) — a
    /// batch result refreshed wholesale on open/save/reload, the same
    /// lifecycle `analyzer_diagnostics` already has and
    /// for the same reason: recomputing it on every reparse would be both
    /// wasteful (a `git diff` shells out; a keystroke shouldn't pay for
    /// that) and wrong (it needs to reflect the *last saved* state versus
    /// git's index, not whatever's mid-edit in `buffer` right now).
    pub diff_hunks: Vec<DiffHunk>,
    /// One `BlameLine` per line of the file, from an externally-run `git
    /// blame --porcelain` (`fg_core::git_blame`, `PLAN.md` Track 9 Phase
    /// 2) — dense and index-aligned with `buffer`'s own lines, refreshed on
    /// the same open/save/reload lifecycle as `diff_hunks` (fetched
    /// alongside it, by the same background scan — see `panels::git_diff`),
    /// for the same reason: it reflects the last *saved* state versus git's
    /// history, not whatever's mid-edit right now. Empty for an untracked
    /// file, a file outside any repository, or before the first scan
    /// completes — the cursor-line annotation simply has nothing to show
    /// yet, not an error.
    pub blame: Vec<BlameLine>,
    /// Secondary Ctrl+D cursors/selections, as **char** (not byte) index
    /// ranges into `buffer`. An empty range is a bare caret. The primary
    /// cursor/selection remains owned by the editor widget's own state;
    /// this only tracks the extras layered on top of it.
    pub extra_selections: Vec<Range<usize>>,
    /// The indentation the file was written with (`crate::detect_indent`),
    /// learned when it was opened or reloaded, or `None` when its text shows
    /// none. The editor indents with this instead of the global setting
    /// unless that is turned off.
    pub detected_indent: Option<crate::DetectedIndent>,
    /// User-toggled "don't let me edit this by accident" flag — session-local
    /// only (not persisted; a fresh open always starts editable), same as
    /// `zen_mode`. Blocks every edit path in `widgets::editor::show`, not
    /// just direct typing; see that function's `strip_mutating_events`.
    pub read_only: bool,
    /// Whether a line of it is one that a debugger could pause at, as far as the
    /// text goes: not in what a server decompiled.
    pub takes_breakpoints: bool,
    /// The `syntax::FoldRange::marker_line`s currently collapsed — session-
    /// only, same as `read_only` (a fresh open always starts fully
    /// expanded). Membership, not the ranges themselves: `syntax::
    /// foldable_ranges` is cheap to recompute from the live tree every
    /// frame, so there's nothing here to keep in sync across edits — a
    /// marker line an edit has since made non-foldable (or moved) simply
    /// stops matching anything in that fresh list and quietly falls out of
    /// the collapsed set, rather than needing an explicit reconciliation
    /// pass (a deliberate first cut).
    pub folded_lines: HashSet<usize>,
    /// Per-line coverage from the last "Run with Coverage" (`PLAN.md`
    /// Track 13 Phase 1, Maven-only) — sparse, one entry per line JaCoCo
    /// itself reported instruction/branch data for, the same sparse-marks
    /// shape `diff_hunks` already established (unlike `blame`, which
    /// genuinely is dense). Empty until the first coverage run completes
    /// this session; replaced wholesale by the next run for every open
    /// document, including to empty for one no longer reported — the same
    /// "a fresh run's results always supersede the previous one" rule
    /// `analyzer_diagnostics`'s own apply-results already established.
    pub coverage_lines: Vec<LineCoverage>,
    /// The lines with a breakpoint (`PLAN.md` Track 23 Phase 2) and what each
    /// does. Every edit of the buffer moves them along
    /// (`crate::move_breakpoints`); `EditorState` keeps them while the file has
    /// no tab.
    pub breakpoints: crate::Breakpoints,
    /// The open project's own root, if this document lives under one — set
    /// by `EditorState::open_tab` right after `Document::open` (which has
    /// no project context of its own to draw on), not by `open` itself.
    /// `save` uses this to snapshot into `.foxgarden/history/` (`PLAN.md`
    /// Track 4 Phase 1); `None` both for a file opened with no project open
    /// at all and for one outside the current project's own root (e.g. via
    /// go-to-definition into a JDK/library source) — either way there's no
    /// sensible project-relative location to snapshot into, so `save`
    /// simply skips it.
    pub project_root: Option<PathBuf>,
}

impl Document {
    /// Opens `path`, asking `languages` what language it is.
    ///
    /// The registry is a parameter rather than something this function
    /// reaches for because a document's language is not knowledge the core
    /// has any more — it belongs to whichever extension contributed the
    /// language, and passing it in is what makes that visible at every
    /// call site instead of hidden behind a global (`PLAN.md` Track 24
    /// Phase 2). A file no registered extension claims opens perfectly
    /// normally with `language: None`, exactly as an unrecognized
    /// extension always did.
    pub fn open(path: PathBuf, languages: &Registry) -> Result<Self, OpenDocumentError> {
        // The side panel lets any file in the tree be clicked — including
        // build artifacts (`target/*.class`, jars) and binary assets, since
        // there's no ignore list — and doesn't guess from the extension
        // alone whether a file is text. Without this, a click on a large
        // binary would fall straight into `read_to_string` below: a full
        // read plus a whole-buffer UTF-8 validation pass, on the UI thread,
        // just to discover it isn't text. Sniffing a small prefix for a NUL
        // byte (the standard binary heuristic) rejects those files fast
        // instead of blocking on a multi-megabyte read.
        match looks_binary(&path) {
            Ok(true) => return Err(OpenDocumentError::Binary(path)),
            Ok(false) => {}
            Err(e) => return Err(OpenDocumentError::Io(path, e)),
        }

        let crate::FileText { text: contents, line_ending } = match crate::FileText::read(&path) {
            Ok(file) => file,
            Err(e) => return Err(OpenDocumentError::Io(path, e)),
        };
        let language = languages.language_of(&path, &contents).map(|registered| Language::new(registered.static_id));
        let buffer = Rope::from_str(&contents);
        let saved_buffer = buffer.clone();
        let detected_indent = crate::detect_indent(&contents);

        Ok(Document {
            path,
            buffer: buffer.into(),
            saved_buffer,
            line_ending,
            language,
            diagnostics: Vec::new(),
            analyzer_diagnostics: BTreeMap::new(),
            lint_fixes: Vec::new(),
            import_fixes: Vec::new(),
            is_linted: false,
            lsp_diagnostics: Vec::new(),
            lsp_version: 0,
            lsp_sync_pending: false,
            lsp_save_pending: false,
            format_request: None,
            lint_fixers: Vec::new(),
            diff_hunks: Vec::new(),
            blame: Vec::new(),
            extra_selections: Vec::new(),
            detected_indent,
            read_only: false,
            takes_breakpoints: true,
            folded_lines: HashSet::new(),
            coverage_lines: Vec::new(),
            breakpoints: crate::Breakpoints::new(),
            project_root: None,
        })
    }

    /// Everything known to be wrong with the file, each thing once: what an analyzer
    /// found and the language server says as well (TypeScript's compiler puts the
    /// error's number before the same words) is left to the server, which follows
    /// the edits.
    pub fn all_diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        let is_told_by_server = |found: &Diagnostic| {
            let says_it = |told: &Diagnostic| told.range.start == found.range.start && found.message.ends_with(&told.message);
            self.lsp_diagnostics.iter().any(says_it)
        };
        let analyzers = self.analyzer_diagnostics.values().flatten().filter(move |found| !is_told_by_server(found));
        self.diagnostics.iter().chain(analyzers).chain(&self.lsp_diagnostics)
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer != self.saved_buffer
    }

    /// Writes the buffer to disk **atomically** (`crate::write_atomically`):
    /// a crash or power loss mid-save leaves the previous contents fully
    /// intact rather than a truncated source file, which a plain
    /// `fs::write` (truncate, *then* write) cannot promise.
    ///
    /// When `options.trim_trailing_whitespace` is set, trailing whitespace is
    /// stripped from every line first, and `buffer` itself (not just the
    /// bytes written to disk) is updated to match — so the editor
    /// immediately shows what's actually on disk, and `is_dirty` (derived
    /// from `buffer != saved_buffer`) doesn't flip back to `true` right
    /// after a save because the two silently diverged. It's a setting
    /// (Settings > Trim Trailing Whitespace on Save) rather than
    /// unconditional because on an existing codebase that never had it, the
    /// first save of an otherwise-untouched file rewrites lines the user
    /// didn't edit, turning a one-line change into a noisy diff.
    ///
    /// When `options.insert_final_newline` is set, a non-empty buffer that
    /// does not end with a line break gets one, applied to `buffer` the same way.
    /// What is written has the file's own line breaks (`line_ending`).
    ///
    /// Also snapshots the saved content into `.foxgarden/history/`
    /// (`PLAN.md` Track 4 Phase 1) when `project_root` is set —
    /// best-effort: a snapshot failure (a read-only `.foxgarden/`, a full
    /// disk) is silently swallowed rather than failing the save itself,
    /// since the file having actually saved matters far more than its own
    /// history entry existing.
    pub fn save(&mut self, options: &SaveOptions) -> std::io::Result<()> {
        let original = self.buffer.to_string();
        // An extension's edit may have brought in some `\r\n`.
        let mut trimmed = crate::with_lf(original.clone());
        if options.trim_trailing_whitespace {
            trimmed = trim_trailing_whitespace_in(&trimmed);
        }
        if options.insert_final_newline && !trimmed.is_empty() && !trimmed.ends_with('\n') {
            trimmed.push('\n');
        }
        if trimmed != original {
            self.lsp_version += 1;
            self.lsp_sync_pending = true;
            self.buffer.replace(Rope::from_str(&trimmed));
        }
        crate::write_atomically(&self.path, self.line_ending.written(&trimmed).as_bytes())?;
        if let Some(project_root) = &self.project_root {
            let _ = crate::file_history::write_snapshot(project_root, &self.path, &trimmed);
        }
        self.saved_buffer = self.buffer.rope().clone();
        self.lsp_save_pending = true;
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// What a save normalizes before writing, all user settings (Settings menu).
/// `Document::save` applies the first two, both on by default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveOptions {
    pub trim_trailing_whitespace: bool,
    pub insert_final_newline: bool,
    /// The ids of the extensions' save actions the user has on
    /// (`fg_extension::SaveActionContribution`). `Document::save` ignores
    /// them: the editor applies them first, since their edits come from the
    /// file's syntax tree.
    pub save_actions: Vec<String>,
    /// Whether a file the user saves is formatted too, and saved again when
    /// that changed it. Off until asked for: it rewrites whole files.
    /// `Document::save` ignores it as well, since a formatter takes a while.
    pub format_on_save: bool,
}

/// A change that makes a problem go away, a linter's or a wrong import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedFix {
    /// Where the problem is, in bytes, as the edits are.
    pub at: Range<usize>,
    pub title: String,
    pub edits: Vec<fg_extension::SaveEdit>,
    /// Whether fixing the whole file does it too (`fg_extension::LintFix`).
    pub is_automatic: bool,
}

/// Why a file is to be formatted (`Document::format_request`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatRequest {
    /// The user asked for it: what comes of it stays unsaved, and why nothing
    /// does is told.
    Asked,
    /// The same for these lines alone: the first and the last of each part,
    /// 0-based, in their order and apart from one another.
    Selection(Vec<(usize, usize)>),
    /// Not laid out, but mended by a linter (`Document::lint_fixers`).
    Fixes(fg_extension::CommandSpec),
    /// It was just saved.
    Saved,
}

impl Default for SaveOptions {
    fn default() -> Self {
        Self {
            trim_trailing_whitespace: true,
            insert_final_newline: true,
            save_actions: Vec::new(),
            format_on_save: false,
        }
    }
}

/// Strips trailing spaces/tabs from every line, preserving line count and
/// whether the text ends with a trailing newline.
fn trim_trailing_whitespace_in(text: &str) -> String {
    text.split('\n')
        .map(|line| line.trim_end_matches([' ', '\t']))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Reads only the first `SNIFF_LEN` bytes of `path` and checks for a NUL
/// byte. Deliberately a prefix, not the whole file: the point is to bound
/// the cost of rejecting a binary to a few KB instead of its full size.
fn looks_binary(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;

    const SNIFF_LEN: usize = 8192;

    let mut file = std::fs::File::open(path)?;
    let mut buf = [0u8; SNIFF_LEN];
    let read = file.read(&mut buf)?;
    Ok(buf[..read].contains(&0))
}

#[cfg(test)]
#[path = "document_test.rs"]
mod document_test;
