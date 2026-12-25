//! Brackets and quotes: closed as they are typed, deleted together, put around a
//! selection.

use crate::widgets::editor::text_offset::char_to_byte;

/// Maps an auto-pairable opening character to its closing counterpart —
/// shared by `apply_auto_pair` (typing an opener with no selection) and
/// `wrap_selection` (typing one *over* a selection), so the two features
/// can't quietly disagree on which characters are paired or what they pair
/// with.
///
/// `<`/`>` is a deliberate tradeoff, not an oversight: in Java/Kotlin `<` is
/// also the less-than operator, so auto-closing it unconditionally means
/// typing `x < 5` inserts an unwanted `>` after the `<`. Every other paired
/// character here is unambiguous in context; `<` isn't, and this doesn't
/// attempt the type-position analysis that would be needed to tell "generic"
/// from "comparison" apart.
fn closing_char(opener: char) -> Option<char> {
    match opener {
        '{' => Some('}'),
        '(' => Some(')'),
        '[' => Some(']'),
        '<' => Some('>'),
        '"' => Some('"'),
        '\'' => Some('\''),
        _ => None,
    }
}

/// Whether `c` is a character this editor auto-pairs — used by
/// `widgets::editor::show` to decide whether a single typed character while
/// a selection is active should be intercepted for `wrap_selection` instead
/// of falling through to egui's default replace-selection behavior.
pub(in crate::widgets::editor) fn is_pairable(c: char) -> bool {
    closing_char(c).is_some()
}

/// Auto-closes brackets/quotes: typing an opener (`{`, `(`, `[`, `<`, `"`,
/// `'`) inserts its matching closer right after the cursor, and typing a
/// closer that's already sitting right there just types over it instead of
/// duplicating it. Only fires on a pure single-character insertion (so
/// pastes, multi-char IME commits, and replacing a selection are untouched
/// — a selection is `wrap_selection`'s job instead).
///
/// Deliberately locates the just-typed character via `cursor_char` (egui's
/// own post-edit cursor position) rather than by diffing `old_text`/`text`:
/// a prefix/suffix diff of the two full-text snapshots is ambiguous exactly
/// in the case this needs to detect — typing a closer immediately before an
/// identical existing one (e.g. `(a|)` -> type `)`) is indistinguishable, by
/// pure text diffing, from appending a new `)` at the end. Only the real
/// cursor position disambiguates it.
pub(in crate::widgets::editor) fn apply_auto_pair(old_text: &str, text: &str, cursor_char: Option<usize>) -> String {
    // Same O(1) way out as `apply_auto_indent`'s, before counting anything.
    if !(1..=4).contains(&(text.len() as isize - old_text.len() as isize)) {
        return text.to_string();
    }
    let old_chars = old_text.chars().count();
    let new_chars = text.chars().count();
    if new_chars != old_chars + 1 {
        return text.to_string();
    }
    let Some(cursor_char) = cursor_char.filter(|&c| c > 0 && c <= new_chars) else {
        return text.to_string();
    };

    let inserted_start = char_to_byte(text, cursor_char - 1);
    let inserted_end = char_to_byte(text, cursor_char);
    let inserted = text[inserted_start..inserted_end]
        .chars()
        .next()
        .expect("cursor_char > 0 guarantees a preceding char");

    let old_char_at_same_pos = old_text.chars().nth(cursor_char - 1);

    match inserted {
        '{' | '(' | '[' | '<' => {
            let closer = closing_char(inserted).expect("matched only auto-pairable openers");
            format!("{}{closer}{}", &text[..inserted_end], &text[inserted_end..])
        }
        '"' | '\'' if old_char_at_same_pos == Some(inserted) => {
            // Typing over an existing quote: drop the duplicate, cursor
            // effectively moves past the original.
            format!("{}{}", &text[..inserted_start], &text[inserted_end..])
        }
        '"' | '\'' => format!("{}{inserted}{}", &text[..inserted_end], &text[inserted_end..]),
        '}' | ')' | ']' | '>' if old_char_at_same_pos == Some(inserted) => {
            format!("{}{}", &text[..inserted_start], &text[inserted_end..])
        }
        _ => text.to_string(),
    }
}

