//! The brackets and separators of a piece of code, whatever its language: no
//! query names them, as they are told by the tree's anonymous tokens.

use std::ops::Range;

use tree_sitter::Tree;

/// Those that structure the code. What computes something is an operator, which
/// the languages' queries capture.
const PUNCTUATION: [&str; 17] =
    ["(", ")", "[", "]", "{", "}", ";", ",", ".", ":", "::", "?.", "...", "</", "/>", "<", ">"];

/// Where they are in `byte_range`, in the order of the text. Goes only through
/// the nodes that reach into it.
pub(crate) fn punctuation_in(tree: &Tree, source: &str, byte_range: &Range<usize>) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.start_byte() >= byte_range.end {
            return found;
        }
        if node.end_byte() > byte_range.start {
            if cursor.goto_first_child_for_byte(byte_range.start).is_some() {
                continue;
            }
            // `<` and `>` compare as well, which only their parent tells.
            let is_comparison = |text: &str| {
                matches!(text, "<" | ">") && node.parent().is_some_and(|parent| parent.kind().contains("binary"))
            };
            if !node.is_named()
                && let Some(text) = source.get(node.byte_range())
                && PUNCTUATION.contains(&text)
                && !is_comparison(text)
            {
                found.push(node.byte_range());
            }
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}
