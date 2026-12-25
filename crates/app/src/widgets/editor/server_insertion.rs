//! What a language server wants put in the buffer for a completion item,
//! when that is not the label it is listed under: `class=""` with the caret
//! between the quotes for `class`, `font-size: ;` for `font-size`.

use std::ops::Range;

use super::text_offset::byte_to_char;

/// The editor command servers attach to an item whose insertion leaves the
/// caret where another completion list belongs. VS Code's name for it, which
/// other editors' servers send as well.
pub(super) const SUGGEST_COMMAND: &str = "editor.action.triggerSuggest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ServerInsertion {
    /// Plain text, tab stops already taken out.
    text: String,
    /// The byte within `text` the caret goes to.
    caret: usize,
    /// What it replaces, in the text the server was asked about. `None`
    /// means the word being typed.
    range: Option<lsp_types::Range>,
}

impl ServerInsertion {
    /// `None` when the item says nothing beyond its label, and for a body of
    /// several lines, which would need the editor's own indentation.
    pub(super) fn from_item(item: &lsp_types::CompletionItem) -> Option<Self> {
        let (raw, range) = match &item.text_edit {
            Some(lsp_types::CompletionTextEdit::Edit(edit)) => (edit.new_text.as_str(), Some(edit.range)),
            Some(lsp_types::CompletionTextEdit::InsertAndReplace(edit)) => (edit.new_text.as_str(), Some(edit.insert)),
            None => (item.insert_text.as_deref()?, None),
        };
        if raw.is_empty() || raw.contains('\n') {
            return None;
        }
        let (text, caret) = if item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET) {
            expand_snippet(raw)
        } else {
            (raw.to_string(), raw.len())
        };
        Some(Self { text, caret, range })
    }

    /// How much of the server's `raw` label names what is inserted: all of
    /// it (`font-size`), its first word (`List` of `List - java.util`), or
    /// that without the `?` of an optional attribute (`aria-label?`). A string
    /// is listed without its quotes (`"commonjs"`). `None` when neither is how
    /// the inserted text starts.
    pub(super) fn row_label<'a>(&self, raw: &'a str) -> Option<&'a str> {
        let quotes = ['"', '\''];
        let text = self.text.trim_start_matches(quotes);
        let raw = raw.trim_matches(quotes);
        let first_word = raw.split_whitespace().next().unwrap_or(raw);
        let required = first_word.strip_suffix('?').unwrap_or(first_word);
        [raw, first_word, required].into_iter().find(|label| !label.is_empty() && text.starts_with(label))
    }

    /// The bytes of `text` this replaces: the server's range, which ended
    /// where the caret was (`asked_at`) or further right, over a name's
    /// untyped rest, moved by what was typed since. From `anchor` to
    /// `cursor` when the server gave no range. `None` when its range no
    /// longer fits the text.
    pub(super) fn replaced_range(
        &self,
        text: &str,
        anchor: usize,
        asked_at: usize,
        cursor: usize,
    ) -> Option<Range<usize>> {
        let Some(range) = self.range else {
            return Some(anchor..cursor);
        };
        let start = crate::lsp_state::utf16_range_to_bytes(text, lsp_types::Range { start: range.start, end: range.start })?.start;
        if start > cursor || range.start.line != range.end.line {
            return None;
        }
        // Typed since, in the server's UTF-16 units; negative after a
        // Backspace, over text that is gone and is taken to be ASCII.
        let typed = match text.get(asked_at..cursor) {
            Some(typed) => typed.encode_utf16().count() as i64,
            None => -((asked_at - cursor) as i64),
        };
        let end = lsp_types::Position {
            line: range.end.line,
            character: u32::try_from(i64::from(range.end.character) + typed).ok()?,
        };
        let end = crate::lsp_state::utf16_range_to_bytes(text, lsp_types::Range { start: end, end }).map_or(cursor, |r| r.start);
        Some(start..end.max(cursor))
    }

    /// `text` with `range` replaced, and the caret in characters.
    pub(super) fn apply(&self, text: &str, range: Range<usize>) -> (String, usize) {
        let new_text = format!("{}{}{}", &text[..range.start], self.text, &text[range.end..]);
        let caret = byte_to_char(&new_text, range.start + self.caret);
        (new_text, caret)
    }
}

/// A snippet as plain text: placeholders keep their default (a choice its
/// first option), and the caret goes to the first tab stop, else to `$0`,
/// else to the end. Variables and nested placeholders' own stops are not
/// supported, only the text they carry.
fn expand_snippet(snippet: &str) -> (String, usize) {
    let mut text = String::with_capacity(snippet.len());
    let mut stops: Vec<(u32, usize)> = Vec::new();
    // How many `${n:` are still open, so their `}` is not taken for text.
    let mut open = 0usize;
    let mut rest = snippet;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            '\\' if after.starts_with(['$', '}', '\\']) => {
                text.push_str(&after[..1]);
                rest = &after[1..];
            }
            '}' if open > 0 => {
                open -= 1;
                rest = after;
            }
            '$' => {
                let braced = after.strip_prefix('{');
                let body = braced.unwrap_or(after);
                let digits = body.len() - body.trim_start_matches(|d: char| d.is_ascii_digit()).len();
                let Ok(number) = body[..digits].parse::<u32>() else {
                    text.push('$');
                    rest = after;
                    continue;
                };
                stops.push((number, text.len()));
                rest = &body[digits..];
                if braced.is_none() {
                    continue;
                }
                if let Some(default) = rest.strip_prefix(':') {
                    open += 1;
                    rest = default;
                } else if let Some((choices, tail)) = rest.strip_prefix('|').and_then(|r| r.split_once("|}")) {
                    text.push_str(choices.split(',').next().unwrap_or_default());
                    rest = tail;
                } else {
                    rest = rest.strip_prefix('}').unwrap_or(rest);
                }
            }
            _ => {
                text.push(c);
                rest = after;
            }
        }
    }
    let caret = stops
        .iter()
        .min_by_key(|(number, _)| if *number == 0 { u32::MAX } else { *number })
        .map_or(text.len(), |(_, at)| *at);
    (text, caret)
}

#[cfg(test)]
#[path = "server_insertion_test.rs"]
mod server_insertion_test;
