use super::*;
use crate::IncrementalParser;

fn parsed(language: Language, source: &str) -> Tree {
    let mut parser = IncrementalParser::new(language).expect("a bundled grammar must load");
    parser.parse(source).clone()
}

#[test]
fn markup_answers_come_from_the_extension_that_owns_the_language() {
    let html = Language::new("html");
    let source = "<div>";
    let tree = parsed(html, source);
    assert_eq!(closing_tag(&tree, source, html, 5).expect("an open tag").text, "</div>");
    assert!(completion_site(&tree, source, html, 3).expect("a tag name").server_only);

    let java = "class A { List<String> a; }";
    let tree = parsed(Language::Java, java);
    let after_generic = java.find('>').unwrap() + 1;
    assert!(closing_tag(&tree, java, Language::Java, after_generic).is_none());
    assert!(completion_site(&tree, java, Language::Java, after_generic).is_none());
}

#[test]
fn what_an_accepted_item_needs_behind_it_comes_from_the_language() {
    assert_eq!(completion_tail("{ \"module\" }", Language::new("json"), 10), Some(": "));
    assert_eq!(completion_tail("{ \"module\" }", Language::Java, 10), None);
}
