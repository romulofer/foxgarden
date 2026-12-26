use super::*;

/// A page with a Java text of `methods` methods in it, `above` it and below it
/// what is not Java, and where the Java is.
fn page(above: &str, java: &str) -> (String, Range) {
    let source = format!("{above}{java}</script> not Java {{{{");
    let end = above.len() + java.len();
    let range = Range {
        start_byte: above.len(),
        end_byte: end,
        start_point: crate::byte_to_point(&source, above.len()),
        end_point: crate::byte_to_point(&source, end),
    };
    (source, range)
}

fn class_of(methods: usize) -> String {
    let methods: String = (0..methods).map(|n| format!("    int method{n}(int a) {{\n        return a + {n};\n    }}\n\n")).collect();
    format!("class Page {{\n{methods}}}\n")
}

/// Every node of `tree` with its place, by bytes and by rows.
fn nodes(tree: &Tree) -> Vec<(String, Range)> {
    let mut nodes = Vec::new();
    fg_extension::walk_tree(tree.root_node(), |node, _| {
        nodes.push((node.kind().to_owned(), node.range()));
        fg_extension::Walk::Descend
    });
    nodes
}

fn assert_parsed_as_anew(above: &str, java: &str, what: &str) {
    let (source, range) = page(above, java);
    let tree = parse(&source, range, Language::Java).unwrap();
    let anew = parse_from(&source, range, Language::Java, None).unwrap();
    assert!(!anew.root_node().has_error(), "{what}: the test's own text must be Java");
    assert_eq!(nodes(&tree), nodes(&anew), "{what}");
}

#[test]
fn a_long_range_that_was_edited_or_moved_has_the_tree_of_its_new_text() {
    let class = class_of(100);
    assert_parsed_as_anew("<script>", &class, "at first");
    assert_parsed_as_anew("<p>é</p>\n<script>", &class, "moved to another line and column");
    let renamed = class.replacen("method50", "another", 1);
    assert_parsed_as_anew("<p>é</p>\n<script>", &renamed, "a name changed");
    let longer = renamed.replacen("    int method70", "    /* ü\n */\n    int method70", 1);
    assert_parsed_as_anew("<script>\n", &longer, "lines added in it and one taken above it");
    let shorter = longer.replacen("        return a + 20;\n", "        return a;\n", 1).replacen("class Page {\n", "class P { ", 1);
    assert_parsed_as_anew("<script>\n", &shorter, "its first line and a later one changed");
    assert_parsed_as_anew("", &class_of(99), "at the start of the file, its end cut");
    assert_parsed_as_anew("<b>", &format!("interface Other {{}}\n{}", class_of(200)), "mostly another text");
}

/// How many nodes of `before` are in `after` too. A node is known by its place in
/// memory, which it keeps when its parent was not made anew.
fn kept(before: &Tree, after: &Tree) -> usize {
    let ids = |tree: &Tree| {
        let mut ids = std::collections::HashSet::new();
        fg_extension::walk_tree(tree.root_node(), |node, _| {
            ids.insert(node.id());
            fg_extension::Walk::Descend
        });
        ids
    };
    ids(before).intersection(&ids(after)).count()
}

#[test]
fn an_edited_long_range_keeps_as_much_of_its_tree_as_a_whole_file_does() {
    let class = class_of(120);
    let edited = class.replacen("method60", "method6x", 1);
    let mut file = crate::IncrementalParser::new(Language::Java).unwrap();
    let before = file.parse(&class).clone();
    let kept_in_a_file = kept(&before, file.reparse(&edited, diff_edit(&class, &edited)));
    assert!(kept_in_a_file > 500, "{kept_in_a_file}");

    let (source, range) = page("<script>", &class);
    let tree = parse_from(&source, range, Language::Java, None).unwrap();
    let from = LongParse { language: Language::Java, range, text: class, tree };
    let (source, range) = page("<p>\n<script>", &edited);
    let told = edited_tree(&from, &edited, &range).expect("one text, edited");
    let after = parse_from(&source, range, Language::Java, Some(&told)).unwrap();
    assert_eq!(kept(&from.tree, &after), kept_in_a_file);
}

#[test]
fn a_text_that_has_little_in_common_with_the_last_one_is_not_taken_for_an_edit() {
    let class = class_of(50);
    let (source, range) = page("", &class);
    let tree = parse(&source, range, Language::Java).unwrap();
    let before = LongParse { language: Language::Java, range, text: class, tree };
    let other = "interface Other { void run(); }\n".repeat(80);
    let (_, range) = page("", &other);
    assert!(edited_tree(&before, &other, &range).is_none());
}

/// `cargo test --release -p syntax embedded_parse_cost -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn embedded_parse_cost() {
    for methods in [250, 1_250, 5_000] {
        let class = class_of(methods);
        let (source, range) = page("<script>", &class);
        let timed = |what: &str, run: &dyn Fn()| {
            let start = std::time::Instant::now();
            run();
            println!("{:>6} lines, {what}: {:?}", methods * 4, start.elapsed());
        };
        timed("whole", &|| drop(parse_from(&source, range, Language::Java, None)));
        parse(&source, range, Language::Java);
        let (edited, edited_range) = page("<script>", &class.replacen(&format!("method{}(", methods / 2), "typed(", 1));
        timed("one letter", &|| drop(parse(&edited, edited_range, Language::Java)));
        timed("looked up", &|| drop(parse(&edited, edited_range, Language::Java)));
    }
}
