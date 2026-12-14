//! The changes extensions make to a file just before it is saved
//! (`fg_extension::SaveActionContribution`), answered by whichever extension
//! owns each action. Same dispatch rule as `imports`: ask every extension,
//! the one that owns the action answers.

use fg_core::Language;

use crate::IncrementalParser;
use crate::providers::providers;

/// `source` with the edits of every action in `enabled` that applies to
/// `language`, or `None` when none applies or none changes anything. Parses
/// `source` from scratch: a save is rare, and the editor's own tree may lag
/// the buffer by an edit. An action whose edits cannot be applied (they
/// overlap, or point outside the text) is skipped, never half-applied.
pub fn apply_save_actions(language: Language, enabled: &[String], source: &str) -> Option<String> {
    let providers = providers();
    let applicable: Vec<&str> = providers
        .save_action_languages
        .iter()
        .filter(|(id, languages)| enabled.contains(id) && languages.iter().any(|l| l == language.id()))
        .map(|(id, _)| id.as_str())
        .collect();
    if applicable.is_empty() {
        return None;
    }
    let mut parser = IncrementalParser::new(language)?;
    let mut text = source.to_string();
    for action_id in applicable {
        let tree = parser.parse(&text).clone();
        let edits = providers
            .extensions
            .iter()
            .map(|extension| extension.save_action_edits(action_id, language.id(), &tree, &text))
            .find(|edits| !edits.is_empty())
            .unwrap_or_default();
        if let Some(changed) = fg_extension::apply_save_edits(&text, &edits) {
            text = changed;
        }
    }
    (text != source).then_some(text)
}

#[cfg(test)]
#[path = "save_actions_test.rs"]
mod save_actions_test;
