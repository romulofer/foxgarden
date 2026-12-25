//! Tags, for the extensions whose languages have them (HTML, JSX, Svelte):
//! the end tag a just-typed `>` or `</` calls for, and what part of a start
//! tag the caret is in. The extension says what its grammar calls them.

use tree_sitter::{Node, Tree};

use crate::emmet::{self, Abbreviation, MarkupStyle};
use crate::html_names;
use crate::{MarkupName, TagClose, Walk, walk_tree};

/// What a grammar calls the parts of an element.
#[derive(Debug, Clone, Copy)]
pub struct TagKinds {
    pub start: &'static str,
    pub end: &'static [&'static str],
    /// Elements with no end tag.
    pub void_elements: &'static [&'static str],
    /// Whether `<DIV>` and `</div>` are the same tag.
    pub ignores_case: bool,
    /// Whether a tag may have no name: JSX's `<>` and `</>`.
    pub has_fragments: bool,
}

impl TagKinds {
    fn is_end(&self, node: Node) -> bool {
        self.end.contains(&node.kind())
    }

    fn same(&self, a: &str, b: &str) -> bool {
        if self.ignores_case { a.eq_ignore_ascii_case(b) } else { a == b }
    }

    fn is_void(&self, name: &str) -> bool {
        self.void_elements.iter().any(|void| self.same(void, name))
    }

    /// The name written in `tag`, read from its text: a grammar has several
    /// kinds of node for one.
    fn name<'s>(&self, tag: Node, source: &'s str) -> Option<&'s str> {
        let text = source.get(tag.byte_range())?.strip_prefix('<')?;
        let text = text.strip_prefix('/').unwrap_or(text).trim_start();
        let end = text.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '/' | '{')).unwrap_or(text.len());
        (end > 0 || self.has_fragments).then(|| &text[..end])
    }

    /// What closes the tag the `>` or `</` before `byte` belongs to. The
    /// caller makes sure that it is markup, not a comment or a script.
    pub fn closing_tag(&self, tree: &Tree, source: &str, byte: usize) -> Option<TagClose> {
        let before = source.get(..byte)?;
        if before.ends_with("</") {
            let (name, _) = self.innermost_open(tree, source, byte - 2)?;
            return Some(end_typed(source, byte - 2..byte, &format!("</{name}>"), '>'));
        }
        if !before.ends_with('>') {
            return None;
        }
        let start = tree.root_node().descendant_for_byte_range(byte - 1, byte)?.parent()?;
        if start.kind() != self.start || start.end_byte() != byte {
            return None;
        }
        let name = self.name(start, source)?;
        (!self.is_void(name) && self.lacks_an_end(start, name, source))
            .then(|| TagClose { range: byte..byte, text: format!("</{name}>"), caret: byte })
    }

    /// Whether the element `start` opens, or one of the same name around it,
    /// has no end tag: in `<div><div></div>` the parser gives the end tag to
    /// the inner element, so it is the outer one that shows something is
    /// missing. A parser may also give it another element's: the `</p>` of
    /// `<p><b></p>`.
    fn lacks_an_end(&self, start: Node, name: &str, source: &str) -> bool {
        std::iter::successors(start.parent(), Node::parent).any(|around| {
            let mut cursor = around.walk();
            // An element holds one start tag and its end tag; what the parser
            // could not make elements of holds any number of either.
            let mut open = 0;
            for child in around.children(&mut cursor) {
                let is_start = child.kind() == self.start;
                let is_end = self.is_end(child) && !child.is_missing() && child.start_byte() < child.end_byte();
                if (is_start || is_end) && self.name(child, source).is_some_and(|other| self.same(other, name)) {
                    open += if is_start { 1 } else { -1 };
                }
            }
            open > 0
        })
    }

    /// The name of the last tag before `byte` still waiting for its end tag, and
    /// where that tag ends.
    /// Counted from the tags themselves rather than from the elements, since
    /// the `</` being typed leaves the parser's elements unreliable.
    pub fn innermost_open<'s>(&self, tree: &Tree, source: &'s str, byte: usize) -> Option<(&'s str, usize)> {
        let mut open: Vec<(&str, usize)> = Vec::new();
        walk_tree(tree.root_node(), |node, _| {
            if node.start_byte() >= byte {
                return Walk::Stop;
            }
            if self.is_end(node) {
                let name = self.name(node, source);
                if let Some(at) = name.and_then(|name| open.iter().rposition(|(other, _)| self.same(other, name))) {
                    open.truncate(at);
                }
                return Walk::Skip;
            }
            // One the caret is in is not open yet.
            if node.kind() == self.start && node.end_byte() <= byte {
                open.extend(self.name(node, source).filter(|name| !self.is_void(name)).map(|name| (name, node.end_byte())));
            }
            // A tag's attributes may hold elements of their own (JSX).
            Walk::Descend
        });
        open.pop()
    }
}

