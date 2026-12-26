//! The members a dot offers for the project's own types.

use fg_core::Language;
use syntax::IncrementalParser;

use super::candidates_test::kotlin_tree_of;
use super::{dot_completion_candidates, labels, offered_after, tree_of, type_in_foo_java, visible_labels};
use crate::widgets::editor::widget::completion_sources::{ends_a_receiver, with_a_member_named};
use crate::widgets::editor::widget::widget_test::common_test::*;

/// A `.` with nothing after it yet breaks the parse, up to the whole class
/// when a `}` follows. The members are offered all the same.
#[test]
fn a_dot_offers_the_members_whatever_follows_it() {
    for body in [
        "this|",
        "this|\n",
        "this|\n        count = 1;",
        "this|\n        int b = 1;",
        "this|\n        run();",
        "this|\n        return;",
        "this|\n        if (true) {}",
        "run(this|);",
        "run(this|, 1);",
        "if (this|) {}",
        "int b = this|",
        "for (int i = 0; i < this|; i++) {}",
        "Runnable r = () -> { this| };",
    ] {
        let source = format!("class Foo {{\n    int count;\n    void a() {{\n        {body}\n    }}\n    void run() {{}}\n}}\n");
        let caret = source.find('|').unwrap();

        let (text, completion) = type_in_foo_java(&source, ".", &[], None);

        let labels = completion.map(|state| visible_labels(&state, &text, caret + 1)).unwrap_or_default();
        for member in ["count", "a", "run"] {
            assert!(labels.iter().any(|label| label == member), "{member} is missing after {body:?}: {labels:?}");
        }
    }
}

#[test]
fn a_kotlin_dot_offers_the_members_right_before_a_closing_brace() {
    let source = "class Foo {\n    val count: Int = 1\n    fun a() {\n        this.\n    }\n    fun run() {}\n}\n";
    let byte = source.find("this.").unwrap() + "this.".len();
    let mut parser = parsed(Language::Kotlin, source).unwrap();

    let (tree, completed) = with_a_member_named(&mut parser, source, byte);
    let items = dot_completion_candidates(Language::Kotlin, &tree, &completed, byte - 1, "this", None)
        .expect("this. should resolve inside its own class");

    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["count", "a", "run"]);
}

/// Kotlin need not write a property's type: it is listed all the same, with
/// the type its literal tells or none.
#[test]
fn kotlin_members_without_a_declared_type_are_offered() {
    let source = "class Foo {\n    val count = 1\n    val name = find()\n    fun run() = find()\n}\n";
    let tree = kotlin_tree_of(source);

    let items = dot_completion_candidates(Language::Kotlin, &tree, source, source.find("run").unwrap(), "this", None)
        .expect("this. should resolve inside its own class");

    let shown: Vec<_> = items.iter().map(|item| (item.label.as_str(), item.detail.as_deref())).collect();
    assert_eq!(shown, [("count", Some("Int")), ("name", None), ("run", None)]);
}

/// `this` is the innermost type, one without a name included.
#[test]
fn a_kotlin_dot_in_an_object_without_a_name_offers_that_objects_members() {
    let body = "        val count: Int = 1\n        fun a() {\n            this.\n        }\n    }\n";
    for opening in ["companion object {", "val listener = object : Listener {"] {
        let source = format!("class Foo {{\n    fun run() {{}}\n    {opening}\n{body}}}\n");
        let byte = source.find("this.").unwrap() + "this.".len();
        let mut parser = parsed(Language::Kotlin, &source).unwrap();

        let (tree, completed) = with_a_member_named(&mut parser, &source, byte);
        let items = dot_completion_candidates(Language::Kotlin, &tree, &completed, byte - 1, "this", None)
            .expect("this. should resolve inside the object");

        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["count", "a"], "{opening}");
    }
}

