//! JSON with comments and trailing commas, which many tools read their
//! configuration as.

/// `text` with its `//` and `/* */` comments blanked out and the commas
/// before a closing `}` or `]` dropped, so it parses as plain JSON. Strings
/// are left as they are, `"//"` in one included.
pub fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // Where a comma waits to be written: dropped if the next token closes.
    let mut pending_comma: Option<usize> = None;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                flush_comma(&mut out, &mut pending_comma);
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                out.push(escaped);
                            }
                        }
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            ',' => {
                flush_comma(&mut out, &mut pending_comma);
                pending_comma = Some(out.len());
            }
            '}' | ']' => {
                pending_comma = None;
                out.push(c);
            }
            c if c.is_whitespace() => out.push(c),
            c => {
                flush_comma(&mut out, &mut pending_comma);
                out.push(c);
            }
        }
    }
    out
}

/// Writes a waiting comma back where it stood, now that a token follows it.
fn flush_comma(out: &mut String, pending: &mut Option<usize>) {
    if let Some(at) = pending.take() {
        out.insert(at, ',');
    }
}

#[cfg(test)]
#[path = "json_comments_test.rs"]
mod json_comments_test;
