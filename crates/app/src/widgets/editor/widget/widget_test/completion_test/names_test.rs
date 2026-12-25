//! A name typed alone.

use fg_core::Language;

use super::{type_in, type_in_foo_java};
use crate::widgets::editor::completion::CompletionState;

/// What the popup lists once `typed` is typed in a method of a file that names
/// `Order` and `orderId`.
fn offered_for_a_name(filename: &str, language: Language, typed: &str) -> Vec<String> {
    let source = "// Order orderId\nclass Foo {\n    // here\n    |\n}\n";
    let (text, completion) = type_in(filename, language, source, typed, &[], None);
    let caret = text.find("// here\n    ").unwrap() + "// here\n    ".len() + typed.len();
    let listed = |state: CompletionState| state.visible(&text, caret).iter().map(|item| item.label.clone()).collect();
    completion.map(listed).unwrap_or_default()
}

#[test]
fn a_keyword_the_file_has_already_is_offered_once() {
    let (text, completion) = type_in("Foo.java", Language::Java, "package shop;\nclass Foo {\n    // here\n    |\n}\n", "pack", &[], None);
    let caret = text.find("pack\n").unwrap() + "pack".len();
    let listed: Vec<String> = completion.unwrap().visible(&text, caret).iter().map(|item| item.label.clone()).collect();
    assert_eq!(listed, ["package"]);
}

#[test]
fn a_new_variable_is_offered_names_made_from_its_type() {
    let java = |typed: &str| offered_for_a_name("Foo.java", Language::Java, typed);
    assert_eq!(java("Order or"), ["order", "orderId"]);
    assert_eq!(java("List<Order> or"), ["orders", "orderId"]);
    assert_eq!(java("OrderService se"), ["service"], "and not `sealed`");
    assert_eq!(java("Integer in")[0], "integer", "before the keywords");
    assert_eq!(java("return or"), ["orderId", "Order"], "a value, not a name");
    assert!(java("Order so").is_empty(), "no template fits");

    assert_eq!(offered_for_a_name("Foo.kt", Language::Kotlin, "val or"), ["orderId"], "its type comes later");
}

#[test]
fn enter_after_a_name_typed_in_full_starts_a_new_line() {
    let typed_in = |body: &str, typed: &str| {
        let (text, _) = type_in_foo_java(&format!("class Foo {{\n    // Order amount\n    {body}|\n}}\n"), typed, &[], None);
        text
    };
    assert_eq!(typed_in("", "Order order\nx"), "class Foo {\n    // Order amount\n    Order order\n    x\n}\n");
    assert_eq!(typed_in("int a = ", "amount\nx"), "class Foo {\n    // Order amount\n    int a = amount\n    x\n}\n");
    assert_eq!(typed_in("", "Order ord\n x"), "class Foo {\n    // Order amount\n    Order order x\n}\n", "one not finished is accepted");
}