/// The edit that makes `end` of what was typed of it at `typed`. The `paired`
/// character the editor wrote after the caret goes, and an `end` already right
/// after it is typed over rather than doubled.
pub fn end_typed(source: &str, typed: std::ops::Range<usize>, end: &str, paired: char) -> TagClose {
    let after = &source[typed.end..];
    let kept = after.strip_prefix(paired).unwrap_or(after);
    let repeats = kept.get(..end.len()).is_some_and(|next| next.eq_ignore_ascii_case(end));
    let kept = if repeats { &kept[end.len()..] } else { kept };
    TagClose { range: typed.start..source.len() - kept.len(), text: end.to_string(), caret: typed.start + end.len() }
}

/// What `{...}` means inside a start tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagBraces {
    /// Nothing (HTML).
    Text,
    /// Code, but not within quotes (JSX).
    Code,
    /// Code, within quotes too (Svelte).
    CodeInQuotes,
}

/// The part of a start tag being typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagPart {
    pub kind: TagPartKind,
    /// The byte it starts at, the text's end when nothing is typed of it yet.
    /// Of a quoted value it is the last word, or path segment, that counts.
    pub start: usize,
    /// The byte the tag's name starts at.
    pub tag: usize,
    /// The byte the attribute starts at, of an attribute or its value.
    pub attribute: usize,
}

/// The name that `text` begins with, of a tag or an attribute.
fn leading_name(text: &str) -> &str {
    let ends = |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '/' | '{' | '=' | '"' | '\'');
    &text[..text.find(ends).unwrap_or(text.len())]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagPartKind {
    TagName,
    Attribute,
    /// A value written without quotes: `type=te`.
    BareValue,
    QuotedValue,
}

/// How far back a start tag is looked for: asked for on a keystroke.
const LONGEST_TAG: usize = 4096;

/// The part of a start tag being typed at the end of `before`, `None` outside
/// of one and in the code of its attributes. `opens_tag` says whether the `<`
/// at a byte opens a tag, where another character could stand for less-than.
pub fn tag_part_at(before: &str, braces: TagBraces, opens_tag: impl Fn(usize) -> bool) -> Option<TagPart> {
    match within(before, braces, opens_tag) {
        Within::Tag(part) => part,
        Within::Code | Within::Nothing => None,
    }
}

/// Whether the end of `before` is in a start tag, be it in the code of an
/// attribute: no place for another tag.
pub fn is_in_tag(before: &str, braces: TagBraces, opens_tag: impl Fn(usize) -> bool) -> bool {
    !matches!(within(before, braces, opens_tag), Within::Nothing)
}

fn within(before: &str, braces: TagBraces, opens_tag: impl Fn(usize) -> bool) -> Within {
    let mut from = before.len().saturating_sub(LONGEST_TAG);
    while !before.is_char_boundary(from) {
        from += 1;
    }
    let candidates = before[from..].rmatch_indices('<').map(|(at, _)| from + at);
    for open in candidates {
        let tag = &before[open + 1..];
        let names_a_tag = tag.is_empty() || tag.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$');
        if !names_a_tag || !opens_tag(open) {
            continue;
        }
        match part_of(tag, braces) {
            Within::Tag(Some(part)) => {
                let tag = open + 1;
                return Within::Tag(Some(TagPart {
                    kind: part.kind,
                    start: tag + part.start,
                    tag,
                    attribute: tag + part.attribute,
                }));
            }
            Within::Nothing => {}
            found => return found,
        }
    }
    Within::Nothing
}

/// Where the end of a text that begins with a tag's name is.
enum Within {
    /// In the tag, `None` right after something finished.
    Tag(Option<TagPart>),
    /// In the code of an attribute.
    Code,
    /// After the tag.
    Nothing,
}

fn part_of(tag: &str, braces: TagBraces) -> Within {
    let mut attribute = 0;
    let part = |kind, start, attribute| Some(TagPart { kind, start, tag: 0, attribute });
    let mut quote: Option<char> = None;
    let mut typed = part(TagPartKind::TagName, 0, 0);
    let mut at = 0;
    while let Some(c) = tag[at..].chars().next() {
        let next = at + c.len_utf8();
        let holds_code = match braces {
            TagBraces::Text => false,
            TagBraces::Code => quote.is_none(),
            TagBraces::CodeInQuotes => true,
        };
        if c == '{' && holds_code {
            let Some(length) = code_length(&tag[at..]) else { return Within::Code };
            at += length;
            typed = None;
            continue;
        }
        // The type arguments of a component: `<List<Order>`.
        if c == '<' && braces == TagBraces::Code && typed.is_some_and(|part| part.kind == TagPartKind::TagName) {
            let Some(length) = type_arguments_length(&tag[at..]) else { return Within::Code };
            at += length;
            typed = None;
            continue;
        }
        match quote {
            Some(open) if c == open => {
                quote = None;
                typed = None;
            }
            // A class list, or a path: what is typed is its last part.
            Some(_) if c.is_whitespace() || c == '/' => typed = part(TagPartKind::QuotedValue, next, attribute),
            Some(_) => {}
            None if c == '>' => return Within::Nothing,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                typed = part(TagPartKind::QuotedValue, next, attribute);
            }
            None if c.is_whitespace() => {
                attribute = next;
                typed = part(TagPartKind::Attribute, next, attribute);
            }
            None if c == '=' => typed = part(TagPartKind::BareValue, next, attribute),
            None if c == '/' => typed = None,
            None => {}
        }
        at = next;
    }
    Within::Tag(typed)
}

