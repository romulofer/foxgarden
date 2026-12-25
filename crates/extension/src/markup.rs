//! Tags, for the extensions whose languages have them (HTML, JSX, Svelte):
//! the end tag a just-typed `>` or `</` calls for, and what part of a start
//! tag the caret is in. The extension says what its grammar calls them.

use tree_sitter::{Node, Tree};

use crate::{TagClose, Walk, walk_tree};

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
            let name = self.innermost_open(tree, source, byte - 2)?;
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

    /// The name of the last tag before `byte` still waiting for its end tag.
    /// Counted from the tags themselves rather than from the elements, since
    /// the `</` being typed leaves the parser's elements unreliable.
    fn innermost_open<'s>(&self, tree: &Tree, source: &'s str, byte: usize) -> Option<&'s str> {
        let mut open: Vec<&str> = Vec::new();
        walk_tree(tree.root_node(), |node, _| {
            if node.start_byte() >= byte {
                return Walk::Stop;
            }
            if self.is_end(node) {
                let name = self.name(node, source);
                if let Some(at) = name.and_then(|name| open.iter().rposition(|other| self.same(other, name))) {
                    open.truncate(at);
                }
                return Walk::Skip;
            }
            // One the caret is in is not open yet.
            if node.kind() == self.start && node.end_byte() <= byte {
                open.extend(self.name(node, source).filter(|name| !self.is_void(name)));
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
            Within::Tag(None) | Within::Code => return None,
            Within::Tag(Some(part)) => return Some(TagPart { start: open + 1 + part.start, ..part }),
            Within::Nothing => {}
        }
    }
    None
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
    let part = |kind, start| Some(TagPart { kind, start });
    let mut quote: Option<char> = None;
    let mut typed = part(TagPartKind::TagName, 0);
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
        match quote {
            Some(open) if c == open => {
                quote = None;
                typed = None;
            }
            // A class list, or a path: what is typed is its last part.
            Some(_) if c.is_whitespace() || c == '/' => typed = part(TagPartKind::QuotedValue, next),
            Some(_) => {}
            None if c == '>' => return Within::Nothing,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                typed = part(TagPartKind::QuotedValue, next);
            }
            None if c.is_whitespace() => typed = part(TagPartKind::Attribute, next),
            None if c == '=' => typed = part(TagPartKind::BareValue, next),
            None if c == '/' => typed = None,
            None => {}
        }
        at = next;
    }
    Within::Tag(typed)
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
