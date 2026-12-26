//! `PLAN.md` Track 24 Phase 6: a file's runnable entry points, found by
//! whichever extension owns the language rather than by a `match` here.
//!
//! What this replaces is a Java/Kotlin-shaped analysis in this crate — the
//! `public static void main(String[])` signature check, the package +
//! nested-class qualification rules, and the `…Kt` name a Kotlin top-level
//! `main` compiles into. None of that is a general editor concern; what is
//! general is "ask whoever owns this language where its entry points are,
//! and put a ▶ on those lines".
//!
//! Asks the extensions `providers` holds, installed beside the grammars.
//!
//! The extension is handed the tree the editor already parsed, never asked
//! to parse the file itself: this runs again on every edit, and a second
//! full parse per keystroke is exactly the kind of cost this editor exists
//! not to pay.

use std::sync::Arc;

use fg_core::Language;
use fg_extension::{RunKind, RunTarget};
use tree_sitter::Tree;

/// One entry point plus the extension that reported it. The entry point is
/// written in that extension's own notation, so launching it has to go
/// through a build tool the same extension owns — another extension's tool
/// claiming the project directory is no reason to think it can read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMarker {
    pub extension_id: Arc<str>,
    pub target: RunTarget,
}

/// Every runnable entry point and test in `source`, in source order — the lines
/// the editor's run gutter marks.
///
/// `file` is the file's path, which some toolchains need to name what a file
/// compiles into or to run it. An extension that
/// does not own `language` contributes nothing, so a language nobody claims
/// simply has no run markers, exactly as before.
pub fn main_entries(tree: &Tree, source: &str, language: Language, file: &std::path::Path) -> Vec<RunMarker> {
    crate::providers::providers()
        .extensions
        .iter()
        .flat_map(|extension| {
            extension
                .run_targets(language.id(), tree, source, file)
                .into_iter()
                .map(|target| RunMarker {
                    extension_id: extension.id.clone(),
                    target,
                })
        })
        .collect()
}

/// The tasks that `file`, one of a build's own, declares in its text `source`,
/// from every installed extension, one for each line. A file no language is known
/// for has them too. Reads the text only.
pub fn task_markers(source: &str, file: &std::path::Path) -> Vec<RunMarker> {
    let mut found: Vec<RunMarker> = Vec::new();
    for extension in &crate::providers::providers().extensions {
        for target in extension.task_targets(file, source) {
            if !found.iter().any(|marker| marker.target.line == target.line) {
                found.push(RunMarker { extension_id: extension.id.clone(), target });
            }
        }
    }
    found
}

/// A marker that runs every test in `file`, for a tab's "Run Tests in File":
/// the first extension whose markers in the file it can cover with one filter
/// (`Extension::file_test_filter`). `None` when the file has no tests.
///
/// Walks the tree like [`main_entries`], so it is asked when the menu is
/// opened, never per frame.
pub fn file_test_marker(tree: &Tree, source: &str, language: Language, file: &std::path::Path) -> Option<RunMarker> {
    crate::providers::providers().extensions.iter().find_map(|extension| {
        let targets = extension.run_targets(language.id(), tree, source, file);
        if !targets.iter().any(|target| target.kind != RunKind::Main) {
            return None;
        }
        let filter = extension.file_test_filter(file, &targets)?;
        let label = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Some(RunMarker {
            extension_id: extension.id.clone(),
            target: RunTarget { line: 0, kind: RunKind::Test, entry_point: filter, label },
        })
    })
}

#[cfg(test)]
#[path = "run_targets_test.rs"]
mod run_targets_test;
