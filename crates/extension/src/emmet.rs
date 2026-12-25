//! Emmet abbreviations: `ul>li.item$*3` stands for the markup it describes.
//! For the extensions whose languages have tags (HTML, JSX, Svelte).
//!
//! What is written follows Emmet's own defaults: its operators, numbering,
//! implied tag names, HTML snippets, and which elements get a line of their own.

mod lorem;
mod parse;
mod render;
mod snippets;

/// How the markup is spelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkupStyle {
    Html,
    /// `className`, `<br />`, `onClick={...}`, `<Menu.Item>`.
    Jsx,
    /// HTML's, with `{...}` for values and components among the tags.
    Svelte,
}

/// What an abbreviation stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Abbreviation {
    /// The byte of the source it starts at. It ends at the caret.
    pub start: usize,
    /// Its markup, with a `\t` for each level of indentation and `${cursor}`
    /// where the caret goes.
    pub text: String,
    /// Whether it is a tag's name alone (letters, digits and `-`), which may as well be a plain word.
    pub is_plain_name: bool,
}

/// The longest one looked at: asked for on a keystroke.
const LONGEST: usize = 500;

/// Where an abbreviation may start in `line`, the text of a line up to the
/// caret: at its beginning, or after the tags there.
pub fn abbreviation_start(line: &str) -> Option<usize> {
    if line.len() > LONGEST {
        return None;
    }
    let mut rest = line.trim_start();
    while rest.starts_with('<') {
        rest = rest[tag_length(rest)?..].trim_start();
    }
    (!rest.is_empty()).then(|| line.len() - rest.len())
}

/// The length of the tag that `text` begins with.
fn tag_length(text: &str) -> Option<usize> {
    let mut quote = None;
    let mut braces = 0usize;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{') => braces += 1,
            (None, '}') => braces = braces.saturating_sub(1),
            (None, '>') if braces == 0 => return Some(at + 1),
            _ => {}
        }
    }
    None
}

/// The markup `abbreviation` stands for, and whether it is a name alone. `None`
/// when it is not one, or names a tag nobody knows: it is more likely text.
/// `parent` is the element it is written in, which tells what `.item` is.
/// `is_component` says whether a capitalized name is a tag, asked where the
/// `style` has components.
pub fn expand(
    abbreviation: &str,
    style: MarkupStyle,
    parent: Option<&str>,
    is_component: &dyn Fn(&str) -> bool,
) -> Option<(String, bool)> {
    if abbreviation.len() > LONGEST {
        return None;
    }
    if style == MarkupStyle::Html && matches!(abbreviation, "!" | "html:5") {
        return Some((snippets::DOCUMENT.to_string(), false));
    }
    let tree = parse::parse(abbreviation, style, is_component)?;
    let text = render::render(&tree, style, parent)?;
    Some((text, abbreviation.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')))
}

#[cfg(test)]
#[path = "emmet_test.rs"]
mod emmet_test;
