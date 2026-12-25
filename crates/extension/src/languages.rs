//! What an extension declares of a language: its files, its comments, its
//! grammar.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use tree_sitter_language::LanguageFn;

use super::LanguageId;

/// Everything the core needs to recognize a file as belonging to a
/// language, with no knowledge of which language it is.
///
/// Replaces what `fg_core::Language` hardcodes today: its `from_extension`
/// map, its `display_name`, and its `from_filename` special case. That
/// last one is why `filename_patterns` exists at all — a bare `Dockerfile`
/// has no extension to key off, and real projects write it as
/// `Dockerfile`, `Dockerfile.dev` and `dev.Dockerfile` interchangeably, so
/// extension matching alone cannot recognize it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageContribution {
    pub id: LanguageId,
    /// How the language is named in the UI — the status bar's language
    /// indicator. Kept separate from `id` so that renaming what users see
    /// never silently changes the key other contributions match on.
    pub display_name: String,
    /// Extensions with no leading dot, lowercase: `["yml", "yaml"]`.
    pub file_extensions: Vec<String>,
    /// Whole-filename patterns, for files an extension cannot identify.
    pub filename_patterns: Vec<FilenamePattern>,
    /// How a line is commented out in this language (Ctrl+/). Both empty
    /// means the language has no comments (plain JSON), and Ctrl+/ does
    /// nothing in its files.
    pub comments: CommentTokens,
}

/// A language's comment delimiters. Ctrl+/ prefers `line`; a language with
/// only `block` (HTML, CSS, XML) gets each touched line wrapped on its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentTokens {
    /// The line comment marker, with no trailing space: `//`, `#`.
    pub line: Option<String>,
    /// The block comment's opening and closing markers: `("/*", "*/")`.
    pub block: Option<(String, String)>,
}

impl CommentTokens {
    pub fn line(marker: &str) -> Self {
        Self { line: Some(marker.to_string()), block: None }
    }

    pub fn block(open: &str, close: &str) -> Self {
        Self { line: None, block: Some((open.to_string(), close.to_string())) }
    }

    /// `//` line comments and `/* */` blocks, the C family's pair.
    pub fn c_style() -> Self {
        Self { line: Some("//".to_string()), block: Some(("/*".to_string(), "*/".to_string())) }
    }
}

/// A whole-filename match, for languages whose files may carry no usable
/// extension. Case-insensitive on `stem`, because a lowercase `dockerfile`
/// is common on case-sensitive filesystems, but never on the surrounding
/// free text: a stage suffix like `.dev` is user-chosen, not a keyword.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilenamePattern {
    /// The filename is exactly `stem`.
    Exact { stem: String },
    /// `stem`, or `stem.<anything>`, or `<anything>.stem` — the three
    /// spellings real Dockerfiles appear as.
    StemWithAffix { stem: String },
    /// `stem.extension`, or `stem.<anything>.extension`: `tsconfig.json` and
    /// `tsconfig.app.json`, which hold another language than the other files of
    /// that extension.
    Named { stem: String, extension: String },
    /// Every file with this extension right inside a folder of this name:
    /// `.vscode/launch.json`.
    InFolder { folder: String, extension: String },
}

impl FilenamePattern {
    /// Whether the pattern says what a file is although its extension already
    /// says it is something else. The others are for names whose extension says
    /// nothing.
    pub fn goes_before_the_extension(&self) -> bool {
        matches!(self, Self::Named { .. } | Self::InFolder { .. })
    }

    /// Whether the file at `path` matches: by its name alone, but for
    /// [`Self::InFolder`].
    pub fn matches(&self, path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        let Some(filename) = path.file_name().and_then(|name| name.to_str()) else { return false };
        let lower = filename.to_lowercase();
        match self {
            Self::Exact { stem } => lower == stem.to_lowercase(),
            Self::StemWithAffix { stem } => {
                let stem = stem.to_lowercase();
                lower == stem
                    || lower.starts_with(&format!("{stem}."))
                    || lower.ends_with(&format!(".{stem}"))
            }
            Self::Named { stem, extension } => {
                let Some(name) = lower.strip_suffix(&format!(".{extension}")) else { return false };
                name.strip_prefix(stem.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            }
            Self::InFolder { folder, extension } => {
                lower.ends_with(&format!(".{extension}"))
                    && path.parent().and_then(Path::file_name).is_some_and(|parent| parent == folder.as_str())
            }
        }
    }
}

/// A tree-sitter grammar plus the highlight query that goes with it.
///
/// Carries its own `highlight_query` rather than leaving it to a separate
/// contribution because a query is written against one specific grammar's
/// node names and is meaningless apart from it — splitting them would
/// invite pairing a query with a grammar it cannot compile against.
#[derive(Debug, Clone)]
pub struct GrammarContribution {
    pub language_id: LanguageId,
    pub source: GrammarSource,
    /// Tree-sitter query source (`.scm`). `None` means the language parses
    /// but paints unhighlighted, which is already how this codebase treats
    /// a file with no grammar at all.
    pub highlight_query: Option<String>,
    /// Which of this grammar's node kinds mean what to the editor. Travels
    /// with the grammar for the same reason the query does: a node name is
    /// one grammar's vocabulary and means nothing against another's.
    pub node_kinds: NodeKinds,
}

/// The node kinds an editor feature needs to name, per grammar.
///
/// Every field defaults to empty, and empty means "this feature is a no-op
/// for this language" — which is exactly how the core treated a language it
/// had no entry for when these lists were hardcoded. A new grammar is
/// therefore never *wrong* here, only quiet, until its author fills it in
/// against the grammar's own `node-types.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeKinds {
    /// Declarations whose header line sticky scroll pins while their body
    /// scrolls underneath. Declarations only, not control flow — matching
    /// what mainstream editors pin by default.
    pub scopes: Vec<String>,
    /// Nodes whose body collapses when folded: the *bodies* and block
    /// comments, not the declarations in `scopes`, since folding hides what
    /// sits between the delimiters and leaves the opening line (where the
    /// fold marker is) visible.
    pub foldable: Vec<String>,
    /// The node kind one import statement is, for folding an import block
    /// as a unit. `None` disables that.
    pub import: Option<String>,
}

