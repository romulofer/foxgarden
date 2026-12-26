//! Completion and tag closing where a language's own structure decides:
//! markup, and names spelled with `-`. Same dispatch rule as `code_model`:
//! handing over the tree the caller already parsed, first extension that
//! answers wins.

use fg_core::Language;
use fg_extension::emmet::Abbreviation;
use fg_extension::{AttributeQuotes, CompletionSite, MarkupNames, TagClose};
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

/// The names that fit at a completion site of markup.
pub fn markup_names(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<MarkupNames> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.markup_names(language.id(), tree, source, byte))
}

/// The Emmet abbreviation that ends at `byte`.
pub fn abbreviation(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<Abbreviation> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.abbreviation(language.id(), tree, source, byte))
}

/// What the completion item accepted right before `byte` needs behind it.
pub fn completion_tail(source: &str, language: Language, byte: usize) -> Option<&'static str> {
    providers().extensions.iter().find_map(|extension| extension.completion_tail(language.id(), source, byte))
}

/// The quotes the attribute whose `=` was just typed before `byte` takes.
pub fn attribute_quotes(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<AttributeQuotes> {
    providers()
        .extensions
        .iter()
        .find_map(|extension| extension.attribute_quotes(language.id(), tree, source, byte))
}

#[cfg(test)]
#[path = "markup_test.rs"]
mod markup_test;
