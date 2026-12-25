//! Writes an accepted item into the text.

use syntax::TakenLambda;

use super::{CompletionItem, CompletionKind};
use crate::widgets::editor::templates::CURSOR_MARKER;
use crate::widgets::editor::text_offset::char_to_byte;

/// What is written in `lambda` before its body: `index, order -> `.
pub(super) fn lambda_header(lambda: &TakenLambda) -> String {
    if lambda.names.is_empty() { String::new() } else { format!("{} -> ", lambda.names.join(", ")) }
}

/// Applies `item` at the popup's position: replaces
/// `text[anchor_char..cursor_char]` with `item.label` (or `item.written`), plain prefix-replace
/// for `Word`/`Keyword`/`Field`. For `Method`, appends `()` and places the
/// cursor between the parens (`has_params`) or right after, or `{ }` with the
/// cursor in it (`lambda`; between the parens before it when other values are
/// needed) — built as `"{label}(${cursor})"` run through
/// `templates::expand`'s own marker-strip-and-locate step, rather than a second
/// cursor mechanism. What is called already keeps the arguments it has.
/// `Template` never reaches this function — its caller calls
/// `templates::expand` directly instead.
pub(in crate::widgets::editor) fn insert_completion(
    text: &str,
    anchor_char: usize,
    cursor_char: usize,
    item: &CompletionItem,
) -> (String, usize) {
    let anchor_byte = char_to_byte(text, anchor_char);
    let cursor_byte = char_to_byte(text, cursor_char);

    let name = item.written.as_ref().unwrap_or(&item.label);
    let after = &text[cursor_byte..];
    let has_lambda = item.lambda.is_some() && after.trim_start_matches(' ').starts_with('{');
    let needs_others = item.lambda.as_ref().is_some_and(|lambda| lambda.after_others);
    let is_called = after.starts_with('(') || (has_lambda && !needs_others);
    let body = match (item.kind, &item.lambda) {
        (CompletionKind::Method, _) if is_called => name.clone(),
        (CompletionKind::Method, Some(lambda)) if !has_lambda => {
            let header = lambda_header(lambda);
            match lambda.after_others {
                true => format!("{}({CURSOR_MARKER}) {{ {header}}}", name),
                false => format!("{} {{ {header}{CURSOR_MARKER} }}", name),
            }
        }
        (CompletionKind::Method, _) if item.has_params => format!("{}({CURSOR_MARKER})", name),
        (CompletionKind::Method, _) => format!("{}()", name),
        _ => name.clone(),
    };
    let cursor_offset = body
        .find(CURSOR_MARKER)
        .map_or(body.chars().count(), |byte_pos| body[..byte_pos].chars().count());
    let expansion = body.replace(CURSOR_MARKER, "");

    let new_text = format!("{}{expansion}{}", &text[..anchor_byte], &text[cursor_byte..]);
    let new_cursor = anchor_char + cursor_offset;
    (new_text, new_cursor)
}

/// Splices an accepted server item's `additional_edits` (its `import`)
/// into `completed_text` — the buffer with the item itself already
/// inserted at `anchor_byte` — and moves `cursor_char` past whatever they
/// add. The server computed them before the rest of the word was typed,
/// so only edits that end at or before `anchor_byte` are trusted: the text
/// there is still what the server saw. If any edit reaches past it, none
/// are applied and only the item itself goes in.
pub(in crate::widgets::editor) fn apply_additional_edits(
    completed_text: String,
    anchor_byte: usize,
    cursor_char: usize,
    edits: &[lsp_types::TextEdit],
) -> (String, usize) {
    if edits.is_empty() {
        return (completed_text, cursor_char);
    }
    let all_before_anchor = edits.iter().all(|edit| {
        crate::lsp_state::utf16_range_to_bytes(&completed_text, edit.range).is_some_and(|range| range.end <= anchor_byte)
    });
    if !all_before_anchor {
        return (completed_text, cursor_char);
    }
    match crate::workspace_edit::apply_text_edits(&completed_text, edits) {
        Ok(edited) => {
            let added = edited.chars().count() as isize - completed_text.chars().count() as isize;
            (edited, cursor_char.saturating_add_signed(added))
        }
        Err(_) => (completed_text, cursor_char),
    }
}