/// Where a grammar's parser comes from.
///
/// Both arms are real and both are needed: Phase 3 moves today's grammars
/// off `Builtin` and onto `SharedLibrary`, but `Builtin` does not go away,
/// because an extension compiled into the binary (which is every extension
/// in Phase A) has no reason to pay for a runtime load.
#[derive(Clone)]
pub enum GrammarSource {
    /// Linked into the binary, as every grammar is today.
    Builtin(LanguageFn),
    /// Loaded at runtime from a shared library exporting `symbol`.
    ///
    /// Verified workable against the pinned tree-sitter before this API
    /// was written — see `PLAN.md` Track 24 Checkpoint 0 for the spike,
    /// its measured 150µs load cost, and the two constraints it surfaced:
    /// the loaded library must outlive every tree parsed with it (so
    /// unloading is not supported), and a grammar's ABI version must be
    /// checked against this build's accepted range rather than assumed.
    SharedLibrary { path: PathBuf, symbol: String },
}

impl std::fmt::Debug for GrammarSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // `LanguageFn` is a bare function pointer with no useful
            // representation, so naming the arm is all this can honestly say.
            Self::Builtin(_) => f.write_str("Builtin(..)"),
            Self::SharedLibrary { path, symbol } => f
                .debug_struct("SharedLibrary")
                .field("path", path)
                .field("symbol", symbol)
                .finish(),
        }
    }
}

/// Where a language's files embed other languages, as a tree-sitter query over
/// the language's own grammar.
///
/// A pattern captures the embedded text as `@injection.content` and names the
/// language it is written in with `(#set! injection.language "css")`, where
/// the name is a registered language id. A pattern may test the surrounding
/// nodes with the usual predicates (`#eq?`, `#any-of?`). Of several patterns
/// that capture the same text, the last wins, so a general pattern goes first
/// and the specific ones after it. A name nobody registered injects nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectionContribution {
    /// The language whose files hold the embedded text — the one the query is
    /// written against.
    pub language_id: LanguageId,
    pub query: String,
}

/// The icon drawn beside the files of one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIcon {
    pub language_id: LanguageId,
    /// A Nerd Fonts codepoint: the app embeds that symbols font, so the glyph
    /// looks the same on every machine.
    pub glyph: char,
}

/// Everything a registry knows about one registered language, gathered
/// from however many extensions contributed parts of it.
#[derive(Debug)]
pub struct RegisteredLanguage {
    pub language: LanguageContribution,
    /// The language's id, leaked so it lasts the process.
    ///
    /// This is what lets a `Language` handle stay `Copy` while the set of
    /// languages is open — the same bargain grammars already make (a
    /// loaded grammar's library must outlive every tree parsed with it, so
    /// nothing registered is ever unregistered). Leaking here is bounded
    /// by the number of registered languages, not by anything a user does.
    pub static_id: &'static str,
    /// Which extension contributed the language itself — the one to name
    /// in an error, and eventually the one to disable.
    pub extension_id: String,
    pub grammar: Option<GrammarContribution>,
    /// Which extension contributed `grammar`. Not necessarily
    /// `extension_id`: one extension may supply the grammar for a language
    /// another declared, and a grammar that fails to load has to be blamed
    /// on the extension that shipped it.
    pub grammar_extension_id: Option<String>,
}

/// Lookup index from a file extension or filename to a language id.
#[derive(Debug, Default)]
pub(crate) struct LanguageIndex {
    by_extension: HashMap<String, LanguageId>,
    by_pattern: Vec<(FilenamePattern, LanguageId)>,
}

impl LanguageIndex {
    pub(crate) fn insert(&mut self, language: &LanguageContribution) {
        for ext in &language.file_extensions {
            self.by_extension.insert(ext.to_lowercase(), language.id.clone());
        }
        for pattern in &language.filename_patterns {
            self.by_pattern.push((pattern.clone(), language.id.clone()));
        }
    }

    pub(crate) fn by_extension(&self, ext: &str) -> Option<&LanguageId> {
        self.by_extension.get(&ext.to_lowercase())
    }

    pub(crate) fn by_filename(&self, filename: &str) -> Option<&LanguageId> {
        self.by_pattern
            .iter()
            .find(|(pattern, _)| pattern.matches(filename))
            .map(|(_, id)| id)
    }

    /// The language of a file whose extension is another one's.
    pub(crate) fn despite_its_extension(&self, path: &Path) -> Option<&LanguageId> {
        self.by_pattern
            .iter()
            .find(|(pattern, _)| pattern.goes_before_the_extension() && pattern.matches(path))
            .map(|(_, id)| id)
    }
}
