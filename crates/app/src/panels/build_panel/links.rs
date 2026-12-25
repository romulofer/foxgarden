//! The addresses in a line of output: a dev server's `http://localhost:5173/`.

use std::ops::Range;

const SCHEMES: [&str; 2] = ["http://", "https://"];

/// Where `text` holds web addresses, in bytes. What closes the sentence or the
/// brackets around one is not part of it.
pub(super) fn links(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = SCHEMES.iter().filter_map(|scheme| text[at..].find(scheme)).min().map(|start| at + start) {
        let ends = |c: char| c.is_whitespace() || c.is_control() || "<>\"'`|".contains(c);
        let written = text[start..].find(ends).map_or(&text[start..], |len| &text[start..start + len]);
        let link = without_what_closes(written);
        if !SCHEMES.contains(&link) && !SCHEMES.contains(&written) {
            found.push(start..start + link.len());
        }
        at = start + written.len();
    }
    found
}

fn without_what_closes(mut link: &str) -> &str {
    loop {
        let shorter = match link.chars().last() {
            Some('.' | ',' | ';' | ':' | '!' | '?') => &link[..link.len() - 1],
            Some(')') if link.matches('(').count() < link.matches(')').count() => &link[..link.len() - 1],
            // An IPv6 host has brackets of its own.
            Some(']') if link.matches('[').count() < link.matches(']').count() => &link[..link.len() - 1],
            _ => return link,
        };
        link = shorter;
    }
}

#[cfg(test)]
#[path = "links_test.rs"]
mod links_test;
