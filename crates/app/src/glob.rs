//! Globs as regexes: the one converter behind LSP file watchers
//! (`lsp_state/file_watchers.rs`) and find in files' include/exclude fields
//! (`PathFilter`).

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

/// A find-in-files include or exclude field: comma-separated globs over a
/// path relative to the project root, `/`-separated. A glob with no `/`
/// matches at any depth (`*.java`, `target`), and a glob naming a folder
/// takes in everything below it (`src/main`, `node_modules`).
#[derive(Clone, Debug)]
pub struct PathFilter {
    globs: Vec<Regex>,
}

impl PathFilter {
    /// `Ok(None)` for a field with no globs; `Err` with the first glob that
    /// does not compile.
    pub fn parse(field: &str) -> Result<Option<Self>, String> {
        let mut globs = Vec::new();
        for glob in split_outside_braces(field) {
            let glob = glob.trim().trim_start_matches("./").trim_end_matches('/');
            if glob.is_empty() {
                continue;
            }
            let glob = if glob.contains('/') {
                glob.trim_start_matches('/').to_string()
            } else {
                format!("**/{glob}")
            };
            let whole = glob_regex(&glob).ok_or_else(|| glob.clone())?;
            let below = glob_regex(&format!("{glob}/**")).ok_or_else(|| glob.clone())?;
            globs.push(whole);
            globs.push(below);
        }
        Ok((!globs.is_empty()).then_some(Self { globs }))
    }

    /// Whether `relative` (`src/main/A.java`) is one of the field's paths.
    pub fn matches(&self, relative: &str) -> bool {
        self.globs.iter().any(|glob| glob.is_match(relative))
    }
}

/// `a, {b,c}` as `a` and `{b,c}`: a comma inside braces is the glob's own.
fn split_outside_braces(field: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (at, c) in field.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&field[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&field[start..]);
    parts
}

#[cfg(test)]
#[path = "glob_test.rs"]
mod glob_test;
