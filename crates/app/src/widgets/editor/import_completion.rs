//! Annotation completion + auto-import: typing `@` in a file offers the
//! annotations an extension knows (`@Component`, `@Autowired`, ...);
//! accepting one inserts the annotation and, if the file doesn't already
//! import it, the `import` edit the extension computes
//! (`syntax::import_edit`). Which names are offered and what an import looks
//! like are the extension's; this module only turns them into completion
//! items and splices the edit.

use std::path::Path;

use fg_core::Language;
use syntax::{ImportEdit, Scope, Tree, annotation_candidates, annotation_meant, import_edit};

use super::completion::{CompletionItem, CompletionKind};

/// Every annotation an extension offers for `language`, as completion
/// candidates — unfiltered, same "let `CompletionState::visible`'s own prefix
/// filter narrow it" shape every other candidate source in this codebase
/// already uses. `detail` shows the annotation's own import path, so the
/// popup doubles as a reminder of which package it comes from before
/// accepting. Empty when the language has none, so no popup opens.
pub(super) fn import_candidates(language: Language) -> Vec<CompletionItem> {
    annotation_candidates(language)
        .into_iter()
        .map(|candidate| CompletionItem {
            label: candidate.name,
            kind: CompletionKind::Annotation,
            detail: Some(candidate.qualified_name.clone()),
            has_params: false,
            is_common: false,
            lambda: None,
            import: Some(candidate.qualified_name),
            written: None,
        })
        .collect()
}

/// Combines `insert_completion`'s own single-span replacement
/// (`completed_text`/`cursor_after_label`, already computed by the
/// caller from the *pre*-completion `old_text`/`tree`) with the accepted
/// `item`'s own import, if it needs one — one final text and cursor
/// position. Splicing the import's byte (computed against `old_text`'s own
/// coordinates) directly into `completed_text` is only valid because every
/// byte of `completed_text` before `anchor_byte` is still identical to
/// `old_text` (the completion's own edit only ever touches
/// `[anchor_byte..cursor_byte)`) — guarded explicitly rather than assumed:
/// an import that would sort *after* `anchor_byte` (not a normal file shape —
/// imports always precede where an annotation gets typed) skips the import
/// rather than risk splicing into already-edited text.
pub(super) fn apply_with_import(
    old_text: &str,
    tree: &Tree,
    language: Language,
    item: &CompletionItem,
    anchor_byte: usize,
    completed_text: String,
    cursor_after_label: usize,
) -> (String, usize) {
    let Some(qualified_name) = item.import.as_deref() else {
        return (completed_text, cursor_after_label);
    };
    let Some(edit) = import_edit(tree, old_text, language, qualified_name) else {
        return (completed_text, cursor_after_label);
    };
    if edit.byte > anchor_byte {
        return (completed_text, cursor_after_label);
    }

    let mut final_text = completed_text;
    final_text.insert_str(edit.byte, &edit.text);
    let cursor_shift = edit.text.chars().count();
    (final_text, cursor_after_label + cursor_shift)
}

/// The import of the annotation whose name was typed in full and ends at
/// `name_end` in `text`, the file at `path`: typing `(`, a space or a new line
/// after it passes the popup by. `None` when nothing is to be imported, or
/// when it is not certain what: a file beside this one has that name, or
/// several annotations do and the extension cannot tell which one is meant.
pub(super) fn import_of_typed_annotation(
    text: &str,
    tree: &Tree,
    language: Language,
    path: &Path,
    name_end: usize,
) -> Option<ImportEdit> {
    let before = &text[..name_end];
    let name = &before[before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_').len()..];
    let at = (name_end - name.len()).checked_sub(1)?;
    if name.is_empty() || text.as_bytes()[at] != b'@' {
        return None;
    }
    let mut named = annotation_candidates(language).into_iter().filter(|candidate| candidate.name == name);
    let candidate = match (named.next()?, named.next()) {
        (only, None) => only,
        (_, Some(_)) => annotation_meant(text, language, at)?,
    };
    let declared_beside = path.with_file_name(name).with_extension(path.extension()?).exists();
    if declared_beside || in_comment_or_string(text, tree, language, at) {
        return None;
    }
    import_edit(tree, text, language, &candidate.qualified_name).filter(|edit| edit.byte <= at)
}

/// Whether the character at `byte` is part of a comment or a string: an `@`
/// there starts no annotation.
pub(super) fn in_comment_or_string(text: &str, tree: &Tree, language: Language, byte: usize) -> bool {
    syntax::highlight_spans(tree, text, language).iter().any(|(range, scope)| {
        range.contains(&byte) && matches!(scope, Scope::Comment | Scope::DocComment | Scope::String)
    })
}