/// Up through the same file and the project's, an overridden member once and a
/// private one not at all.
#[test]
fn this_dot_offers_what_every_supertype_hands_down() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Root.java"),
        "public class Root {\n    protected int top;\n    private int secret;\n    void run() {}\n    void run(int times) {}\n}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("Base.java"), "public class Base extends Root {\n}\n").unwrap();
    let source = "class Outer {\n    static class Near extends Base { final void locked() {} }\n    static class Foo extends Near { void run() { } }\n}\n";
    let tree = tree_of(source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |receiver: &str| {
        let cursor = source.find("run").unwrap();
        labels(&dot_completion_candidates(Language::Java, &tree, source, cursor, receiver, Some(&project)).unwrap())
    };

    assert_eq!(offered("this"), ["locked", "run", "run", "top"], "`run()` once, and `run(int)`");
    assert_eq!(offered("super"), ["locked", "run", "run", "top"]);
}

#[test]
fn a_type_that_extends_itself_is_listed_once() {
    let source = "class A extends B { int a; void run() { } }\nclass B extends A { int b; }\n";
    let tree = tree_of(source);
    let items = dot_completion_candidates(Language::Java, &tree, source, source.find("run").unwrap(), "this", None).unwrap();
    assert_eq!(labels(&items), ["a", "b", "run"]);
}

/// Every type on the way is in a file of its own, one member comes from a
/// supertype, and an overload is told apart by its arguments.
#[test]
fn a_dot_after_a_chain_offers_the_last_types_members() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Base", "class Base {\n    protected Shop shop;\n}\n"),
        ("Shop", "class Shop extends Store {\n    Color color;\n}\n"),
        ("Store", "class Store {\n    Clerk clerk(int id) { return null; }\n    Shop clerk() { return null; }\n}\n"),
        ("Clerk", "class Clerk {\n    String badge;\n}\n"),
        ("Color", "enum Color {\n    RED;\n    int shade;\n}\n"),
    ] {
        std::fs::write(dir.path().join(format!("{name}.java")), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |receiver: &str| {
        let source = format!("class Till extends Base {{\n    void run() {{\n        {receiver}.x;\n    }}\n}}\n");
        let word: String = receiver.chars().rev().take_while(|c| c.is_alphanumeric()).collect();
        let word: String = word.chars().rev().collect();
        let end = source.find(".x;").unwrap();
        let items = dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, &word, Some(&project));
        items.map(|items| labels(&items).into_iter().collect::<Vec<String>>())
    };
    let some = |labels: &[&str]| Some(labels.iter().map(|label| label.to_string()).collect::<Vec<_>>());

    assert_eq!(offered("shop"), some(&["clerk", "clerk", "color"]), "a field of the superclass");
    assert_eq!(offered("shop.color"), some(&["shade"]));
    assert_eq!(offered("this.shop.clerk(1)"), some(&["badge"]));
    assert_eq!(offered("shop.clerk().color"), some(&["shade"]));
    assert_eq!(offered("Color.RED"), some(&["shade"]));
    assert_eq!(offered("new Clerk()"), some(&["badge"]));
    assert_eq!(offered("shop.clerk(1).badge"), None, "the JDK's String is in no project file");
    assert_eq!(offered("shop.nothing"), None);
}

/// The anonymous class has no such method, nor does what it extends: it is the one
/// around it that is called.
#[test]
fn a_dot_after_a_method_of_the_class_around_an_anonymous_one_offers_its_types_members() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Clerk.java", "class Clerk {\n    String badge;\n}\n"),
        ("Base.java", "class Base {\n    Clerk inherited() { return null; }\n}\n"),
        ("Task.java", "interface Task {\n    void run();\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language, source: &str| {
        let end = source.find(".x").unwrap();
        let tree = if language == Language::Java { tree_of(source) } else { kotlin_tree_of(source) };
        let items = dot_completion_candidates(language, &tree, source, end, ")", Some(&project));
        items.map(|items| labels(&items).into_iter().collect::<Vec<String>>())
    };
    for call in ["clerk()", "inherited()"] {
        let java = format!("class Till extends Base {{\n    Clerk clerk() {{ return null; }}\n    Task task() {{\n        return new Task() {{\n            public void run() {{ {call}.x; }}\n        }};\n    }}\n}}\n");
        assert_eq!(offered(Language::Java, &java), Some(vec!["badge".to_string()]), "{call}");
        let kotlin = format!("class Till : Base() {{\n    fun clerk(): Clerk = Clerk()\n    fun task() = object : Task {{\n        override fun run() {{\n            {call}.x\n        }}\n    }}\n}}\n");
        assert_eq!(offered(Language::Kotlin, &kotlin), Some(vec!["badge".to_string()]), "{call}");
    }
}

