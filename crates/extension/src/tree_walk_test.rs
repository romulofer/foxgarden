use tree_sitter::{Node, Parser, Tree};

use super::*;

fn json(source: &str) -> Tree {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_json::LANGUAGE.into())
        .expect("the JSON grammar must load");
    parser.parse(source, None).expect("a parser with a language always parses")
}

/// The pre-order a recursive walk over `Node::children` gives, as
/// `(kind, depth)` pairs: what `walk_tree` must reproduce.
fn recursive_order(node: Node, depth: usize, out: &mut Vec<(String, usize)>) {
    out.push((node.kind().to_string(), depth));
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        recursive_order(child, depth + 1, out);
    }
}

fn walked_order(root: Node) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    walk_tree(root, |node, depth| {
        out.push((node.kind().to_string(), depth));
        Walk::Descend
    });
    out
}

#[test]
fn visits_every_node_in_the_order_and_at_the_depth_a_recursive_walk_does() {
    let tree = json(r#"{"a": [1, {"b": true}], "c": null}"#);
    let mut expected = Vec::new();
    recursive_order(tree.root_node(), 0, &mut expected);

    assert_eq!(walked_order(tree.root_node()), expected);
    assert!(expected.iter().any(|(kind, _)| kind == "{"), "anonymous nodes are visited too");
}

#[test]
fn a_walk_from_an_inner_node_stays_inside_its_subtree() {
    let tree = json(r#"[[1, 2], [3]]"#);
    let first_inner = tree.root_node().named_child(0).unwrap().named_child(0).unwrap();
    assert_eq!(first_inner.kind(), "array");

    let numbers: Vec<_> = walked_order(first_inner)
        .into_iter()
        .filter(|(kind, _)| kind == "number")
        .collect();

    assert_eq!(numbers, vec![("number".to_string(), 1), ("number".to_string(), 1)]);
}

#[test]
fn skip_leaves_out_a_nodes_children_but_not_its_siblings() {
    let tree = json(r#"[[1, 2], 3]"#);
    let mut numbers = Vec::new();
    walk_tree(tree.root_node(), |node, depth| {
        if node.kind() == "number" {
            numbers.push(node.utf8_text(br#"[[1, 2], 3]"#).unwrap().to_string());
        }
        if node.kind() == "array" && depth > 1 { Walk::Skip } else { Walk::Descend }
    });

    assert_eq!(numbers, vec!["3"]);
}

#[test]
fn stop_ends_the_walk_at_once() {
    let tree = json(r#"[1, 2, 3]"#);
    let mut seen = 0;
    walk_tree(tree.root_node(), |node, _| {
        if node.kind() == "number" {
            seen += 1;
            return Walk::Stop;
        }
        Walk::Descend
    });

    assert_eq!(seen, 1);
}

#[test]
fn a_tree_nested_far_deeper_than_the_stack_allows_is_walked_without_overflowing() {
    let depth = 200_000;
    let source = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
    let tree = json(&source);

    let mut deepest = 0;
    walk_tree(tree.root_node(), |_, at| {
        deepest = deepest.max(at);
        Walk::Descend
    });

    assert!(deepest > depth, "the walk reached the innermost number (depth {deepest})");
}
