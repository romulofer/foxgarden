use fg_core::{Diagnostic, Severity};
use fg_extension::{Walk, walk_tree};
use tree_sitter::{Node, Tree};

/// Descends only into subtrees that contain an error (`has_error`), so a
/// valid file costs one check at the root rather than a visit to every node
/// on every reparse. An `ERROR` node's own squiggle already covers anything
/// inside it, so its children are not reported again on top of it.
fn walk_errors(root: Node, out: &mut Vec<Diagnostic>) {
    walk_tree(root, |node, _| {
        if !node.has_error() {
            return Walk::Skip;
        }
        let message = if node.is_missing() {
            format!("missing {}", node.kind())
        } else if node.is_error() {
            "syntax error".to_string()
        } else {
            return Walk::Descend;
        };
        out.push(Diagnostic {
            range: node.byte_range(),
            severity: Severity::Error,
            message,
            server: None,
        });
        Walk::Skip
    });
}

/// Walks `tree` for `ERROR`/`MISSING` nodes, converting each into a
/// `Diagnostic` with the node's byte range.
pub fn syntax_errors(tree: &Tree) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    walk_errors(tree.root_node(), &mut out);
    out
}
