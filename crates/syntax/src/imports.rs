//! `PLAN.md` Track 24 Phase 6: annotation completion and the `import` that
//! makes an accepted annotation resolve, answered by whichever extension
//! owns the language.
//!
//! Which names an `@` offers, how an import statement is spelled and where
//! it goes among a file's existing ones are all a language's own rules, so
//! the core only asks. Same dispatch rule as `code_model`: handing over the
//! tree the caller already parsed, first extension that answers wins.

use std::path::Path;

use fg_core::Language;
use fg_extension::{DocStub, ImportCandidate, ImportEdit, ModulePathSite, ModulePathTargets};
use tree_sitter::Tree;

use crate::providers::providers;

/// The annotations offered after an `@` in a `language` file. Empty when no
/// extension has any, which is how the editor decides not to open a popup.
pub fn annotation_candidates(language: Language) -> Vec<ImportCandidate> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.annotation_candidates(language.id()))
        .find(|candidates| !candidates.is_empty())
        .unwrap_or_default()
}

/// Which of several candidates of one name the annotation whose `@` is at the
/// byte `at` of `source` is. `None` when how it is written does not tell.
pub fn annotation_meant(source: &str, language: Language, at: usize) -> Option<ImportCandidate> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.annotation_meant(language.id(), source, at))
}

/// The edit that makes `qualified_name` resolve in `source`. `None` when it
/// already does, and for languages no extension imports for.
pub fn import_edit(tree: &Tree, source: &str, language: Language, qualified_name: &str) -> Option<ImportEdit> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.import_edit(language.id(), tree, source, qualified_name))
}

/// A documentation-comment skeleton for the declaration at `byte`. `None`
/// when there is nothing to document there, or it already is documented.
pub fn doc_stub(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<DocStub> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.doc_stub(language.id(), tree, source, byte))
}

/// The file-naming path string (an import's specifier) the caret at `byte`
/// is inside, with the language it is written in: the file's, or that of a
/// script or style sheet embedded in it. `None` anywhere else.
pub fn module_path_site(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<(ModulePathSite, Language)> {
    let site = |tree: &Tree, language: Language| {
        providers()
            .extensions
            .iter()
            .find_map(|extension| extension.module_path_site(language.id(), tree, source, byte))
            .map(|site| (site, language))
    };
    site(tree, language).or_else(|| {
        // A caret at the end of an embedded text is still in it.
        let around = byte.saturating_sub(1)..(byte + 1).min(source.len());
        let embedded = crate::injection::embedded_trees(tree, source, language, around);
        embedded.iter().find_map(|(tree, language)| site(tree, *language))
    })
}

/// What a module path in `file` may go on with after `typed`, which is empty or
/// ends with a `/`, besides the files a relative one points to. Every extension
/// is asked: a framework has modules of its own in a language it does not own.
pub fn module_path_targets(language: Language, file: &Path, typed: &str) -> ModulePathTargets {
    let mut all = ModulePathTargets::default();
    for extension in &providers().extensions {
        let targets = extension.module_path_targets(language.id(), file, typed);
        all.names.extend(targets.names);
        all.folders.extend(targets.folders);
    }
    all
}

#[cfg(test)]
#[path = "imports_test.rs"]
mod imports_test;
