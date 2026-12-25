//! Writes the markup an abbreviation's tree stands for.

use super::parse::{Attribute, Element, Nodes, Value, parse};
use super::{MarkupStyle, lorem, snippets};
use crate::html_names;

const CURSOR: &str = "${cursor}";

/// The most elements written: `*` within `*` grows fast.
const MOST_ELEMENTS: usize = 2000;

/// Elements that share a line with what is around them.
const INLINE: &[&str] = &[
    "a", "abbr", "acronym", "b", "bdo", "big", "br", "button", "cite", "code", "del", "dfn", "em", "i", "iframe", "img",
    "input", "ins", "kbd", "label", "map", "object", "q", "s", "samp", "select", "small", "span", "strike", "strong",
    "sub", "sup", "textarea", "tt", "u", "var",
];

/// So many inline elements in a row get a line each.
const INLINE_IN_A_ROW: usize = 3;

/// An element as it is written, its copies made.
#[derive(Default)]
struct Written {
    /// Empty for text alone.
    name: String,
    attributes: Vec<Attribute>,
    text: String,
    closes_itself: bool,
    children: Vec<Written>,
}

/// Which copy is being made, and of how many.
#[derive(Clone, Copy)]
struct Copy {
    index: usize,
    of: usize,
}

pub(super) fn render(nodes: &Nodes, style: MarkupStyle, parent: Option<&str>) -> Option<String> {
    let mut left = MOST_ELEMENTS;
    let mut written = Vec::new();
    make(nodes, 0, parent, Copy { index: 1, of: 1 }, style, &mut left, &mut written)?;
    let mut writer = Writer { out: String::new(), style, has_cursor: false };
    writer.siblings(&written, None, 0);
    if !writer.has_cursor {
        writer.out.push_str(CURSOR);
    }
    Some(writer.out)
}

/// Adds the copies of the node `id` to `into`; of a group, what it holds.
fn make(
    nodes: &Nodes,
    id: usize,
    parent: Option<&str>,
    copy: Copy,
    style: MarkupStyle,
    left: &mut usize,
    into: &mut Vec<Written>,
) -> Option<()> {
    let node = &nodes[id];
    for index in 1..=node.copies.unwrap_or(1) {
        let copy = node.copies.map_or(copy, |of| Copy { index, of });
        let Some(element) = &node.element else {
            for child in &node.children {
                make(nodes, *child, parent, copy, style, left, into)?;
            }
            continue;
        };
        *left = left.checked_sub(1)?;
        let mut written = write_element(element, node.copies.is_some(), parent, copy, style)?;
        let innermost = innermost(&mut written);
        let name = innermost.name.clone();
        let mut children = Vec::new();
        for child in &node.children {
            make(nodes, *child, Some(&name), copy, style, left, &mut children)?;
        }
        innermost.children.extend(children);
        into.push(written);
    }
    Some(())
}

/// Where the children of a snippet go: `ul+>a` has its link in the `li`.
fn innermost(written: &mut Written) -> &mut Written {
    if written.children.is_empty() {
        return written;
    }
    innermost(written.children.last_mut().expect("it has some"))
}

fn write_element(element: &Element, is_copied: bool, parent: Option<&str>, copy: Copy, style: MarkupStyle) -> Option<Written> {
    if let Some(count) = lorem::words_asked(&element.name) {
        // Copies of a text are paragraphs, list items...
        let name = if is_copied { implied_name(parent).to_string() } else { String::new() };
        return Some(Written { name, text: lorem::sentence(count, copy.index), ..Written::default() });
    }
    let text = element.text.as_deref().map(|text| numbered(text, copy)).unwrap_or_default();
    if element.is_text() {
        return Some(Written { text, ..Written::default() });
    }
    let own = element.attributes.iter().map(|attribute| numbered_attribute(attribute, copy));
    let mut written = match snippets::find(&element.name) {
        Some(snippet) => {
            let nodes = parse(snippet, style, &|_| false)?;
            let mut made = Vec::new();
            for root in &nodes[0].children {
                make_plain(&nodes, *root, &mut made);
            }
            made.pop()?
        }
        None if element.name.is_empty() => Written { name: implied_name(parent).to_string(), ..Written::default() },
        None => Written { name: numbered(&element.name, copy), ..Written::default() },
    };
    for attribute in own {
        match written.attributes.iter_mut().find(|known| known.name == attribute.name) {
            Some(known) => *known = attribute,
            None => written.attributes.push(attribute),
        }
    }
    innermost(&mut written).text = text;
    written.closes_itself = element.closes_itself;
    Some(written)
}

/// A snippet's own element: no copies, no numbers.
fn make_plain(nodes: &Nodes, id: usize, into: &mut Vec<Written>) {
    let node = &nodes[id];
    let Some(element) = &node.element else { return };
    let mut children = Vec::new();
    for child in &node.children {
        make_plain(nodes, *child, &mut children);
    }
    into.push(Written { name: element.name.clone(), attributes: element.attributes.clone(), children, ..Written::default() });
}

