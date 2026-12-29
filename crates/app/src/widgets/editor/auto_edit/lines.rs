//! Whole lines: joined, duplicated, moved, sorted, made unique.

use super::indentation::apply_auto_indent;
use crate::style::indent::IndentSettings;
use crate::widgets::editor::text_offset::char_to_byte;

/// Merges the line below `cursor_char` onto the current line — `Ctrl+J`'s
/// "join lines" command. Returns `None` if the cursor is on the last line
/// (nothing to join). The newline and the next line's leading whitespace
/// are replaced by a single space, except when that would be redundant (the
/// current line is empty or already ends in whitespace) or pointless (the
/// next line is itself blank) — in those cases the join leaves no separator
/// at all, matching how most editors' "join lines" avoids inserting spaces
/// no one would want. Returns the joined text and where the cursor should
/// land: right at the join point, same as most editors default to.
pub(in crate::widgets::editor) fn join_lines(text: &str, cursor_char: usize) -> Option<(String, usize)> {
    let cursor_byte = char_to_byte(text, cursor_char);
    let line_start = text[..cursor_byte].rfind('\n').map_or(0, |i| i + 1);
    let nl_byte = line_start + text[line_start..].find('\n')?;
    let current_line = &text[line_start..nl_byte];

    let after_nl = &text[nl_byte + 1..];
    let ws_len = after_nl.find(|c: char| c != ' ' && c != '\t').unwrap_or(after_nl.len());
    let next_line_start = nl_byte + 1 + ws_len;
    let next_line_first_char = text[next_line_start..].chars().next();

    let needs_space = !current_line.is_empty()
        && !current_line.ends_with([' ', '\t'])
        && !matches!(next_line_first_char, None | Some('\n'));
    let separator = if needs_space { " " } else { "" };

    let joined = format!("{}{separator}{}", &text[..nl_byte], &text[next_line_start..]);
    let new_cursor_char = text[..nl_byte].chars().count() + separator.chars().count();
    Some((joined, new_cursor_char))
}

/// The `start..end` char range of the line containing `cursor_char`
/// (`end` excludes the line's own trailing `\n`, if any) — shared by
/// `duplicate_line`/`move_lines_up`/`move_lines_down` to find "the current
/// line" the same way each time, and by `widget.rs`'s triple-click
/// select-current-line interception (the same "current line" concept, not
/// a text transform, but no reason to re-derive line boundaries a second
/// way).
pub(in crate::widgets::editor) fn current_line_range(chars: &[char], cursor_char: usize) -> (usize, usize) {
    let n = chars.len();
    let cursor_char = cursor_char.min(n);
    let start = chars[..cursor_char]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    let end = chars[cursor_char..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(n, |off| cursor_char + off);
    (start, end)
}

/// Duplicates the line containing `cursor_char`, inserting the copy
/// immediately below the original — `Alt+Shift+ArrowDown`/`Up`'s shared
/// transform (the two shortcuts differ only in where the cursor ends up
/// afterward, decided by the caller). Returns the new text and the cursor
/// position at the same column on the duplicate line.
///
/// Operates on the cursor's line only, not the full extent of any active
/// selection — a deliberate scope choice, matching `Ctrl+D`'s existing
/// word/occurrence semantics rather than adding a second, differently-
/// shaped "duplicate the selection" behavior.
pub(in crate::widgets::editor) fn duplicate_line(text: &str, cursor_char: usize) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let (line_start, line_end) = current_line_range(&chars, cursor_char);
    let column = cursor_char.min(chars.len()) - line_start;

    let mut result: Vec<char> = Vec::with_capacity(chars.len() + (line_end - line_start) + 1);
    result.extend_from_slice(&chars[..line_end]);
    result.push('\n');
    result.extend_from_slice(&chars[line_start..line_end]);
    result.extend_from_slice(&chars[line_end..]);

    let cursor_on_duplicate = line_end + 1 + column;
    (result.into_iter().collect(), cursor_on_duplicate)
}

/// The `start..end` char range of the whole lines a selection touches (`end`
/// excludes the last line's own `\n`). A selection that ends at column 0 of a
/// line, as Shift+Down leaves it, does not touch that line: nothing on it is
/// shown as selected.
fn selected_lines_range(chars: &[char], anchor: usize, primary: usize) -> (usize, usize) {
    let (first, last) = (anchor.min(primary), anchor.max(primary).min(chars.len()));
    let last = if last > first && chars[last - 1] == '\n' { last - 1 } else { last };
    (current_line_range(chars, first).0, current_line_range(chars, last).1)
}

