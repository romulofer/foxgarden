use super::*;
use crate::IncrementalParser;

/// The callee's last word and the argument the `|` in `marked` is in.
fn call_at(language: Language, marked: &str) -> Option<(String, usize)> {
    let byte = marked.find('|').expect("a caret");
    let source = marked.replacen('|', "", 1);
    let mut parser = IncrementalParser::new(language).expect("a bundled grammar must load");
    let tree = parser.parse(&source).clone();
    let call = call_arguments(&tree, &source, language, byte)?;
    let callee = source[..call.start - 1].trim_end();
    let start = callee.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_').len();
    Some((callee[start..].to_string(), call.index))
}

fn java(statement: &str) -> Option<(String, usize)> {
    call_at(Language::Java, &format!("class Shop {{\n    void run() {{\n        {statement}\n    }}\n}}\n"))
}

fn at(callee: &str, index: usize) -> Option<(String, usize)> {
    Some((callee.to_string(), index))
}

#[test]
fn the_caret_is_in_an_argument_of_the_innermost_call() {
    assert_eq!(java("find(|);"), at("find", 0));
    assert_eq!(java("find(|)"), at("find", 0));
    assert_eq!(java("find(id|, name);"), at("find", 0));
    assert_eq!(java("find(id,| name);"), at("find", 1));
    assert_eq!(java("find(id, |)"), at("find", 1));
    assert_eq!(java("orders.find(id, parse(a, b, |), name);"), at("parse", 2));
    assert_eq!(java("orders.find(id, parse(a, b), |name);"), at("find", 2));
    assert_eq!(java("new Order(id, |)"), at("Order", 1));
    assert_eq!(java("new HashMap<String, Long>(|)"), at("", 0));
    assert_eq!(java("return find(id, \n            na|me);"), at("find", 1));
}

#[test]
fn commas_between_other_brackets_are_not_the_calls() {
    assert_eq!(java("find(new HashMap<String, Long>(), |);"), at("find", 1));
    assert_eq!(java("find(a, \"x, y(|\", b);"), at("find", 1));
    assert_eq!(java("find(a, /* b, c */ |d);"), at("find", 1));
    assert_eq!(java("find(new int[] {1, 2, |3}, 4);"), at("find", 0));
    assert_eq!(java("find(a, (b + |c));"), at("find", 1));
    assert_eq!(java("find((a, b|) -> a);"), at("find", 0));
    assert_eq!(java("find(values[a|], 2);"), at("find", 0));
}

#[test]
fn a_caret_outside_of_any_arguments_is_in_no_call() {
    for statement in [
        "|find(id);",
        "find|(id);",
        "find(id)|;",
        "if (a|) { }",
        "int a = (b + |c);",
        "find(id, () -> { | });",
        "find(new Order() { | });",
        "for (int i = 0; |i < 3; i++) { }",
    ] {
        assert_eq!(java(statement), None, "{statement}");
    }
    assert_eq!(call_at(Language::Java, "class Shop { void run(int a, |int b) { } }"), None);
}

#[test]
fn an_unclosed_call_is_still_one() {
    assert_eq!(java("find(id, |"), at("find", 1));
    assert_eq!(java("Order order = orders.find(|\n        order.save();"), at("find", 0));
    assert_eq!(java("find(id, parse(a, |);"), at("parse", 1));
}

#[test]
fn kotlins_calls_are_told_like_javas() {
    let kotlin = |statement: &str| call_at(Language::Kotlin, &format!("class Shop {{\n    fun run() {{\n        {statement}\n    }}\n}}\n"));
    assert_eq!(kotlin("find(|)"), at("find", 0));
    assert_eq!(kotlin("orders.find(id, |)"), at("find", 1));
    assert_eq!(kotlin("orders?.find(id = 1, name = |\"a\")"), at("find", 1));
    assert_eq!(kotlin("Order(1, |)"), at("Order", 1));
    assert_eq!(kotlin("listOf<Order>(|)"), at("", 0));
    assert_eq!(kotlin("val text = \"${find(1, |)}\""), at("find", 1));
    assert_eq!(kotlin("orders.map { it.| }"), None);
    assert_eq!(kotlin("if (a|) { }"), None);
    assert_eq!(call_at(Language::Kotlin, "class Order(val id: Long, |val name: String)"), None);
    assert_eq!(call_at(Language::Kotlin, "fun run(a: Int, |b: Int) { }"), None);
}
