//! Indentation: kept by Enter, changed by Tab and Shift+Tab.

use std::borrow::Cow;

use crate::style::indent::IndentSettings;
use crate::widgets::editor::text_offset::char_to_byte;

/// Auto-indents after Enter: matches the new line's indentation to the line
/// just ended, plus one extra level (per `indent_settings`) if that line
/// ends in `{`; a `}` right after the caret then moves to a line of its own
/// at the outer indentation. Only fires on a pure single-character insertion of `\n`
/// (same guard as `apply_auto_pair`, for the same reasons — pastes/IME/
/// selection-replace are left alone). Returns `(Cow::Borrowed(text), None)`
/// unchanged if it doesn't apply — called on every text-changing keystroke
/// (`widget.rs`'s call site), not just Enter, so the overwhelmingly common
/// case is this exact no-op, and it used to pay for an unconditional
/// `text.to_string()` clone that the caller then immediately
/// discarded whenever indentation wasn't actually inserted.
pub(in crate::widgets::editor) fn apply_auto_indent<'t>(
    old_text: &str,
    text: &'t str,
    cursor_char: Option<usize>,
    indent_settings: IndentSettings,
) -> (Cow<'t, str>, Option<usize>) {
    // A single inserted char is 1-4 UTF-8 bytes, so a byte-length delta
    // outside that range can't be a single-char insertion — this rules out
    // deletes, pastes, and multi-char IME commits with one O(1) length
    // comparison, before paying for the O(n) `.chars()` counts below. A
    // delta *inside* 1..=4 still needs those counts: e.g. replacing a
    // 2-byte/1-char selection with a 3-byte/3-char one nets the same +1
    // byte delta as typing a single ASCII character would, so the byte
    // delta alone only ever rules cases *out*, never confirms one in.
    let byte_delta = text.len() as isize - old_text.len() as isize;
    if !(1..=4).contains(&byte_delta) {
        return (Cow::Borrowed(text), None);
    }

    let old_chars = old_text.chars().count();
    let new_chars = text.chars().count();
    if new_chars != old_chars + 1 {
        return (Cow::Borrowed(text), None);
    }
    let Some(cursor_char) = cursor_char.filter(|&c| c > 0 && c <= new_chars) else {
        return (Cow::Borrowed(text), None);
    };

    let inserted_start = char_to_byte(text, cursor_char - 1);
    let inserted_end = char_to_byte(text, cursor_char);
    let inserted = text[inserted_start..inserted_end]
        .chars()
        .next()
        .expect("cursor_char > 0 guarantees a preceding char");
    if inserted != '\n' {
        return (Cow::Borrowed(text), None);
    }

    // The old cursor position (before Enter) is where the line being ended
    // sits; find that line's start and its content up to the cursor.
    let old_cursor_char = cursor_char - 1;
    let old_cursor_byte = char_to_byte(old_text, old_cursor_char);
    let line_start_byte = old_text[..old_cursor_byte].rfind('\n').map_or(0, |i| i + 1);
    let current_line_before_cursor = &old_text[line_start_byte..old_cursor_byte];

    let leading_ws_len = current_line_before_cursor
        .find(|c: char| c != ' ' && c != '\t')
        .unwrap_or(current_line_before_cursor.len());
    let leading_ws = &current_line_before_cursor[..leading_ws_len];
    let extra_indent = if opens_a_block(current_line_before_cursor.trim_end()) {
        indent_settings.unit()
    } else {
        String::new()
    };
    let new_indent = format!("{leading_ws}{extra_indent}");
    if new_indent.is_empty() {
        return (Cow::Borrowed(text), None);
    }

    // Enter between an auto-paired `{` and its `}` (`fn f() {|}`): without
    // this the `}` stays on the caret's line, after the new indentation.
    // Give it its own line at the opening line's indentation instead.
    let rest = &text[inserted_end..];
    let rest_after_ws = rest.trim_start_matches([' ', '\t']);
    let new_cursor_char = cursor_char + new_indent.chars().count();
    if !extra_indent.is_empty() && rest_after_ws.starts_with('}') {
        // `{ | }` has a space that would be left behind.
        let opened = text[..inserted_start].trim_end_matches([' ', '\t']);
        let corrected = format!("{opened}\n{new_indent}\n{leading_ws}{rest_after_ws}");
        return (Cow::Owned(corrected), Some(new_cursor_char - (inserted_start - opened.len())));
    }
    let corrected = format!("{}{new_indent}{rest}", &text[..inserted_end]);
    (Cow::Owned(corrected), Some(new_cursor_char))
}

/// Whether what is written after `line` is inside of it: it ends with a `{`, or
/// with the parameters of a function that a `{` starts, `{ a, b ->`.
fn opens_a_block(line: &str) -> bool {
    let Some(before) = line.strip_suffix("->") else { return line.ends_with('{') };
    let mut depth = 0usize;
    for c in before.chars().rev() {
        match c {
            '}' => depth += 1,
            '{' if depth == 0 => return true,
            '{' => depth -= 1,
            _ => {}
        }
    }
    false
}

