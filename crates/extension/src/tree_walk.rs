//! Walking a parse tree without recursion (`TECHNICAL_DEBT.md` #31).
//!
//! tree-sitter parses with its own heap stack, so a file nested 100,000
//! levels deep (a generated JSON array, a minified expression) parses fine;
//! a recursive walk over that tree then overflows the thread's stack and
//! aborts the editor. Every whole-tree walk, in the editor and in the
//! extensions, goes through `walk_tree`, which keeps its place in a
//! `TreeCursor` instead of on the call stack.

use tree_sitter::Node;

/// What `walk_tree` does after visiting a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Walk {
    /// Visit the node's children next.
    Descend,
    /// Leave the node's children out and go on with its next sibling.
    Skip,
    /// End the walk.
    Stop,
}

/// Visits `root` and its descendants in pre-order (a node before its
/// children, children in source order), as a recursive walk over
/// `Node::children` would, anonymous nodes included. `visit` gets each node
/// and its depth below `root` (0 for `root` itself). The walk never leaves
/// `root`'s subtree.
pub fn walk_tree<'tree>(root: Node<'tree>, mut visit: impl FnMut(Node<'tree>, usize) -> Walk) {
    let mut cursor = root.walk();
    // Counted here: `TreeCursor::depth` walks the cursor's whole stack, which
    // would make a deep tree's walk quadratic.
    let mut depth = 0;
    loop {
        match visit(cursor.node(), depth) {
            Walk::Stop => return,
            Walk::Descend if cursor.goto_first_child() => {
                depth += 1;
                continue;
            }
            Walk::Descend | Walk::Skip => {}
        }
        // The next node in pre-order: the nearest following sibling of this
        // node or of one of its ancestors below `root`.
        loop {
            if depth == 0 {
                return;
            }
            if cursor.goto_next_sibling() {
                break;
            }
            cursor.goto_parent();
            depth -= 1;
        }
    }
}

#[cfg(test)]
#[path = "tree_walk_test.rs"]
mod tree_walk_test;
