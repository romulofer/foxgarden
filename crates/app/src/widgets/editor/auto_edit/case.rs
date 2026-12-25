//! Changes the case of the selected text.

use crate::widgets::editor::text_offset::char_to_byte;

/// Which case transform `convert_selection_case` applies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaseConversion {
    Upper,
    Lower,
    Title,
}

/// Uppercases the first letter of every word (a maximal run of alphanumeric
/// characters) and lowercases the rest — "hello WORLD_2day" becomes
/// "Hello World_2day" (`_` isn't alphanumeric, so it still ends a word the
/// same way a space would).
fn title_case(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut at_word_start = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if at_word_start {
                result.extend(c.to_uppercase());
            } else {
                result.extend(c.to_lowercase());
            }
            at_word_start = false;
        } else {
            result.push(c);
            at_word_start = true;
        }
    }
    result
}

/// Applies `case` to `text[start_char..end_char]`, returning the new text
/// and the selection's new `start..end` (unchanged from the input unless
/// the conversion itself changes the run's char count, which full Unicode
/// case mapping occasionally does — e.g. German `ß` uppercases to `SS`).
/// `None` for an empty range: case conversion has nothing to do without an
/// actual selection, unlike the line-based transforms above, which fall
/// back to "the cursor's line".
pub(in crate::widgets::editor) fn convert_selection_case(
    text: &str,
    start_char: usize,
    end_char: usize,
    case: CaseConversion,
) -> Option<(String, usize, usize)> {
    if start_char == end_char {
        return None;
    }
    let start_byte = char_to_byte(text, start_char);
    let end_byte = char_to_byte(text, end_char);
    let selected = &text[start_byte..end_byte];

    let converted = match case {
        CaseConversion::Upper => selected.to_uppercase(),
        CaseConversion::Lower => selected.to_lowercase(),
        CaseConversion::Title => title_case(selected),
    };

    let new_text = format!("{}{converted}{}", &text[..start_byte], &text[end_byte..]);
    let new_end = start_char + converted.chars().count();
    Some((new_text, start_char, new_end))
}