/// Indents (`dedent == false`) or dedents (`dedent == true`) every line the
/// selection `start_char..end_char` touches, by one level (per
/// `indent_settings`) —
/// Tab/Shift+Tab while a selection is active. `start_char` must be `<=
/// end_char` (the caller sorts, same contract as `wrap_selection`). Returns
/// the new text and where the selection should land afterward: still
/// covering the same set of lines, adjusted for however many characters
/// each touched line gained or lost, matching how most editors keep a
/// block-indent's selection in place rather than collapsing it.
///
/// Exists because egui's own Tab/Shift+Tab handling doesn't do this
/// (`egui::text_edit::builder`'s `Event::Key { key: Key::Tab, .. }` arm):
/// it unconditionally deletes the *entire* selection first, and only then
/// — for Shift+Tab — dedents the single line the resulting cursor lands
/// on (a limitation its own source flags with
/// "TODO(emilk): support removing indentation over a selection?"). Plain
/// Tab has the same problem one step further: it deletes the selection and
/// replaces it with a single literal tab character. Both destroy every
/// selected character instead of adjusting leading whitespace — exactly
/// backwards from what indenting a selection should do, whether that
/// selection spans one line or many.
///
/// A selection whose end sits exactly at the start of a line doesn't touch
/// that line — e.g. selecting from the middle of line 1 down to the very
/// start of line 3 covers only lines 1 and 2, matching most editors' block-
/// indent semantics (the selection merely touches line 3's boundary, it
/// doesn't cover any of its content).
pub(in crate::widgets::editor) fn indent_selected_lines(
    text: &str,
    start_char: usize,
    end_char: usize,
    dedent: bool,
    indent_settings: IndentSettings,
) -> (String, usize, usize) {
    let unit = indent_settings.unit();
    let unit_len = unit.chars().count();

    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let start_char = start_char.min(n);
    let end_char = end_char.min(n);

    let first_line_start = chars[..start_char]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);

    // Ascending by construction (line starts, in file order) — which is
    // what lets the membership checks below be binary searches instead of
    // the linear `contains` scans they used to be: with one scan per line
    // over a list that holds one entry per *selected* line, Select-All +
    // Tab on a large file was quadratic in line count.
    let mut touched: Vec<usize> = std::iter::once(0)
        .chain(
            chars
                .iter()
                .enumerate()
                .filter(|&(_, &c)| c == '\n')
                .map(|(i, _)| i + 1),
        )
        .filter(|&s| s >= first_line_start && s < end_char)
        .collect();
    if touched.is_empty() {
        touched.push(first_line_start);
    }

    let mut result: Vec<char> = Vec::with_capacity(n + touched.len() * unit_len);
    // (line_start, delta) for every touched line, in the order encountered —
    // used below to remap `start_char`/`end_char` into the rebuilt text.
    let mut line_deltas: Vec<(usize, i64)> = Vec::with_capacity(touched.len());

    let mut pos = 0usize;
    loop {
        let line_end = chars[pos..].iter().position(|&c| c == '\n').map_or(n, |off| pos + off);
        let has_newline = line_end < n;

        if touched.binary_search(&pos).is_ok() {
            if dedent {
                let removable = if chars.get(pos) == Some(&'\t') {
                    1
                } else {
                    chars[pos..line_end]
                        .iter()
                        .take_while(|&&c| c == ' ')
                        .count()
                        .min(unit_len)
                };
                result.extend_from_slice(&chars[pos + removable..line_end]);
                line_deltas.push((pos, -(removable as i64)));
            } else {
                result.extend(unit.chars());
                result.extend_from_slice(&chars[pos..line_end]);
                line_deltas.push((pos, unit_len as i64));
            }
        } else {
            result.extend_from_slice(&chars[pos..line_end]);
        }

        if has_newline {
            result.push('\n');
            pos = line_end + 1;
        } else {
            break;
        }
    }

    let remap = |p: usize| -> usize {
        let p_line_start = chars[..p].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let mut delta_before = 0i64;
        let mut this_line_delta = 0i64;
        for &(line_start, delta) in &line_deltas {
            if line_start < p_line_start {
                delta_before += delta;
            } else if line_start == p_line_start {
                this_line_delta = delta;
            }
        }
        let column = p - p_line_start;
        let new_column = if touched.binary_search(&p_line_start).is_err() {
            column
        } else if dedent {
            column.saturating_sub((-this_line_delta) as usize)
        } else if column == 0 {
            // A selection that starts exactly at column 0 of a line being
            // indented stays at column 0 rather than jumping past the new
            // indentation — the added spaces land "inside" the selection,
            // matching how most editors keep a whole-line selection
            // covering the whole (now-indented) line, so repeated Tab
            // presses keep growing the selection instead of leaving its
            // start behind.
            0
        } else {
            column + unit_len
        };
        (p_line_start as i64 + delta_before + new_column as i64) as usize
    };

    let new_start = remap(start_char);
    let new_end = remap(end_char);

    (result.into_iter().collect(), new_start, new_end)
}
