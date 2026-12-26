use fg_core::{Diagnostic, Language, Severity};
use fg_extension::{Walk, walk_tree};
use tree_sitter::{Node, Tree};

use crate::providers::providers;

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

/// The `syntax_errors` of `source` to mark: without those of valid code that the
/// grammar of `language` does not read (`Extension::is_misread`).
pub fn errors_to_mark(tree: &Tree, source: &str, language: Language) -> Vec<Diagnostic> {
    let mut errors = syntax_errors(tree);
    errors.retain(|error| !providers().extensions.iter().any(|extension| extension.is_misread(language.id(), source, error.range.clone())));
    errors
}
