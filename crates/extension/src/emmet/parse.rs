//! Reads an abbreviation into a tree.

use super::MarkupStyle;
use super::snippets;

/// The most copies of a node: `li*1000`.
const MOST_COPIES: usize = 1000;

#[derive(Debug, Clone, Default)]
pub(super) struct Element {
    /// Empty when it is implied (`.item`) or there is none (`{text}`).
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub text: Option<String>,
    /// `br/`.
    pub closes_itself: bool,
}

impl Element {
    pub fn is_text(&self) -> bool {
        self.name.is_empty() && self.attributes.is_empty() && self.text.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Attribute {
    pub name: String,
    /// `None` when nothing is said of it: `[href]`.
    pub value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Value {
    Text(String),
    /// Written in braces: `[onClick={save}]`.
    Code(String),
}

#[derive(Debug)]
pub(super) struct Node {
    /// `None` for a group, `(...)`.
    pub element: Option<Element>,
    parent: usize,
    pub children: Vec<usize>,
    pub copies: Option<usize>,
}

/// The nodes, the first a group that holds the others.
pub(super) type Nodes = Vec<Node>;

struct Parser<'a> {
    rest: &'a str,
    style: MarkupStyle,
    is_component: &'a dyn Fn(&str) -> bool,
}

pub(super) fn parse(text: &str, style: MarkupStyle, is_component: &dyn Fn(&str) -> bool) -> Option<Nodes> {
    // Text alone is no abbreviation, and a `[note]` is more likely text.
    if text.starts_with(['{', '[']) {
        return None;
    }
    let mut parser = Parser { rest: text, style, is_component };
    let mut nodes = vec![Node { element: None, parent: 0, children: Vec::new(), copies: None }];
    // The group the next node is in, and the node it is put into.
    let mut groups = vec![0];
    let mut parent = 0;
    loop {
        if parser.take('(') {
            parent = add(&mut nodes, parent, None);
            groups.push(parent);
            continue;
        }
        let element = parser.element()?;
        let mut last = add(&mut nodes, parent, Some(element));
        nodes[last].copies = parser.copies()?;
        while parser.take(')') {
            last = groups.pop().filter(|_| !groups.is_empty())?;
            nodes[last].copies = parser.copies()?;
            parent = nodes[last].parent;
        }
        if parser.rest.is_empty() {
            return (groups.len() == 1).then_some(nodes);
        }
        if parser.take('>') {
            if nodes[last].element.as_ref().is_none_or(Element::is_text) {
                return None;
            }
            parent = last;
        } else if parser.take('^') {
            loop {
                if !groups.contains(&parent) {
                    parent = nodes[parent].parent;
                }
                if !parser.take('^') {
                    break;
                }
            }
        } else if !parser.take('+') {
            return None;
        }
    }
}

fn add(nodes: &mut Nodes, parent: usize, element: Option<Element>) -> usize {
    nodes.push(Node { element, parent, children: Vec::new(), copies: None });
    let added = nodes.len() - 1;
    nodes[parent].children.push(added);
    added
}

impl<'a> Parser<'a> {
    fn take(&mut self, c: char) -> bool {
        let rest = self.rest.strip_prefix(c);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn take_while(&mut self, fits: impl Fn(char) -> bool) -> &'a str {
        let end = self.rest.find(|c| !fits(c)).unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }

    /// The `*3` after a node, `Some(None)` without one.
    fn copies(&mut self) -> Option<Option<usize>> {
        if !self.take('*') {
            return Some(None);
        }
        let count = self.take_while(|c| c.is_ascii_digit()).parse().ok()?;
        (1..=MOST_COPIES).contains(&count).then_some(Some(count))
    }

    fn name(&mut self) -> String {
        let of_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '$');
        let mut name = self.take_while(of_name).to_string();
        // The members of a component: `Menu.Item`, not a class.
        while self.style != MarkupStyle::Html
            && name.starts_with(char::is_uppercase)
            && self.rest.strip_prefix('.').is_some_and(|rest| rest.starts_with(char::is_uppercase))
        {
            self.take('.');
            name.push('.');
            name.push_str(self.take_while(of_name));
        }
        name
    }

    /// A class or an id, which may hold a number: `item$@-`.
    fn word(&mut self) -> Option<String> {
        let mut word = String::new();
        loop {
            word.push_str(self.take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '$')));
            if !(word.ends_with('$') && self.take('@')) {
                break;
            }
            word.push('@');
        }
        (!word.is_empty()).then_some(word)
    }

    fn element(&mut self) -> Option<Element> {
        let before = self.rest.len();
        let mut element = Element { name: self.name(), ..Element::default() };
        // `ul+` at the end is a snippet's name.
        if self.rest == "+" && snippets::find(&format!("{}+", element.name)).is_some() {
            self.take('+');
            element.name.push('+');
        }
        let is_known = snippets::is_known(&element.name, self.style)
            || (self.style != MarkupStyle::Html
                && element.name.starts_with(char::is_uppercase)
                && !element.name.contains(':')
                && (self.is_component)(&element.name));
        if !element.name.is_empty() && !is_known {
            return None;
        }
        let mut classes: Vec<String> = Vec::new();
        loop {
            if self.take('.') {
                classes.push(self.word()?);
            } else if self.take('#') {
                let id = self.word()?;
                element.attributes.push(Attribute { name: "id".to_string(), value: Some(Value::Text(id)) });
            } else if self.take('[') {
                self.attributes(&mut element.attributes)?;
            } else if element.text.is_none() && self.rest.starts_with('{') {
                element.text = Some(self.braces()?);
            } else {
                break;
            }
        }
        if !classes.is_empty() {
            let class = Attribute { name: "class".to_string(), value: Some(Value::Text(classes.join(" "))) };
            element.attributes.push(class);
        }
        let is_there = self.rest.len() < before;
        element.closes_itself = self.take('/');
        is_there.then_some(element)
    }

    /// What is in the `{...}` next.
    fn braces(&mut self) -> Option<String> {
        self.take('{').then_some(())?;
        let mut depth = 1;
        let mut text = String::new();
        let mut chars = self.rest.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => {
                    // The `$` keeps its mark: it is no number.
                    let (_, next) = chars.next()?;
                    text.extend((next == '$').then_some('\\').into_iter().chain([next]));
                    continue;
                }
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                self.rest = &self.rest[at + 1..];
                return Some(text);
            }
            text.push(c);
        }
        None
    }

    /// What follows a `[`, up to its `]`.
    fn attributes(&mut self, attributes: &mut Vec<Attribute>) -> Option<()> {
        loop {
            self.take_while(char::is_whitespace);
            if self.take(']') {
                return Some(());
            }
            let name = self.take_while(|c| !c.is_whitespace() && !"=[]{}\"'<>".contains(c)).to_string();
            if name.is_empty() {
                return None;
            }
            let value = if !self.take('=') {
                None
            } else if self.rest.starts_with('{') {
                Some(Value::Code(self.braces()?))
            } else if let Some(quote) = self.rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                self.take(quote);
                let value = self.take_while(|c| c != quote).to_string();
                self.take(quote).then_some(())?;
                Some(Value::Text(value))
            } else {
                Some(Value::Text(self.take_while(|c| !c.is_whitespace() && c != ']').to_string()))
            };
            attributes.push(Attribute { name, value });
        }
    }
}
