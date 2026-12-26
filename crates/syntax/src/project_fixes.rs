//! Changes to the project's own files (a missing dependency added to its build
//! file) that answer an error in a source file, from whichever extension knows
//! the project's build.

use std::path::Path;

use fg_core::Language;
use fg_extension::{FetchText, LibrarySearch, ProjectFix};

use crate::providers::providers;

/// What every installed extension offers for the error at `byte` in `file`,
/// whose text is `source`. May read a build file: ask when the caret reaches
/// the error, not per frame.
pub fn project_fixes(language: Language, project_root: &Path, file: &Path, source: &str, byte: usize) -> Vec<ProjectFix> {
    providers()
        .extensions
        .iter()
        .flat_map(|extension| extension.project_fixes(language.id(), project_root, file, source, byte))
        .collect()
}

/// A search for the library of the name at `byte`, of the first extension that
/// has one.
pub fn library_search(language: Language, project_root: &Path, file: &Path, source: &str, byte: usize) -> Option<LibrarySearch> {
    let providers = providers();
    let mut extensions = providers.extensions.iter();
    extensions.find_map(|extension| extension.library_search(language.id(), project_root, file, source, byte))
}

/// Runs `search`. Uses the network through `fetch`, so not for the UI thread.
pub fn found_libraries(search: &LibrarySearch, fetch: &FetchText) -> Result<Vec<ProjectFix>, String> {
    for extension in &providers().extensions {
        let found = extension.found_libraries(search, fetch)?;
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

/// `text`, the current text of `fix.file`, with `fix` applied; `None` when it
/// no longer applies.
pub fn apply_project_fix(fix: &ProjectFix, text: &str) -> Option<String> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.apply_project_fix(fix, text))
}
