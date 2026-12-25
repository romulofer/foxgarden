//! Which items fit the word typed, and in what order.

use std::collections::HashSet;

use fg_extension::{NameMatch, match_name};

use super::{CompletionItem, CompletionKind};

/// The words of `text` that stand for a value somewhere: neither called nor
/// written after a `.` or a `::`.
pub(super) fn words_naming_values(text: &str) -> HashSet<String> {
    let is_of_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut words = HashSet::new();
    let mut rest = text;
    let mut before = None;
    while let Some(start) = rest.find(is_of_word) {
        let before_word = rest[..start].chars().next_back().or(before);
        let (word, after) = rest[start..].split_at(rest[start..].find(|c| !is_of_word(c)).unwrap_or(rest.len() - start));
        let is_called = after.trim_start_matches(' ').starts_with(['(', '{', '<']);
        if !is_called && !matches!(before_word, Some('.' | ':')) && !words.contains(word) {
            words.insert(word.to_string());
        }
        before = word.chars().next_back();
        rest = after;
    }
    words
}

/// Whether the server's `item` is the annotation the popup already has as
/// `annotation`. Its detail tells, unless it is no qualified name.
pub(super) fn is_same_annotation(annotation: &CompletionItem, item: &CompletionItem) -> bool {
    let names_another = item.detail != annotation.detail
        && item
            .detail
            .as_deref()
            .and_then(|detail| detail.strip_suffix(item.label.as_str()))
            .is_some_and(|package| package.ends_with('.'));
    item.label == annotation.label && !names_another
}

/// The `candidates` that fit `prefix` (`match_name`), ordered
/// by: how well they fit, then
/// the name typed in full, then the annotations and the new names an extension
/// knows before whatever else there is, then the members every value has after a
/// type's own, then shorter labels before longer ones, then alphabetical — a stable, predictable order with no frequency/recency
/// scoring.
pub(in crate::widgets::editor) fn filter_and_rank<'a>(candidates: &'a [CompletionItem], prefix: &str) -> Vec<&'a CompletionItem> {
    let mut matched: Vec<(NameMatch, &CompletionItem)> =
        candidates.iter().filter_map(|c| Some((match_name(&c.label, prefix)?, c))).collect();
    matched.sort_by(|(a_match, a), (b_match, b)| {
        a_match
            .cmp(b_match)
            .then_with(|| (b.label == prefix).cmp(&(a.label == prefix)))
            .then_with(|| is_known_to_fit(b).cmp(&is_known_to_fit(a)))
            .then_with(|| a.is_common.cmp(&b.is_common))
            .then_with(|| a.label.len().cmp(&b.label.len()))
            .then_with(|| a.label.cmp(&b.label))
    });
    matched.into_iter().map(|(_, item)| item).collect()
}

fn is_known_to_fit(item: &CompletionItem) -> bool {
    matches!(item.kind, CompletionKind::Annotation | CompletionKind::NewName)
}
