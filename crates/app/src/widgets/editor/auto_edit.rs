mod case;
mod comments;
mod indentation;
mod lines;
mod pairs;

use super::text_offset::char_to_byte;

pub use case::CaseConversion;
pub(in crate::widgets::editor) use case::convert_selection_case;
pub(in crate::widgets::editor) use comments::toggle_line_comments;
pub(in crate::widgets::editor) use indentation::{apply_auto_indent, indent_selected_lines};
pub(in crate::widgets::editor) use lines::{
    current_line_range, delete_lines, duplicate_line, insert_line_above, insert_line_below, insert_lines_above,
    join_lines, move_lines_down, move_lines_up, select_whole_lines, sort_lines, unique_lines, whole_line,
};
pub(in crate::widgets::editor) use pairs::{apply_auto_pair, apply_auto_pair_delete, is_pairable, wrap_selection};

/// Where Tab goes from the end of a call's arguments when an empty block follows
/// them: from `fold(0|) { sum, order -> }` to `fold(0) { sum, order -> | }`, as a
/// completion leaves it (`TakenLambda::after_others`). `None` anywhere else.
pub(super) fn out_of_arguments(text: &str, cursor_char: usize) -> Option<(String, usize)> {
    let cursor_byte = char_to_byte(text, cursor_char);
    let block = text[cursor_byte..].strip_prefix(')')?.trim_start_matches(' ').strip_prefix('{')?;
    let inside = &block[..block.find(['}', '\n'])?];
    let end = cursor_byte + (text.len() - cursor_byte - block.len()) + inside.len();
    let names = inside.trim_end_matches(' ');
    let is_header = names.strip_suffix("->").is_some_and(|names| {
        !names.trim().is_empty() && names.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ',' | ' ' | '(' | ')'))
    });
    if !text[end..].starts_with('}') || !(names.is_empty() || is_header) {
        return None;
    }
    let before = &text[..end - (inside.len() - names.len())];
    Some((format!("{before}  {}", &text[end..]), before.chars().count() + 1))
}

/// "Smart Home": where the Home key should move the cursor on the line
/// containing `cursor_char` — the line's first non-whitespace character if
/// the cursor isn't already there, otherwise column 0 (so a second Home
/// press from the first-non-whitespace position goes all the way to the
/// true line start, and a third press — now at column 0 — goes right back
/// to first-non-whitespace, matching most editors' toggle behavior). A
/// blank (all-whitespace) line has no "first non-whitespace" to toggle
/// with, so Home always goes to column 0 there.
pub(super) fn smart_home_target(text: &str, cursor_char: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let (line_start, line_end) = current_line_range(&chars, cursor_char);
    let first_non_ws = chars[line_start..line_end]
        .iter()
        .position(|&c| c != ' ' && c != '\t')
        .map(|off| line_start + off);

    match first_non_ws {
        Some(pos) if cursor_char.min(chars.len()) != pos => pos,
        _ => line_start,
    }
}

#[cfg(test)]
mod auto_edit_test;
