//! `PLAN.md` Track 24 Phase 6: what a language contributes to typing in it —
//! the live templates and keywords word completion offers.
//!
//! A snippet's trigger and expansion are a language's own idiom (`sout` is
//! `System.out.println(…)` in Java and `println(…)` in Kotlin), as is the
//! list of words reserved in it, so neither belongs in the editor.

/// One live template: type `trigger`, press Tab with nothing selected, get
/// `body` in its place. `${cursor}` in `body` marks where the caret lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub trigger: String,
    pub body: String,
}

impl Snippet {
    pub fn new(trigger: &str, body: &str) -> Self {
        Self {
            trigger: trigger.to_string(),
            body: body.to_string(),
        }
    }
}

/// Where completions are asked for (`Extension::completions`).
#[derive(Debug, Clone, Copy)]
pub struct CompletionQuestion<'a> {
    pub language_id: &'a str,
    pub file: &'a std::path::Path,
    /// The file's text as it is in the editor.
    pub source: &'a str,
    /// The caret, in bytes of `source`: the end of the word being typed.
    pub byte: usize,
}

/// One word an extension offers. What was typed of it is told by the editor,
/// which leaves out those that do not match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedCompletion {
    pub label: String,
    /// Shown beside it: a signature, a type.
    pub detail: Option<String>,
    /// What goes in, where that is not `label`. On one line.
    pub written: Option<String>,
    pub kind: OfferedKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OfferedKind {
    /// Goes in with its parentheses.
    Function,
    Field,
    Keyword,
    #[default]
    Word,
}

/// A string that names another file by its path, with the caret inside it:
/// the `'../models'` of `import { Task } from '../models'`, or a stylesheet's
/// `@import "./base.css"`. Completion lists the folder the typed part points
/// to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePathSite {
    /// The byte range of the string's text, without its quotes.
    pub content: std::ops::Range<usize>,
    /// File extensions such a path leaves out (`.ts`, so `task.ts` is
    /// offered as `task`). Longer ones first: `.d.ts` before `.ts`.
    pub implied_extensions: Vec<String>,
    /// Whether a path that starts with neither `./` nor `../` names a
    /// package rather than a file (JavaScript's `'react'`), so it is
    /// `Extension::module_path_targets` that says what it may be. A
    /// stylesheet's `"base.css"` is relative to it.
    pub bare_names_are_packages: bool,
}

/// What a module path that is not relative to its file may go on with, after
/// the last `/` typed: the packages of the project, and what its
/// configuration gives a name of its own (TypeScript's `"@/*": ["src/*"]`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModulePathTargets {
    pub names: Vec<ModulePathName>,
    /// Folders whose entries may come next.
    pub folders: Vec<ModulePathFolder>,
}

/// A name known without looking in a folder: `react`, `@/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePathName {
    /// Ends with a `/` where more has to follow.
    pub text: String,
    /// Shown beside it: a package's version, the folder a name stands for.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePathFolder {
    pub path: std::path::PathBuf,
    /// What the names of its files have to end with, which the path then
    /// leaves out. `None` where they are written as those of a relative path.
    pub ending: Option<String>,
}

/// Where the caret is, for a language whose completion the plain word rule
/// does not fit: markup, where one character is enough to complete a tag or
/// an attribute, and names spelled with `-`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompletionSite {
    /// The byte the name being typed starts at: the caret itself when
    /// nothing is typed yet.
    pub word_start: usize,
    /// Whether only the language server's answer makes sense here (a tag,
    /// an attribute or its value), asked for from the first character. When
    /// false the usual rule applies, with the buffer's words.
    pub server_only: bool,
}

/// A name that fits where markup is being typed, known without a language
/// server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkupName {
    pub label: String,
    pub detail: Option<String>,
    /// What goes in where that is not the label, `${cursor}` where the caret
    /// goes: `class="${cursor}"`.
    pub written: Option<String>,
}

/// The names that fit at a [`CompletionSite`] of markup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkupNames {
    pub names: Vec<MarkupName>,
    /// Whether they are listed beside the language server's, which does not
    /// know them. Otherwise only where no server runs.
    pub beside_server: bool,
}

/// What an attribute gets once its `=` is typed: quotes around the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributeQuotes {
    /// Whether the value may be code instead, in the place of the quotes:
    /// `onClick={...}`.
    pub or_braces: bool,
}

/// What closes a tag once the character before the caret is typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagClose {
    /// The bytes replaced: empty at the caret for a plain insertion, wider
    /// when what was typed repeats an end tag already there.
    pub range: std::ops::Range<usize>,
    pub text: String,
    /// The byte the caret goes to, in the edited text.
    pub caret: usize,
}