/// Moves the lines the selection `anchor..primary` touches (just the caret's
/// line, when nothing is selected) above the line before them —
/// `Alt+ArrowUp`. Returns `None` if they already include the first line. The
/// new text comes with the new anchor and primary positions: the selection
/// follows its lines and keeps its direction.
pub(in crate::widgets::editor) fn move_lines_up(text: &str, anchor: usize, primary: usize) -> Option<(String, usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let (block_start, block_end) = selected_lines_range(&chars, anchor, primary);
    if block_start == 0 {
        return None;
    }
    let (prev_start, prev_end) = current_line_range(&chars, block_start - 1);

    let mut result: Vec<char> = Vec::with_capacity(chars.len());
    result.extend_from_slice(&chars[..prev_start]);
    result.extend_from_slice(&chars[block_start..block_end]);
    result.push('\n');
    result.extend_from_slice(&chars[prev_start..prev_end]);
    result.extend_from_slice(&chars[block_end..]);

    let moved = |pos: usize| pos.min(chars.len()) - (block_start - prev_start);
    Some((result.into_iter().collect(), moved(anchor), moved(primary)))
}

/// Moves the lines the selection `anchor..primary` touches below the line
/// after them — `Alt+ArrowDown`. Returns `None` if they already include the
/// last line. Otherwise as `move_lines_up`.
pub(in crate::widgets::editor) fn move_lines_down(text: &str, anchor: usize, primary: usize) -> Option<(String, usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let (block_start, block_end) = selected_lines_range(&chars, anchor, primary);
    if block_end == chars.len() {
        return None;
    }
    let (next_start, next_end) = current_line_range(&chars, block_end + 1);

    let mut result: Vec<char> = Vec::with_capacity(chars.len());
    result.extend_from_slice(&chars[..block_start]);
    result.extend_from_slice(&chars[next_start..next_end]);
    result.push('\n');
    result.extend_from_slice(&chars[block_start..block_end]);
    result.extend_from_slice(&chars[next_end..]);

    // A selection ending at column 0 of the line after the block has no such
    // line left to end on once the block is last in a file without a final
    // newline, hence the clamp.
    let moved = |pos: usize| (pos + (next_end - next_start) + 1).min(chars.len());
    Some((result.into_iter().collect(), moved(anchor), moved(primary)))
}

/// Deletes the lines the selection `anchor..primary` touches, or the caret's.
/// Returns `None` where there is nothing to delete, else the new text and the
/// caret, in its column of the line that is there now.
pub(in crate::widgets::editor) fn delete_lines(text: &str, anchor: usize, primary: usize) -> Option<(String, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let column = primary.min(chars.len()) - current_line_range(&chars, primary).0;
    let (start, end) = selected_lines_range(&chars, anchor, primary);
    // The last line takes the line end before it along.
    let deleted = if end < chars.len() { start..end + 1 } else { start.saturating_sub(1)..end };
    if deleted.is_empty() {
        return None;
    }
    let left: Vec<char> = chars[..deleted.start].iter().chain(&chars[deleted.end..]).copied().collect();
    let (line_start, line_end) = current_line_range(&left, start);
    Some((left.into_iter().collect(), (line_start + column).min(line_end)))
}

/// The caret's line with a line end, as copied where nothing is selected.
pub(in crate::widgets::editor) fn whole_line(text: &str, cursor_char: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let (start, end) = current_line_range(&chars, cursor_char);
    chars[start..end].iter().chain(&['\n']).collect()
}

/// Puts `lines`, which end with a line end, above the caret's line. Returns the
/// new text and the caret, which stays on its code.
pub(in crate::widgets::editor) fn insert_lines_above(text: &str, cursor_char: usize, lines: &str) -> (String, usize) {
    let line_start = text[..char_to_byte(text, cursor_char)].rfind('\n').map_or(0, |i| i + 1);
    let inserted = format!("{}{lines}{}", &text[..line_start], &text[line_start..]);
    (inserted, cursor_char + lines.chars().count())
}

