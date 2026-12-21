//! Globs as regexes, for the files LSP servers ask to watch
//! (`lsp_state/file_watchers.rs`).

use regex::Regex;

/// An LSP glob as a regex: `*` any run within one path segment, `**` any
/// number of segments, `?` one character, `{a,b}` either, `[...]`/`[!...]`
/// a character class. `None` for one the regex engine refuses (an unclosed
/// class).
pub(crate) fn glob_regex(glob: &str) -> Option<Regex> {
    let mut regex = String::from("^");
    let mut chars = glob.chars().peekable();
    let mut in_braces = 0;
    while let Some(c) = chars.next() {
        match c {
            '*' if chars.peek() == Some(&'*') => {
                chars.next();
                if chars.peek() == Some(&'/') {
                    chars.next();
                    regex.push_str("(?:.*/)?");
                } else {
                    regex.push_str(".*");
                }
            }
            '*' => regex.push_str("[^/]*"),
            '?' => regex.push_str("[^/]"),
            '{' => {
                in_braces += 1;
                regex.push_str("(?:");
            }
            '}' if in_braces > 0 => {
                in_braces -= 1;
                regex.push(')');
            }
            ',' if in_braces > 0 => regex.push('|'),
            '[' => {
                regex.push('[');
                if chars.peek() == Some(&'!') {
                    chars.next();
                    regex.push('^');
                }
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    if c == '\\' || c == '[' {
                        regex.push('\\');
                    }
                    regex.push(c);
                }
                regex.push(']');
            }
            c => regex.push_str(&regex::escape(&c.to_string())),
        }
    }
    regex.push('$');
    regex::RegexBuilder::new(&regex)
        .case_insensitive(cfg!(windows))
        .build()
        .ok()
}

#[cfg(test)]
#[path = "glob_test.rs"]
mod glob_test;
