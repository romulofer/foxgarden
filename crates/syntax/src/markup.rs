//! Completion and tag closing where a language's own structure decides:
//! markup, and names spelled with `-`. Same dispatch rule as `code_model`:
//! handing over the tree the caller already parsed, first extension that
//! answers wins.

use fg_core::Language;
use fg_extension::{CompletionSite, TagClose};
use tree_sitter::Tree;

use crate::providers::providers;

/// How completion works at `byte`. `None` where the plain word rule fits.
pub fn completion_site(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<CompletionSite> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.completion_site(language.id(), tree, source, byte))
}

/// What closes the tag left open at `byte`, right after a typed `>` or `/`.
pub fn closing_tag(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<TagClose> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.closing_tag(language.id(), tree, source, byte))
}

#[cfg(test)]
#[path = "markup_test.rs"]
mod markup_test;