/// The length of the `<...>` that `text` begins with, `None` when its end is not
/// there yet. The `>` of an arrow is none of its own.
fn type_arguments_length(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if before != '=' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(at + 1);
        }
        before = c;
    }
    None
}

/// The names that fit the `part` of a tag being typed at the end of `before`,
/// as `style` spells them. Of a component nothing is known.
pub fn names_of_part(before: &str, part: TagPart, style: MarkupStyle) -> Vec<MarkupName> {
    let plain = |label: String| MarkupName { label, detail: None, written: None };
    let tag = leading_name(&before[part.tag..]);
    match part.kind {
        TagPartKind::TagName => html_names::TAGS.iter().chain(&["svg"]).map(|tag| plain((*tag).to_string())).collect(),
        _ if style != MarkupStyle::Html && !html_names::is_tag(tag) => Vec::new(),
        TagPartKind::Attribute => html_names::attributes_of(tag)
            .map(|attribute| {
                let label = if style == MarkupStyle::Jsx { html_names::in_jsx(attribute) } else { attribute.to_string() };
                let takes_code = style == MarkupStyle::Jsx && attribute.starts_with("on");
                let written = match (html_names::is_boolean(attribute), takes_code) {
                    (true, _) => None,
                    (false, true) => Some(format!("{label}={{${{cursor}}}}")),
                    (false, false) => Some(format!("{label}=\"${{cursor}}\"")),
                };
                MarkupName { label, detail: None, written }
            })
            .collect(),
        TagPartKind::BareValue | TagPartKind::QuotedValue => {
            let attribute = leading_name(&before[part.attribute..]);
            html_names::values_of(tag, attribute).iter().map(|value| plain((*value).to_string())).collect()
        }
    }
}

/// Where the entity being typed at the end of `before` starts: `&nb`. One
/// letter at least, as an `&` may be meant as it is.
pub fn entity_start(before: &str) -> Option<usize> {
    let word = before.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
    let is_name = before[word.len()..].starts_with(|c: char| c.is_ascii_alphabetic());
    (is_name && word.ends_with('&') && before.len() - word.len() < 10).then(|| word.len() - 1)
}

/// The entities HTML 4 has.
pub fn entity_names() -> Vec<MarkupName> {
    html_names::ENTITIES
        .iter()
        .map(|(name, stands_for)| MarkupName {
            label: format!("&{name};"),
            detail: (!stands_for.is_whitespace() && !stands_for.is_control()).then(|| stands_for.to_string()),
            written: None,
        })
        .collect()
}

/// The Emmet abbreviation that ends at `byte`. `element_around` tells the name
/// of the element that holds the byte it starts at, `Some(None)` for none, and
/// `None` where no tag may be written. It is asked last: most words are no
/// abbreviation.
pub fn abbreviation_at<'s>(
    source: &'s str,
    byte: usize,
    style: MarkupStyle,
    element_around: impl FnOnce(usize) -> Option<Option<&'s str>>,
) -> Option<Abbreviation> {
    let (before, after) = (source.get(..byte)?, source.get(byte..)?);
    if after.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_')) {
        return None;
    }
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let start = line_start + emmet::abbreviation_start(&before[line_start..])?;
    // A component is one the file names elsewhere: `X.com` is a site.
    let is_component = |name: &str| {
        let name = name.split('.').next().unwrap_or(name);
        let is_whole = |text: &str, at: usize| {
            let of_name = |c: char| c.is_alphanumeric() || c == '_';
            !text[..at].ends_with(of_name) && !text[at + name.len()..].starts_with(of_name)
        };
        [&before[..start], after].into_iter().any(|text| text.match_indices(name).any(|(at, _)| is_whole(text, at)))
    };
    let (_, is_plain_name) = emmet::expand(&before[start..], style, None, &is_component)?;
    let rest = after.lines().next().unwrap_or_default().trim();
    if is_plain_name && !(rest.is_empty() || rest.starts_with("</")) {
        return None;
    }
    let (text, _) = emmet::expand(&before[start..], style, element_around(start)?, &is_component)?;
    Some(Abbreviation { start, text, is_plain_name })
}

/// The length of the `{...}` that `text` begins with, `None` when its end is
/// not there yet. A brace within a string is not one of the code's.
fn code_length(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        at += c.len_utf8();
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            // One with no end on its line is an apostrophe in an element's text.
            '"' | '\'' => {
                let line = text[at..].lines().next().unwrap_or_default();
                at += string_end(line, c).unwrap_or(0);
            }
            '`' => at += string_end(&text[at..], c)?,
            _ => {}
        }
    }
    None
}

/// Where the string that `text` is the inside of ends, its `quote` included.
fn string_end(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            _ if c == quote => return Some(at + c.len_utf8()),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
#[path = "markup_test.rs"]
mod markup_test;