#[test]
fn a_dot_asks_for_members_after_whatever_can_have_them() {
    for before in ["foo", "foo()", "foo[0]", "\"text\"", "foo?", "foo!!", "map { }", "foo()\n        ", "}\n    "] {
        assert!(ends_a_receiver(before), "{before:?}");
    }
    for before in ["", "  ", "foo ", "1.", "(", "f(a, ", "a +\n    "] {
        assert!(!ends_a_receiver(before), "{before:?}");
    }
}

/// The property's type is told by another file, and so is that one's.
#[test]
fn a_dot_after_a_variable_set_to_a_chain_offers_its_members() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Store", "class Store(val clerk: Clerk) {\n    val first = clerk.color\n    val left = Loop().right\n}\n"),
        ("Loop", "class Loop(val store: Store) {\n    val right = store.left\n}\n"),
        ("Clerk", "class Clerk(val color: Color)\n"),
        ("Color", "class Color(val shade: Int)\n"),
    ] {
        std::fs::write(dir.path().join(format!("{name}.kt")), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |value: &str| {
        let source = format!("class Shop(val store: Store) {{\n    fun run() {{\n        val it = {value}\n        it.x\n    }}\n}}\n");
        let tree = IncrementalParser::new(Language::Kotlin).unwrap().parse(&source).clone();
        let end = source.find(".x\n").unwrap();
        dot_completion_candidates(Language::Kotlin, &tree, &source, end, "it", Some(&project)).map(|items| labels(&items))
    };

    assert_eq!(offered("store.clerk"), Some(vec!["color".to_string()]));
    assert_eq!(offered("store.first"), Some(vec!["shade".to_string()]));
    assert_eq!(offered("store.left"), None, "each of the two is the other");
}

/// What the collection holds is told by another file, whose own names count:
/// `Order` there, a repository's entity here.
#[test]
fn a_dot_after_a_loop_or_lambda_variable_offers_what_the_collection_holds() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Store.java", "import java.util.List;\nclass Store {\n    List<Line> lines() { return null; }\n    static class Line { int amount; }\n}\n"),
        ("Orders.java", "interface Orders extends Named { }\n"),
        ("Named.java", "import org.springframework.data.jpa.repository.JpaRepository;\ninterface Named extends JpaRepository<Order, Long> { }\n"),
        ("Order.java", "class Order {\n    int total;\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    // As typed: nothing after the `.` yet.
    let offered = |body: &str| {
        let source = format!("class Shop {{\n    Store store;\n    Orders orders;\n    void run() {{\n        {body}\n    }}\n}}\n");
        let dot = source.find("x.").unwrap() + 2;
        let mut parser = IncrementalParser::new(Language::Java).unwrap();
        parser.parse(&source);
        let (tree, completed) = with_a_member_named(&mut parser, &source, dot);
        dot_completion_candidates(Language::Java, &tree, &completed, dot - 1, "x", Some(&project)).map(|items| labels(&items))
    };

    let amount = Some(vec!["amount".to_string()]);
    let total = Some(vec!["total".to_string()]);
    assert_eq!(offered("for (var x : store.lines()) { x. }"), amount);
    assert_eq!(offered("store.lines().forEach(x -> x.)"), amount);
    assert_eq!(offered("store.lines().stream().filter(x -> x.);"), amount);
    assert_eq!(offered("orders.findById(1L).ifPresent(x -> x.);"), total);
    assert_eq!(offered("var x = orders.findAll().get(0); x."), total);
    assert_eq!(offered("store.unknown().forEach(x -> x.);"), None);
}

/// No file declares any of what is offered.
#[test]
fn a_dot_offers_what_lombok_adds_to_a_class() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Entity.java", "import lombok.Getter;\n@Getter\nclass Entity {\n    private Long id;\n}\n"),
        ("Order.java", "import lombok.*;\n@Data @Builder\nclass Order extends Entity {\n    private Customer customer;\n}\n"),
        ("Customer.java", "@lombok.Value\nclass Customer {\n    String name;\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let shop = "class Shop {\n    void run(Order order) {\n        BODY\n    }\n}\n";

    for (body, expected) in [
        ("order@.", &["getCustomer", "setCustomer", "getId"][..]),
        ("order.getCustomer()@.", &["getName"]),
        ("Order@.", &["builder", "OrderBuilder"]),
        ("Order.builder()@.", &["customer", "build"]),
        ("Order.builder().customer(null).build()@.", &["getCustomer", "setCustomer", "getId"]),
        ("Order.OrderBuilder builder = null; builder@.", &["customer", "build"]),
    ] {
        let mut offered = offered_after(Language::Java, shop, body, &project).unwrap_or_default();
        let mut expected = expected.to_vec();
        offered.sort();
        expected.sort();
        assert_eq!(offered, expected, "{body}");
    }
}

/// Each type is in a file of its own, the builders' superclass included.
#[test]
fn a_dot_offers_what_lombok_takes_from_other_types() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Entity.java", "import lombok.experimental.SuperBuilder;\n@SuperBuilder\nabstract class Entity {\n    Long id;\n}\n"),
        ("Sale.java", "import lombok.experimental.SuperBuilder;\n@SuperBuilder\nclass Sale extends Entity {\n    int total;\n}\n"),
        ("Order.java", "import lombok.experimental.*;\n@SuperBuilder @FieldNameConstants\nclass Order extends Sale {\n    Customer customer;\n}\n"),
        ("Customer.java", "import lombok.experimental.Delegate;\nclass Customer {\n    @Delegate(excludes = Closed.class) private Address address;\n    String name;\n}\n"),
        ("Address.java", "class Address extends Place {\n    int number;\n    static void check() { }\n    Street street() { return null; }\n}\n"),
        ("Place.java", "class Place {\n    int floor;\n    int height(int above) { return 0; }\n    Street way() { return null; }\n    Street way(int from) { return null; }\n    Street wall() { return null; }\n}\n"),
        ("Closed.java", "interface Closed extends Walled {\n    Street way();\n}\n"),
        ("Walled.java", "interface Walled {\n    Street wall();\n}\n"),
        ("Street.java", "class Street {\n    String name;\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let shop = "class Shop {\n    void run(Order order, Customer customer) {\n        BODY\n    }\n}\n";
    let of_order = &["customer", "build", "total", "id"][..];

    for (body, expected) in [
        ("Order.builder()@.", of_order),
        ("Order.builder().id(1L)@.", of_order),
        ("Order.builder().id(1L).total(2).customer(null).id(3L)@.", of_order),
        ("Order.builder().id(1L).build()@.", &["customer", "total", "id"]),
        ("Sale.builder().id(1L)@.", &["total", "build", "id"]),
        ("Order.Fields@.", &["customer"]),
        // Neither its fields nor what is static.
        ("customer@.", &["name", "street", "height", "way"]),
        ("customer.way(1)@.", &["name"]),
        ("customer.way()@.", &[]),
        ("customer.street()@.", &["name"]),
        ("customer.number@.", &[]),
    ] {
        let mut offered = offered_after(Language::Java, shop, body, &project).unwrap_or_default();
        let mut expected = expected.to_vec();
        offered.sort();
        expected.sort();
        assert_eq!(offered, expected, "{body}");
    }
}