/// Starts a line below the caret's, indented as Enter at its end would.
pub(in crate::widgets::editor) fn insert_line_below(
    text: &str,
    cursor_char: usize,
    indent_settings: IndentSettings,
) -> (String, usize) {
    let byte = char_to_byte(text, cursor_char);
    let line_end = text[byte..].find('\n').map_or(text.len(), |i| byte + i);
    let inserted = format!("{}\n{}", &text[..line_end], &text[line_end..]);
    let caret = cursor_char + text[byte..line_end].chars().count() + 1;
    let (indented, moved) = apply_auto_indent(text, &inserted, Some(caret), indent_settings);
    (indented.into_owned(), moved.unwrap_or(caret))
}

/// Starts a line above the caret's, indented as that one is.
pub(in crate::widgets::editor) fn insert_line_above(text: &str, cursor_char: usize) -> (String, usize) {
    let byte = char_to_byte(text, cursor_char);
    let line_start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[line_start..];
    let indent = &line[..line.find(|c| c != ' ' && c != '\t').unwrap_or(line.len())];
    let inserted = format!("{}{indent}\n{line}", &text[..line_start]);
    (inserted, text[..line_start].chars().count() + indent.chars().count())
}

/// The lines the selection `start..end` touches as a whole, with the end of the
/// last one: once more, and the next line is in it too.
pub(in crate::widgets::editor) fn select_whole_lines(text: &str, start: usize, end: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let start = current_line_range(&chars, start).0;
    (start, (current_line_range(&chars, end).1 + 1).min(chars.len()))
}

/// The whole-line block `start_char..end_char` touches — from the start of
/// the line `start_char` sits on, to the end of the line the selection's
/// last touched character sits on. Falls back to just the cursor's own line
/// when `start_char == end_char` (nothing selected), matching `Ctrl+/`'s
/// "no selection means the current line" behavior. Deliberately simpler
/// than `indent_selected_lines`/`toggle_line_comments`'s own "touched line
/// set" (a `Vec` of every line start in the range): `sort_lines`/
/// `unique_lines` only ever need the block's outer boundaries, since they
/// replace the whole block in one piece rather than editing each touched
/// line independently.
fn line_block_range(chars: &[char], start_char: usize, end_char: usize) -> (usize, usize) {
    let n = chars.len();
    let start_char = start_char.min(n);
    let end_char = end_char.min(n);
    let block_start = chars[..start_char]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    let last_touched = if end_char > start_char {
        end_char - 1
    } else {
        start_char
    };
    let block_end = chars[last_touched..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(n, |off| last_touched + off);
    (block_start, block_end)
}

/// Sorts (by plain `str::cmp`, no case-insensitive/locale option needed for
/// a first cut) the lines touched by `start_char..end_char` — a Tools menu
/// command, not a keyboard shortcut. Returns the new text and a selection
/// covering the now-reordered block. A collapsed selection touches only the
/// cursor's own single line, which sorting trivially leaves unchanged.
pub(in crate::widgets::editor) fn sort_lines(text: &str, start_char: usize, end_char: usize) -> (String, usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let (block_start, block_end) = line_block_range(&chars, start_char, end_char);

    let block: String = chars[block_start..block_end].iter().collect();
    let mut lines: Vec<&str> = block.split('\n').collect();
    lines.sort_unstable();
    let sorted_block = lines.join("\n");

    let new_text = format!(
        "{}{sorted_block}{}",
        chars[..block_start].iter().collect::<String>(),
        chars[block_end..].iter().collect::<String>()
    );
    let new_end = block_start + sorted_block.chars().count();
    (new_text, block_start, new_end)
}

/// Collapses the lines touched by `start_char..end_char` down to only their
/// first occurrence, preserving order — a separate operation from
/// `sort_lines`, not one that implies it, so the two can be invoked
/// independently or combined. Returns the new text and a selection covering
/// the now-deduplicated block.
pub(in crate::widgets::editor) fn unique_lines(text: &str, start_char: usize, end_char: usize) -> (String, usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let (block_start, block_end) = line_block_range(&chars, start_char, end_char);

    let block: String = chars[block_start..block_end].iter().collect();
    let mut seen = std::collections::HashSet::new();
    let deduped: Vec<&str> = block.split('\n').filter(|line| seen.insert(*line)).collect();
    let deduped_block = deduped.join("\n");

    let new_text = format!(
        "{}{deduped_block}{}",
        chars[..block_start].iter().collect::<String>(),
        chars[block_end..].iter().collect::<String>()
    );
    let new_end = block_start + deduped_block.chars().count();
    (new_text, block_start, new_end)
}
