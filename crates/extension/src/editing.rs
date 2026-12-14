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
    /// package rather than a file (JavaScript's `'react'`), so only those
    /// two are completed. A stylesheet's `"base.css"` is relative to it.
    pub bare_names_are_packages: bool,
}
