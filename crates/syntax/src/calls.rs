//! Which call the caret writes the arguments of, for the popup that shows what
//! it takes. Told from the brackets of the tree, in any language: the popup
//! follows the caret with it whether a language server or an extension
//! (`Extension::call_targets`) says what is called.

use fg_core::Language;
use fg_extension::{CallTarget, TypeMember};
use tree_sitter::{Node, Tree};

use crate::providers::providers;

/// The arguments of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallArguments {
    /// Right after their opening parenthesis.
    pub start: usize,
    /// Which of them the caret is in, from 0.
    pub index: usize,
    /// Where that one starts: after the parenthesis or a comma.
    pub argument: usize,
}

/// The arguments `byte` is among, those of the innermost call. `None` too where
/// a block or a type begins between them and `byte`, as in a lambda with
/// statements.
pub fn call_arguments(tree: &Tree, source: &str, language: Language, byte: usize) -> Option<CallArguments> {
    arguments_in(tree, source, language, byte.min(source.len()), 0)
}

/// At embedding depth `depth`: what another language embeds (a Svelte
/// `<script>`) is told by that language's tree.
fn arguments_in(tree: &Tree, source: &str, language: Language, byte: usize, depth: usize) -> Option<CallArguments> {
    if depth < crate::injection::MAX_DEPTH {
        let window = byte.saturating_sub(1)..(byte + 1).min(source.len());
        for (embedded_tree, embedded) in crate::injection::embedded_trees(tree, source, language, window) {
            let root = embedded_tree.root_node();
            if root.start_byte() <= byte
                && byte <= root.end_byte()
                && let Some(arguments) = arguments_in(&embedded_tree, source, embedded, byte, depth + 1)
            {
                return Some(arguments);
            }
        }
    }
    host_arguments(tree, source, byte)
}

/// What has values between braces rather than statements or declarations.
const VALUES_IN_BRACES: &[&str] =
    &["object", "dictionary", "set", "array_initializer", "element_value_array_initializer", "table_constructor"];

fn host_arguments(tree: &Tree, source: &str, byte: usize) -> Option<CallArguments> {
    let mut container = tree.root_node().descendant_for_byte_range(byte, byte)?;
    let mut index = 0;
    // After the last comma before `byte`.
    let mut argument = None;
    loop {
        let is_block = !VALUES_IN_BRACES.contains(&container.kind());
        let mut depth = 0usize;
        for part in parts_before(container, byte).into_iter().rev().filter(|part| !part.is_named()) {
            match &source[part.byte_range()] {
                ")" | "]" | "}" => depth += 1,
                "(" | "[" | "{" if depth > 0 => depth -= 1,
                _ if depth > 0 => {}
                "," => {
                    index += 1;
                    argument.get_or_insert(part.end_byte());
                }
                "(" if is_called(tree, source, part) => {
                    return Some(CallArguments { start: part.end_byte(), index, argument: argument.unwrap_or(part.end_byte()) });
                }
                // The commas so far were between other brackets.
                "(" | "[" => (index, argument) = (0, None),
                "<" if container.child(0) == Some(part) => (index, argument) = (0, None),
                "{" if is_block => return None,
                "{" => (index, argument) = (0, None),
                ";" => return None,
                _ => {}
            }
        }
        container = container.parent()?;
    }
}

/// The children of `container` that end at `byte` or before, in place of each
/// piece of broken code its own.
fn parts_before(container: Node, byte: usize) -> Vec<Node> {
    fn children(node: Node, byte: usize) -> Vec<Node> {
        let mut cursor = node.walk();
        let before = node.children(&mut cursor).take_while(|child| child.start_byte() < byte);
        before.filter(|child| child.end_byte() <= byte).collect()
    }
    let mut parts = Vec::new();
    let mut next = children(container, byte);
    next.reverse();
    while let Some(part) = next.pop() {
        if part.is_error() {
            next.extend(children(part, byte).into_iter().rev());
        } else {
            parts.push(part);
        }
    }
    parts
}

/// Whether the parenthesis `open` comes after what can be called: a name, a
/// type with its arguments, or another call.
fn is_called(tree: &Tree, source: &str, open: Node) -> bool {
    if open.parent().is_some_and(|list| list.kind().contains("parameters")) {
        return false;
    }
    let before = source[..open.start_byte()].trim_end();
    let Some(last) = before.chars().next_back() else { return false };
    let Some(callee) = tree.root_node().descendant_for_byte_range(before.len() - last.len_utf8(), before.len()) else {
        return false;
    };
    match &source[callee.byte_range()] {
        ">" => callee.parent().and_then(|parent| parent.child(0)).is_some_and(|first| &source[first.byte_range()] == "<"),
        ")" | "]" | "this" | "super" => true,
        _ => callee.is_named() && !callee.is_extra(),
    }
}

/// What the word or operator that starts at `byte` may name of what extends a type
/// (`Extension::extension_targets`).
pub fn extension_targets(tree: &Tree, source: &str, language: Language, byte: usize) -> Vec<Vec<CallTarget>> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.extension_targets(language.id(), tree, source, byte))
        .find(|targets| !targets.is_empty())
        .unwrap_or_default()
}

/// What the call whose arguments start at `start` may be of
/// (`Extension::call_targets`).
pub fn call_targets(tree: &Tree, source: &str, language: Language, start: usize) -> Vec<CallTarget> {
    providers()
        .extensions
        .iter()
        .map(|extension| extension.call_targets(language.id(), tree, source, start))
        .find(|targets| !targets.is_empty())
        .unwrap_or_default()
}

/// The parameter that the argument at the start of `argument` names
/// (`Extension::argument_name`).
pub fn argument_name(language: Language, argument: &str) -> Option<&str> {
    providers().extensions.iter().find_map(|extension| extension.argument_name(language.id(), argument))
}

/// How `language` writes the parameters of `member` (`Extension::parameter_text`).
pub fn parameter_texts(language: Language, member: &TypeMember) -> Vec<String> {
    let written = |(type_, name): &(String, String)| {
        let told = providers().extensions.iter().find_map(|extension| extension.parameter_text(language.id(), type_, name));
        told.unwrap_or_else(|| format!("{type_} {name}").trim().to_string())
    };
    member.params.iter().map(written).collect()
}

#[cfg(test)]
#[path = "calls_test.rs"]
mod calls_test;