/// What `.item` is in a `parent`.
fn implied_name(parent: Option<&str>) -> &'static str {
    match parent.unwrap_or_default() {
        "ul" | "ol" | "menu" => "li",
        "table" | "thead" | "tbody" | "tfoot" => "tr",
        "tr" => "td",
        "colgroup" => "col",
        "select" | "optgroup" | "datalist" => "option",
        "audio" | "video" | "picture" => "source",
        "object" => "param",
        "map" => "area",
        "p" => "span",
        parent if INLINE.contains(&parent) => "span",
        _ => "div",
    }
}

fn numbered_attribute(attribute: &Attribute, copy: Copy) -> Attribute {
    let value = attribute.value.as_ref().map(|value| match value {
        Value::Text(text) => Value::Text(numbered(text, copy)),
        Value::Code(code) => Value::Code(code.clone()),
    });
    Attribute { name: attribute.name.clone(), value }
}

/// `text` with the number of `copy` for each run of `$`, of as many digits:
/// `$$` is 01, `$@-` counts down and `$@3` starts at 3.
fn numbered(text: &str, copy: Copy) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['$', '\\']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix('\\') {
            let is_mark = after.starts_with('$');
            out.push(if is_mark { '$' } else { '\\' });
            rest = &after[usize::from(is_mark)..];
            continue;
        }
        let after = rest.trim_start_matches('$');
        let digits = rest.len() - after.len();
        rest = after;
        let mut counts_down = false;
        let mut from = 1;
        if let Some(after) = rest.strip_prefix('@') {
            let after = after.strip_prefix('-').inspect(|_| counts_down = true).unwrap_or(after);
            let number = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            from = after[..number].parse().unwrap_or(1);
            rest = &after[number..];
        }
        let steps = if counts_down { copy.of - copy.index } else { copy.index - 1 };
        out.push_str(&format!("{:0digits$}", from + steps));
    }
    out.push_str(rest);
    out
}

struct Writer {
    out: String,
    style: MarkupStyle,
    has_cursor: bool,
}

impl Writer {
    fn cursor(&mut self) {
        if !self.has_cursor {
            self.out.push_str(CURSOR);
            self.has_cursor = true;
        }
    }

    fn new_line(&mut self, level: usize) {
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n('\t', level));
    }

    /// Writes `siblings`; tells whether one of them got a line of its own.
    fn siblings(&mut self, siblings: &[Written], parent: Option<&Written>, level: usize) -> bool {
        let own_lines: Vec<bool> = (0..siblings.len()).map(|at| has_own_line(siblings, at)).collect();
        for (at, (sibling, own_line)) in siblings.iter().zip(&own_lines).enumerate() {
            if *own_line && (at > 0 || parent.is_some()) {
                self.new_line(level);
            }
            self.element(sibling, level);
        }
        own_lines.contains(&true)
    }

    fn element(&mut self, element: &Written, level: usize) {
        if element.name.is_empty() {
            self.out.push_str(&element.text);
            return;
        }
        self.out.push('<');
        self.out.push_str(&element.name);
        for attribute in &element.attributes {
            self.attribute(attribute);
        }
        let is_void = html_names::VOID_TAGS.contains(&element.name.as_str());
        if is_void || element.closes_itself {
            let has_slash = !is_void || self.style == MarkupStyle::Jsx;
            self.out.push_str(if has_slash { " />" } else { ">" });
            return;
        }
        self.out.push('>');
        self.out.push_str(&element.text);
        if element.children.is_empty() {
            if element.text.is_empty() {
                self.cursor();
            }
        } else if self.siblings(&element.children, Some(element), level + 1) {
            self.new_line(level);
        }
        self.out.push_str("</");
        self.out.push_str(&element.name);
        self.out.push('>');
    }

    fn attribute(&mut self, attribute: &Attribute) {
        self.out.push(' ');
        let name = match self.style {
            MarkupStyle::Jsx => html_names::in_jsx(&attribute.name),
            _ => attribute.name.clone(),
        };
        self.out.push_str(&name);
        match &attribute.value {
            None if html_names::is_boolean(&attribute.name) => {}
            None => {
                self.out.push_str("=\"");
                self.cursor();
                self.out.push('"');
            }
            Some(Value::Code(code)) if self.style != MarkupStyle::Html => self.out.push_str(&format!("={{{code}}}")),
            Some(Value::Code(text) | Value::Text(text)) => self.out.push_str(&format!("=\"{text}\"")),
        }
    }
}

/// Whether the sibling `at` is written on a line of its own: a block is, and
/// so is an inline element among blocks, among many, or around a block.
fn has_own_line(siblings: &[Written], at: usize) -> bool {
    let is_inline = |element: &Written| element.name.is_empty() || INLINE.contains(&element.name.as_str());
    let element = &siblings[at];
    if !is_inline(element) {
        return true;
    }
    let before = siblings[..at].iter().rev().take_while(|sibling| is_inline(sibling)).count();
    let after = siblings[at + 1..].iter().take_while(|sibling| is_inline(sibling)).count();
    let touches_a_block = before < at || at + 1 + after < siblings.len();
    let is_many = siblings[at - before..=at + after].iter().filter(|sibling| !sibling.name.is_empty()).count() >= INLINE_IN_A_ROW;
    touches_a_block || is_many || (0..element.children.len()).any(|child| has_own_line(&element.children, child))
}
