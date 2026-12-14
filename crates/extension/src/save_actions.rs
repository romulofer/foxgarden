//! `PLAN.md` Backlog "TypeScript `;` on save": changes an extension makes to a
//! file just before it is written, each one a setting the user turns on or off.
//!
//! What to change is a language's own style rule (JavaScript's optional
//! semicolons), so the extension answers from the file's syntax tree with
//! byte-range edits and the editor applies them; it never writes the file
//! itself, so the save, its undo step and the caret stay the editor's.

use crate::{LanguageId, LocalizedText};

/// One change offered on save, listed under Settings with a checkbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveActionContribution {
    /// Stable id, also the setting's stored key. Unique across extensions.
    pub id: String,
    /// The languages whose files it is asked about; a file in any other
    /// language is never parsed for it.
    pub language_ids: Vec<LanguageId>,
    /// What the Settings checkbox says, in as many languages as the extension
    /// translated it into.
    pub label: Vec<LocalizedText>,
    /// Whether it is on before the user has touched the checkbox.
    pub enabled_by_default: bool,
}

impl SaveActionContribution {
    /// The label in `language_tag` (`"pt-BR"`), else the first one, else the
    /// id: an untranslated label beats an empty checkbox.
    pub fn label(&self, language_tag: &str) -> &str {
        LocalizedText::pick(&self.label, language_tag).unwrap_or(&self.id)
    }
}

/// Replace bytes `start..end` of the file as it is now with `text`
/// (`start == end` inserts). The edits of one answer never overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveEdit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

impl SaveEdit {
    pub fn insert(byte: usize, text: &str) -> Self {
        Self {
            start: byte,
            end: byte,
            text: text.to_string(),
        }
    }
}

/// `source` with `edits` applied. Several inserts at one byte keep their
/// order. `None` when an edit is out of range, overlaps another or splits a
/// character: an extension's mistake must not corrupt the file being saved.
pub fn apply_save_edits(source: &str, edits: &[SaveEdit]) -> Option<String> {
    let mut ordered: Vec<&SaveEdit> = edits.iter().collect();
    ordered.sort_by_key(|edit| (edit.start, edit.end));
    let mut out = String::with_capacity(source.len() + edits.iter().map(|e| e.text.len()).sum::<usize>());
    let mut copied = 0;
    for edit in ordered {
        if edit.start < copied
            || edit.end < edit.start
            || !source.is_char_boundary(edit.start)
            || !source.is_char_boundary(edit.end)
            || edit.end > source.len()
        {
            return None;
        }
        out.push_str(&source[copied..edit.start]);
        out.push_str(&edit.text);
        copied = edit.end;
    }
    out.push_str(&source[copied..]);
    Some(out)
}

#[cfg(test)]
#[path = "save_actions_test.rs"]
mod save_actions_test;