/// The reverse of `apply_auto_pair`'s bracket-closing: deleting the opening
/// half of an adjacent, empty pair (`"()"`, `"[]"`, `"{}"`, `"<>"`, `""`,
/// `''`) deletes the closing half too — whether the deletion was a
/// Backspace (cursor was right after the opener before the edit) or a
/// forward Delete (cursor was right before it), both leave the post-edit
/// cursor sitting exactly where the opener used to be, with the closer now
/// immediately after it. No "was this pair actually auto-inserted" tracking
/// — a manually-typed adjacent pair gets the same treatment, matching how
/// most editors' own bracket-delete behavior works. Only fires on a pure
/// single-character deletion (so deleting a multi-char selection is
/// untouched), same "diff the two full-text snapshots plus the real
/// post-edit cursor" technique `apply_auto_pair` itself already uses, for
/// the same reason: text-diffing alone can't disambiguate this from an
/// unrelated single-char deletion elsewhere in the buffer.
pub(in crate::widgets::editor) fn apply_auto_pair_delete(old_text: &str, text: &str, cursor_char: Option<usize>) -> String {
    // One deleted character is 1-4 bytes less.
    if !(1..=4).contains(&(old_text.len() as isize - text.len() as isize)) {
        return text.to_string();
    }
    let old_chars = old_text.chars().count();
    let new_chars = text.chars().count();
    if new_chars + 1 != old_chars {
        return text.to_string();
    }
    let Some(cursor_char) = cursor_char else {
        return text.to_string();
    };

    // The char now at `cursor_char` in `old_text` is exactly the one that
    // just got deleted, regardless of which key did it: a Backspace moves
    // the cursor back by one to land there, a forward Delete never moves it
    // at all since it was already there.
    let Some(deleted) = old_text.chars().nth(cursor_char) else {
        return text.to_string();
    };
    let Some(expected_closer) = closing_char(deleted) else {
        return text.to_string();
    };
    if old_text.chars().nth(cursor_char + 1) != Some(expected_closer) {
        return text.to_string();
    }

    let closer_start = char_to_byte(text, cursor_char);
    let closer_end = char_to_byte(text, cursor_char + 1);
    format!("{}{}", &text[..closer_start], &text[closer_end..])
}

/// Wraps `old_text[start_char..end_char]` in `opener`/its matching closer,
/// replacing egui's default "typing a bracket over a selection deletes it"
/// behavior. Used when a selection is active and the typed character is one
/// this editor auto-pairs — `widgets::editor::show` detects that *before*
/// `TextEdit::show()` runs, since by the time a normal post-edit diff would
/// see it, the selected text egui replaced is already gone; there's nothing
/// left for a diff-based approach (like `apply_auto_pair` and
/// `apply_auto_indent` use) to recover it from.
///
/// Returns the new text and the char range the originally selected text now
/// occupies — kept selected in the result, matching how most editors leave
/// a just-wrapped selection selected rather than collapsing the cursor, so
/// wrapping it again (to nest) or moving on with an arrow key both stay one
/// step away. `None` if `opener` isn't a character this editor auto-pairs.
pub(in crate::widgets::editor) fn wrap_selection(
    old_text: &str,
    start_char: usize,
    end_char: usize,
    opener: char,
) -> Option<(String, usize, usize)> {
    let closer = closing_char(opener)?;
    let start_byte = char_to_byte(old_text, start_char);
    let end_byte = char_to_byte(old_text, end_char);
    let wrapped = format!(
        "{}{opener}{}{closer}{}",
        &old_text[..start_byte],
        &old_text[start_byte..end_byte],
        &old_text[end_byte..],
    );
    Some((wrapped, start_char + 1, end_char + 1))
}
