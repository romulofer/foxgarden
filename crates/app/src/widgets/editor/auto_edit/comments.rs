//! Ctrl+/: comments lines out and in.

/// Toggles comments on every line the selection `start_char..end_char`
/// touches (or just the cursor's line, for a collapsed selection) — `Ctrl+/`.
/// Uses `comments`' line marker (`// `, `# `), or, for a language with only a
/// block comment (XML, CSS), wraps each touched line on its own
/// (`<!-- line -->`). `None` for a language with neither (plain JSON): there
/// is nothing to write. Uncomments only if every non-blank touched line is
/// already commented; otherwise comments every touched line, blank ones
/// included. Returns the new text and the remapped `start..end` selection.
///
/// The opening marker is always inserted/removed at column 0, regardless of a
/// line's own indentation — a deliberate simplification, not an oversight:
/// it lets the cursor/selection remap below reuse exactly
/// `indent_selected_lines`' already-proven-correct "touched line +
/// per-line delta" shape, rather than a second bespoke one that has to
/// separately account for a cursor sitting inside a line's leading
/// whitespace. The tradeoff is that the comment marker doesn't line up
/// with an indented line's code — acceptable for a `Ctrl+/` toggle.
pub(in crate::widgets::editor) fn toggle_line_comments(
    text: &str,
    start_char: usize,
    end_char: usize,
    comments: &fg_extension::CommentTokens,
) -> Option<(String, usize, usize)> {
    let (open, close): (Vec<char>, Option<Vec<char>>) = match (&comments.line, &comments.block) {
        (Some(line), _) => (line.chars().collect(), None),
        (None, Some((open, close))) => (open.chars().collect(), Some(close.chars().collect())),
        (None, None) => return None,
    };
    let prefix: Vec<char> = open.iter().copied().chain(std::iter::once(' ')).collect();
    let suffix: Option<Vec<char>> = close.as_ref().map(|c| std::iter::once(' ').chain(c.iter().copied()).collect());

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

    let line_end_of = |s: usize| chars[s..].iter().position(|&c| c == '\n').map_or(n, |off| s + off);
    // The line without its trailing whitespace, where a closing marker sits.
    let content_end_of = |s: usize| {
        let e = line_end_of(s);
        s + chars[s..e].iter().rposition(|&c| c != ' ' && c != '\t').map_or(0, |i| i + 1)
    };
    let is_commented = |s: usize| {
        let line = &chars[s..content_end_of(s)];
        line.starts_with(&open)
            && close
                .as_ref()
                .is_none_or(|close| line.len() >= open.len() + close.len() && line.ends_with(close))
    };
    let is_blank = |s: usize| chars[s..line_end_of(s)].iter().all(|&c| c == ' ' || c == '\t');

    let mut any_non_blank = false;
    let mut all_commented = true;
    for &s in &touched {
        if !is_blank(s) {
            any_non_blank = true;
            all_commented &= is_commented(s);
        }
    }
    let uncomment = any_non_blank && all_commented;

    let mut result: Vec<char> = Vec::with_capacity(n + touched.len() * (prefix.len() + suffix.as_ref().map_or(0, Vec::len)));
    // Per changed line: its start, the characters added (or, negative,
    // removed) before its text, in all, and its new length.
    let mut line_deltas: Vec<(usize, i64, i64, usize)> = Vec::with_capacity(touched.len());

    let mut pos = 0usize;
    loop {
        let line_end = line_end_of(pos);
        let has_newline = line_end < n;

        if touched.binary_search(&pos).is_ok() {
            if uncomment && is_commented(pos) {
                let content_end = content_end_of(pos);
                let mut body_start = pos + open.len();
                if chars.get(body_start) == Some(&' ') {
                    body_start += 1;
                }
                let mut body_end = match &close {
                    Some(close) => content_end - close.len(),
                    None => line_end,
                };
                if close.is_some() && body_end > body_start && chars[body_end - 1] == ' ' {
                    body_end -= 1;
                }
                let body_end = body_end.max(body_start);
                let before = result.len();
                result.extend_from_slice(&chars[body_start..body_end]);
                if close.is_some() {
                    result.extend_from_slice(&chars[content_end..line_end]);
                }
                let new_len = result.len() - before;
                line_deltas.push((
                    pos,
                    -((body_start - pos) as i64),
                    new_len as i64 - (line_end - pos) as i64,
                    new_len,
                ));
            } else if !uncomment {
                let before = result.len();
                result.extend_from_slice(&prefix);
                result.extend_from_slice(&chars[pos..line_end]);
                if let Some(suffix) = &suffix {
                    result.extend_from_slice(suffix);
                }
                let new_len = result.len() - before;
                line_deltas.push((pos, prefix.len() as i64, new_len as i64 - (line_end - pos) as i64, new_len));
            } else {
                // Uncomment mode, but this touched line (necessarily
                // blank — `uncomment` requires every *non-blank* touched
                // line to already be commented) has nothing to remove.
                result.extend_from_slice(&chars[pos..line_end]);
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
        let mut this_line = None;
        for &(line_start, prefix_delta, total_delta, new_len) in &line_deltas {
            if line_start < p_line_start {
                delta_before += total_delta;
            } else if line_start == p_line_start {
                this_line = Some((prefix_delta, new_len));
            }
        }
        let column = p - p_line_start;
        let new_column = match this_line {
            None => column,
            Some((prefix_delta, new_len)) if uncomment => column.saturating_sub((-prefix_delta) as usize).min(new_len),
            Some(_) if column == 0 => 0,
            // A caret at the end of a wrapped line stays before the closing
            // marker.
            Some((prefix_delta, _)) => column + prefix_delta as usize,
        };
        (p_line_start as i64 + delta_before + new_column as i64) as usize
    };

    let new_start = remap(start_char);
    let new_end = remap(end_char);

    Some((result.into_iter().collect(), new_start, new_end))
}
