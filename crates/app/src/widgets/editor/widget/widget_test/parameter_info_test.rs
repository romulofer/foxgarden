//! What the call at the caret takes, found in the project's files.

use super::super::*;
use super::common_test::parsed;

use crate::free_members::FreeMembers;
use crate::widgets::editor::widget::signatures::called_members;

use crate::widgets::editor::widget::type_lookup::KnownTypes;

/// `find(Long id)` for each way to make the call before the `|` in `marked`.
fn told(language: Language, marked: &str, files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in files {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    let byte = marked.find('|').unwrap();
    let source = marked.replacen('|', "", 1);
    let parser = parsed(language, &source).unwrap();
    let tree = parser.tree().unwrap();
    let free_members = FreeMembers::default();
    let edited = if language == Language::Java { "Shop.java" } else { "Shop.kt" };
    let path = dir.path().join(edited);
    let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
    let start = syntax::call_arguments(tree, &source, language, byte).expect("a call").start;
    let found = called_members(language, tree, &source, start, known);
    found.iter().map(|member| format!("{}({})", member.name, syntax::parameter_texts(language, member).join(", "))).collect()
}

const ORDER: &str = "class Order extends Entity {\n    Order(int id) { }\n    Order(int id, String name) { }\n    void add(Line line) { }\n    void add(Line line, int count) { }\n    static Order of(String name) { return null; }\n}\n";
const ENTITY: &str = "class Entity {\n    public void add(Line line) { }\n    public void add(long id) { }\n    protected void check(int a) { }\n}\n";

#[test]
fn a_java_call_is_told_by_the_projects_types() {
    let of = |body: &str| {
        let shop = format!("class Shop extends Entity {{\n    void run(Order order) {{\n        {body}\n    }}\n    void run(int times) {{ }}\n}}\n");
        told(Language::Java, &shop, &[("Order.java", ORDER), ("Entity.java", ENTITY)])
    };
    assert_eq!(of("order.add(|);"), ["add(Line line)", "add(Line line, int count)", "add(long id)"]);
    assert_eq!(of("order.add(null, |);"), ["add(Line line)", "add(Line line, int count)", "add(long id)"], "while the call is unfinished");
    assert_eq!(of("Order.of(|);"), ["of(String name)"]);
    assert_eq!(of("Order.of(\"a\").add(|);"), ["add(Line line)", "add(Line line, int count)", "add(long id)"]);
    assert_eq!(of("new Order(|);"), ["Order(int id)", "Order(int id, String name)"]);
    assert_eq!(of("run(|);"), ["run(Order order)", "run(int times)"]);
    assert_eq!(of("check(|);"), ["check(int a)"], "inherited");
    assert_eq!(of("order.nothing(|);"), [""; 0]);
    assert_eq!(of("order.add(new Order(1), Order.of(|));"), ["of(String name)"]);
}

#[test]
fn a_kotlin_call_is_told_by_both_languages_types_and_the_files_functions() {
    let of = |body: &str| {
        let shop = format!("class Shop(val lines: List<Int>) {{\n    fun run(order: Order, vararg names: String) {{\n        {body}\n    }}\n}}\n\nfun Order.toDto(deep: Boolean): Int = 1\n\nfun total(of: Int, rate: Int = 1): Int = 1\n");
        told(Language::Kotlin, &shop, &[("Order.java", ORDER), ("Entity.java", ENTITY)])
    };
    assert_eq!(of("order.toDto(|)"), ["toDto(deep: Boolean)"]);
    assert_eq!(of("total(1, |)"), ["total(of: Int, rate: Int)"]);
    assert_eq!(of("run(|)"), ["run(order: Order, vararg names: String)"]);
    assert_eq!(of("Shop(|)"), ["Shop(lines: List<Int>)"]);
    assert_eq!(of("Order(|)"), ["Order(id: Int)", "Order(id: Int, name: String)"]);
}

#[test]
fn a_call_on_a_generic_type_is_told_with_its_arguments() {
    let service = "import java.util.List;\nabstract class Service<E, K> implements Saver<E> {\n    Service(E first) { }\n    void check(K key, List<E> all) { }\n}\n";
    let saver = "interface Saver<S> {\n    S save(S saved, S... others);\n}\n";
    let of = |body: &str| {
        let shop = format!("import java.time.LocalDate;\nclass Shop extends Service<Order, LocalDate> {{\n    Shop(Service<Order, Long> other) {{\n        {body}\n    }}\n}}\n");
        told(Language::Java, &shop, &[("Order.java", ORDER), ("Service.java", service), ("Saver.java", saver)])
    };
    assert_eq!(of("other.check(|);"), ["check(Long key, List<Order> all)"]);
    assert_eq!(of("check(|);"), ["check(LocalDate key, List<Order> all)"]);
    assert_eq!(of("save(|);"), ["save(Order saved, Order... others)"]);
    assert_eq!(of("super(|);"), ["Service(Order first)"]);
    assert_eq!(of("new Service<Order, Long>(|);"), ["Service(Order first)"]);
    assert_eq!(of("new Service<>(|);"), ["Service(E first)"]);
}
