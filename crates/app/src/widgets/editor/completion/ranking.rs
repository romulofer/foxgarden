//! Which items fit the word typed, and in what order.

use std::collections::HashSet;

use fg_extension::{NameMatch, match_name};

use super::{CompletionItem, CompletionKind};
use crate::widgets::editor::templates::words;

/// The words of `text` that stand for a value somewhere: neither called nor
/// written after a `.` or a `::`.
pub(super) fn words_naming_values(text: &str) -> HashSet<String> {
    let bytes = text.as_bytes();
    let mut found = HashSet::new();
    for (start, word) in words(text) {
        let is_member = start > 0 && matches!(bytes[start - 1], b'.' | b':');
        let mut after = bytes[start + word.len()..].iter().skip_while(|&&b| b == b' ');
        if !is_member && !matches!(after.next(), Some(b'(' | b'{' | b'<')) && !found.contains(word) {
            found.insert(word.to_string());
        }
    }
    found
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
